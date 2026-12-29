//! The original ten-column claim table also fences all new mutation kinds.
use super::*;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

// Only immutable stored-value validation is memoized. Native admission and role fences are not.
fn structural_cache() -> &'static Mutex<std::collections::VecDeque<[u8; 32]>> {
    static CACHE: OnceLock<Mutex<std::collections::VecDeque<[u8; 32]>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
}
fn structural_seen(key: &[u8; 32]) -> Result<bool, String> {
    if crate::migration_lineage::active(){return Ok(false);}
    Ok(structural_cache()
        .lock()
        .map_err(|_| error())?
        .contains(key))
}
fn structural_verified(key: [u8; 32]) -> Result<(), String> {
    if crate::migration_lineage::active(){return Ok(());}
    let mut cache = structural_cache().lock().map_err(|_| error())?;
    if !cache.contains(&key) {
        if cache.len() >= 4096 {
            cache.pop_front();
        }
        cache.push_back(key);
    }
    Ok(())
}

const TABLE: &str = "dispatch_claim_receipts_v1";
const INDEX: &str = "dispatch_claim_role_v1";
const TABLE_SQL: &str = "CREATE TABLE dispatch_claim_receipts_v1 (
    id TEXT PRIMARY KEY,role_key TEXT NOT NULL,identity TEXT NOT NULL,
    cycle TEXT NOT NULL,day INTEGER NOT NULL,state TEXT NOT NULL,
    before_json TEXT NOT NULL,after_json TEXT,created INTEGER NOT NULL,updated INTEGER NOT NULL)";
const INDEX_SQL: &str =
    "CREATE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key)";

fn compact(sql: &str) -> String {
    sql.chars()
        .filter(|character| !character.is_ascii_whitespace())
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .trim_end_matches(';')
        .to_owned()
}
fn object(db: &Connection, name: &str) -> Result<Option<(String, String)>, String> {
    db.query_row(
        "SELECT type,sql FROM sqlite_master WHERE name=?",
        [name],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|_| error())
}

pub(super) fn checked_path(path: &Path, require_file: bool) -> Result<(), String> {
    if !path.is_absolute()
        || path.file_name().and_then(|value| value.to_str()) != Some("free-rewards-v1.sqlite3")
    {
        return Err("Mutation receipt Journal path is not canonical".into());
    }
    crate::accounts::no_redirect(path).map_err(|_| error())?;
    if let Some(parent) = path.parent() {
        crate::accounts::no_redirect(parent).map_err(|_| error())?;
    }
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        crate::accounts::no_redirect(Path::new(&sidecar)).map_err(|_| error())?;
    }
    if require_file && !path.is_file() {
        return Err("The original receipt database disappeared; none was recreated".into());
    }
    Ok(())
}

pub(super) fn schema(db: &Transaction<'_>, allow_create: bool) -> Result<(), String> {
    match object(db, TABLE)? {
        None if allow_create => {
            if object(db, INDEX)?.is_some() {
                return Err("The original dispatch index name is already occupied".into());
            }
            original_schema(db)?;
        }
        None => return Err("The original dispatch table disappeared".into()),
        Some((kind, sql)) if kind == "table" && compact(&sql) == compact(TABLE_SQL) => {}
        Some(_) => return Err("The original dispatch table/schema is incompatible".into()),
    }
    let (kind, sql) = object(db, TABLE)?.ok_or("The original dispatch table is missing")?;
    if kind != "table" || compact(&sql) != compact(TABLE_SQL) {
        return Err("The original dispatch table declaration changed".into());
    }
    let (kind, sql) = object(db, INDEX)?.ok_or("The original dispatch index disappeared")?;
    if kind != "index" || compact(&sql) != compact(INDEX_SQL) {
        return Err("The original dispatch index changed; no index was repaired".into());
    }
    let mut query = db
        .prepare("PRAGMA index_list(dispatch_claim_receipts_v1)")
        .map_err(|_| error())?;
    let indices = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                (
                    row.get::<_, u32>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, u32>(4)?,
                ),
            ))
        })
        .map_err(|_| error())?
        .collect::<Result<BTreeMap<_, _>, _>>()
        .map_err(|_| error())?;
    if indices
        != BTreeMap::from([
            (
                "sqlite_autoindex_dispatch_claim_receipts_v1_1".into(),
                (1, "pk".into(), 0),
            ),
            (INDEX.into(), (0, "c".into(), 0)),
        ])
    {
        return Err("The original dispatch index/constraint set changed".into());
    }
    let triggers: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE tbl_name=? AND type='trigger'",
            [TABLE],
            |row| row.get(0),
        )
        .map_err(|_| error())?;
    if triggers != 0 {
        return Err("Unexpected dispatch receipt triggers refuse the operation".into());
    }
    let mut query = db
        .prepare("PRAGMA table_xinfo(dispatch_claim_receipts_v1)")
        .map_err(|_| error())?;
    let hidden = query
        .query_map([], |row| row.get::<_, u32>(6))
        .map_err(|_| error())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| error())?;
    if hidden.len() != 10 || hidden.iter().any(|value| *value != 0) {
        return Err("The original dispatch table has hidden/extra fields".into());
    }
    // The unchanged parent validates all ten column types/nullability/primary keys.
    original_schema(db)
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(super) enum Terminal {
    UnhandedV1,
    ActorBeforeWireV1 { reason: String },
}
impl Terminal {
    pub(super) fn raw(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|_| error())
    }
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::UnhandedV1 => Ok(()),
            Self::ActorBeforeWireV1 { reason } if !reason.is_empty() && reason.len() <= 1024 => {
                Ok(())
            }
            _ => Err("Stored dispatch NotSent reason changed".into()),
        }
    }
}

fn keys(value: &Value, expected: &[&str]) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or("Original claim evidence is not an object")?;
    if object.len() != expected.len() || expected.iter().any(|key| !object.contains_key(*key)) {
        return Err("Original claim evidence fields changed".into());
    }
    Ok(())
}

fn old_claim_before(
    value: &Value,
    role: &str,
    identity: &str,
    cycle: &str,
    day: i64,
) -> Result<(), String> {
    use crate::free_rewards::dispatch_claim_native::State;
    keys(
        value,
        &["kind", "quote", "role", "identity", "admission", "scope"],
    )?;
    keys(&value["role"], &["rid", "srv_id", "name"])?;
    keys(&value["quote"], &["command", "sequence", "state"])?;
    keys(
        &value["admission"],
        &["settingsRevision", "sourceSha256", "entry", "originalRow"],
    )?;
    let rid = value["role"]["rid"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or("Original claim role id is invalid")?;
    let server = value["role"]["srv_id"]
        .as_str()
        .ok_or("Original claim server is missing")?;
    let name = value["role"]["name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .ok_or("Original claim role name is missing")?;
    let scope = &value["scope"];
    keys(
        scope,
        &[
            "kind",
            "rid",
            "server",
            "name",
            "startedServerTime",
            "serviceDay",
            "roleSequence",
            "roleBodySha256",
            "clockSequence",
            "serverTime",
            "activityEpoch",
            "checkedElapsedMillis",
            "remainingMillis",
            "sessionPinned",
        ],
    )?;
    let native = scope["serverTime"]
        .as_i64()
        .ok_or("Original claim native time is missing")?;
    let started = scope["startedServerTime"]
        .as_i64()
        .ok_or("Original claim start time is missing")?;
    if value["kind"] != "dispatch-claim-original"
        || value["identity"].as_str() != Some(identity)
        || !identity_valid(identity)
        || crate::legacy_giftcode::role_digest(rid, server)? != role
        || !crate::login::directory::valid_server_id(server)
        || name.len() > 512
        || name.chars().any(char::is_control)
        || value["quote"]["command"] != 23800
        || value["quote"]["sequence"]
            .as_u64()
            .is_none_or(|sequence| sequence == 0)
        || scope["kind"] != "native-send-scope"
        || scope["sessionPinned"] != true
        || scope["rid"] != rid
        || scope["server"] != server
        || scope["name"] != name
        || scope["serviceDay"].as_i64() != Some(day)
        || crate::spending::server_day(native).ok() != Some(day)
        || started > native
        || crate::spending::server_day(started).ok() != Some(day)
        || scope["roleSequence"]
            .as_u64()
            .is_none_or(|value| value == 0)
        || scope["clockSequence"]
            .as_u64()
            .is_none_or(|value| value == 0)
        || scope["roleBodySha256"]
            .as_str()
            .is_none_or(|value| !identity_valid(value))
        || scope["activityEpoch"].as_u64().is_none()
        || scope["checkedElapsedMillis"].as_u64().is_none()
        || !scope["remainingMillis"].is_null() && scope["remainingMillis"].as_u64().is_none()
        || value["admission"]["settingsRevision"]
            .as_str()
            .is_none_or(|hash| !identity_valid(hash))
        || value["admission"]["sourceSha256"]
            .as_str()
            .is_none_or(|hash| !identity_valid(hash))
    {
        return Err("Original claim role/identity/source/native binding changed".into());
    }
    let entry = match value["admission"]["entry"].as_str() {
        Some("GuildBoxPart") => crate::settings::dispatch_claim::Entry::GuildBoxPart,
        Some("DispatchOnly") => crate::settings::dispatch_claim::Entry::DispatchOnly,
        Some("DispatchFirstPart") => crate::settings::dispatch_claim::Entry::DispatchFirstPart,
        Some("SavedPlanPart") => crate::settings::dispatch_claim::Entry::SavedPlanPart,
        _ => return Err("Original claim route is invalid".into()),
    };
    let options =
        crate::settings::dispatch_claim::options(entry, &value["admission"]["originalRow"])?;
    if entry == crate::settings::dispatch_claim::Entry::SavedPlanPart {
        let original = &value["admission"]["originalRow"];
        let source_hash = original["settings"]["sourceHashes"]["task_params.json"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{:x}", Sha256::digest([])));
        if original["savedPlan"]["identity"] != identity
            || original["settings"]["revision"] != value["admission"]["settingsRevision"]
            || value["admission"]["sourceSha256"] != source_hash
        {
            return Err("The saved-plan claim retains another original source or identity".into());
        }
    }
    if options.dry || !options.enabled {
        return Err("A stored live claim cannot originate from a dry or disabled row".into());
    }
    let state = State::parse(value["quote"]["state"].clone())?;
    if state.finished().is_empty() || json!(state) != value["quote"]["state"] {
        return Err("Original claim before evidence has no finished order".into());
    }
    state.check_maturation(native)?;
    let finished = state
        .order_list
        .iter()
        .filter(|order| order.status == 3)
        .map(|order| (order.order_id, order.order_bid, order.end_time))
        .collect::<Vec<_>>();
    let expected = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(role, finished)).map_err(|_| error())?)
    );
    if cycle != expected {
        return Err("Original claim finished-set cycle does not match its original role".into());
    }
    Ok(())
}

fn saved_claim_terminal(before: &Value, state: &str, after: &Value) -> Result<(), String> {
    use crate::free_rewards::dispatch_claim_native::State;
    use std::collections::BTreeSet;
    if state == "confirmed" {
        keys(
            after,
            &[
                "kind",
                "before",
                "ack",
                "ackSequence",
                "after",
                "claimed",
                "configuredRewardsAreWalletProof",
            ],
        )?;
        keys(&after["ack"], &["flag", "msg", "order_list"])?;
        keys(&after["after"], &["command", "sequence", "state"])?;
        let ack_sequence = after["ackSequence"]
            .as_u64()
            .ok_or("Saved-plan claim ACK sequence is missing")?;
        if after["kind"] != "dispatch-batch-independent-removal"
            || after["before"] != before["quote"]
            || after["ack"]["flag"] != 1
            || after["ack"]["msg"].as_str().is_none()
            || after["after"]["command"] != 23800
            || before["quote"]["sequence"]
                .as_u64()
                .is_none_or(|seq| seq >= ack_sequence)
            || after["after"]["sequence"]
                .as_u64()
                .is_none_or(|seq| seq <= ack_sequence)
            || after["configuredRewardsAreWalletProof"] != false
        {
            return Err(
                "Saved-plan claim terminal kind/original quote/ACK ordering changed".into(),
            );
        }
        let ids = after["ack"]["order_list"]
            .as_array()
            .ok_or("Saved-plan claim ACK orders are missing")?;
        let mut claimed = BTreeSet::new();
        for id in ids {
            keys(id, &["order_id"])?;
            let id = id["order_id"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .filter(|id| *id > 0)
                .ok_or("Saved-plan claim ACK ID is invalid")?;
            if !claimed.insert(id) {
                return Err("Saved-plan claim ACK contains duplicate IDs".into());
            }
        }
        let original = State::parse(before["quote"]["state"].clone())?;
        let expected = original.without(&claimed)?;
        let observed = State::parse(after["after"]["state"].clone())?;
        if after["claimed"] != json!(claimed)
            || observed != expected
            || after["after"]["state"] != json!(observed)
        {
            return Err("Saved-plan claim did not remove exactly the ACK subset".into());
        }
        return Ok(());
    }
    if state != "not_sent" {
        return Err("Saved-plan claim terminal state is invalid".into());
    }
    match after["kind"].as_str() {
        Some("dispatch-confirmed-unsent") => keys(after, &["kind", "reason"])?,
        Some("dispatch-actor-confirmed-unsent") => {
            keys(after, &["kind", "reason", "scope"])?;
            let scope = &after["scope"];
            let original = &before["scope"];
            keys(
                scope,
                &[
                    "kind",
                    "rid",
                    "server",
                    "name",
                    "startedServerTime",
                    "serviceDay",
                    "roleSequence",
                    "roleBodySha256",
                    "clockSequence",
                    "serverTime",
                    "activityEpoch",
                    "checkedElapsedMillis",
                    "remainingMillis",
                    "sessionPinned",
                ],
            )?;
            // A later guard can advance its clock, not change this original role/run.
            for key in [
                "kind",
                "rid",
                "server",
                "name",
                "startedServerTime",
                "serviceDay",
                "roleBodySha256",
                "activityEpoch",
                "sessionPinned",
            ] {
                if scope[key] != original[key] {
                    return Err(
                        "Saved-plan claim NotSent belongs to a different original scope".into(),
                    );
                }
            }
            let now = scope["serverTime"]
                .as_i64()
                .ok_or("Saved-plan claim NotSent native time is missing")?;
            if now
                < original["serverTime"]
                    .as_i64()
                    .ok_or("Original claim time is missing")?
                || crate::spending::server_day(now).ok() != original["serviceDay"].as_i64()
                || scope["clockSequence"].as_u64().is_none_or(|seq| {
                    original["clockSequence"]
                        .as_u64()
                        .is_none_or(|old| seq < old)
                })
                || scope["roleSequence"].as_u64().is_none_or(|seq| {
                    original["roleSequence"]
                        .as_u64()
                        .is_none_or(|old| seq < old)
                })
                || scope["checkedElapsedMillis"].as_u64().is_none()
                || match (
                    original["remainingMillis"].as_u64(),
                    scope["remainingMillis"].as_u64(),
                ) {
                    (Some(old), Some(new)) => new > old,
                    (None, None) => {
                        !original["remainingMillis"].is_null()
                            || !scope["remainingMillis"].is_null()
                    }
                    _ => true,
                }
            {
                return Err("Saved-plan claim NotSent clock/deadline binding changed".into());
            }
        }
        _ => return Err("Saved-plan claim NotSent kind is invalid".into()),
    }
    if after["reason"]
        .as_str()
        .is_none_or(|reason| reason.trim().is_empty() || reason.len() > 2048)
    {
        return Err("Saved-plan claim NotSent reason is missing or oversized".into());
    }
    Ok(())
}

/// FUTURE additive parent hook: validates new rows only and never calls check_role.
pub(crate) fn validate_role_rows(
    db: &Connection,
    role: &str,
    live: Option<&str>,
) -> Result<(), String> {
    crate::migration_lineage::with_record(db,"",||validate_role_rows_inner(db,role,live),|e|e)
}
fn validate_role_rows_inner(db:&Connection,role:&str,live:Option<&str>)->Result<(),String>{
    super::super::schema_boundary::require_original_preimage(db)?;
    if object(db,TABLE)?.is_none(){return Err("Original dispatch receipt table is missing".into());}
    if !identity_valid(role) {
        return Err("The canonical dispatch role key is invalid".into());
    }
    let mut query = db
        .prepare(
            "SELECT id,role_key,identity,cycle,day,state,before_json,after_json,created,updated
         FROM dispatch_claim_receipts_v1 ORDER BY rowid",
        )
        .map_err(|_| error())?;
    let mut rows = query.query([]).map_err(|_| error())?;
    let mut count = 0usize;
    while let Some(row) = rows.next().map_err(|_| error())? {
        count += 1;
        if count > 100_000 {
            return Err("Dispatch receipt history exceeds its bound".into());
        }
        let raw: String = row.get(6).map_err(|_| error())?;
        if raw.is_empty() || raw.len() > LIMIT {
            return Err("Stored dispatch before evidence is missing/oversized".into());
        }

        let id: String = row.get(0).map_err(|_| error())?;
        let stored_role: String = row.get(1).map_err(|_| error())?;
        let identity: String = row.get(2).map_err(|_| error())?;
        let cycle: String = row.get(3).map_err(|_| error())?;
        let day: i64 = row.get(4).map_err(|_| error())?;
        let state: String = row.get(5).map_err(|_| error())?;
        let after: Option<String> = row.get(7).map_err(|_| error())?;
        let created: i64 = row.get(8).map_err(|_| error())?;
        let updated: i64 = row.get(9).map_err(|_| error())?;
        // Hash the exact SQLite fields without escaping the two JSON documents again.
        // The role fence is live even when the immutable receipt has been validated.
        if stored_role == role && matches!(state.as_str(), "reserved" | "attempted") && live != Some(id.as_str()) {
            return Err("This role has an unresolved dispatch batch across aliases/days".into());
        }
        if after.as_ref().is_some_and(|s|s.len()>LIMIT) {return Err(error());}
        let mut key=Sha256::new();
        for text in [&id, &stored_role, &identity, &cycle, &state, &raw] {
            key.update((text.len() as u64).to_le_bytes());
            key.update(text.as_bytes());
        }
        for n in [day,created,updated] {key.update(n.to_le_bytes());}
        key.update([u8::from(after.is_some())]);
        if let Some(text)=&after {key.update(text.as_bytes());}
        let signature:[u8;32]=key.finalize().into();
        if structural_seen(&signature)? {continue;}
        let value: Value = serde_json::from_str(&raw).map_err(|_| error())?;
        if value["kind"] == "dispatch-claim-original" {
            old_claim_before(&value, &stored_role, &identity, &cycle, day)?;
            if id.len() != 32
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                || original_proof(&value)? != raw
                || created <= 0
                || updated < created
                || !(18518..=47482).contains(&day)
                || !["reserved", "attempted", "confirmed", "not_sent"].contains(&state.as_str())
                || (["reserved", "attempted"].contains(&state.as_str()) != after.is_none())
            {
                return Err("The original claim record is malformed".into());
            }
            if let Some(after) = after {
                if after.len() > LIMIT {
                    return Err("Original claim terminal proof is too large".into());
                }
                let terminal: Value = serde_json::from_str(&after).map_err(|_| error())?;
                let canonical = original_proof(&terminal)?;
                if value["admission"]["entry"] == "SavedPlanPart" {
                    if canonical != after {
                        return Err("Saved-plan claim terminal proof is noncanonical".into());
                    }
                    saved_claim_terminal(&value, &state, &terminal)?;
                }
            }
            structural_verified(signature)?;
            continue;
        }
        if value["kind"] != KIND {
            return Err("An unknown dispatch receipt kind cannot become invisible".into());
        }
        let before: Before = serde_json::from_value(value).map_err(|_| error())?;
        crate::migration_lineage::with_record(db,&raw,||before.validate(),|e|e)?;
        if id.len() != 32
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || stored_role != before.role_key()?
            || identity != before.selection.identity
            || !identity_valid(&identity)
            || cycle != before.cycle()?
            || !identity_valid(&cycle)
            || day != before.native.day()
            || raw != before.raw()?
            || created <= 0
            || updated < created
            || !["reserved", "attempted", "not_sent", "confirmed", "past_accepted"].contains(&state.as_str())
        {
            return Err("The original immutable dispatch mutation row is malformed".into());
        }
        match state.as_str() {
            "past_accepted" => refresh_recheck::validate_past(after.as_deref().ok_or_else(error)?, &before, &id)?,
            "confirmed" => {
                let raw = after.ok_or("Original action completion is missing")?;
                if raw.starts_with("{\"kind\":\"dispatch-paid-refresh-rechecked-v1\",")
                    || raw.starts_with("{\"kind\":\"dispatch-free-refresh-rechecked-v1\",")
                    || raw.starts_with("{\"kind\":\"dispatch-assignment-rechecked-v1\",") {
                    refresh_recheck::validate_terminal(&raw,&before,&id)?;
                } else {
                    completion::Completed::parse(&raw, &before, &id)?;
                }
            }
            "reserved" | "attempted" => {
                if let Some(raw) = after {
                    if state != "attempted" {
                        return Err("An unattempted dispatch acquired native progress".into());
                    }
                    progress::Progress::parse(&raw, &before)?;
                }
                if stored_role == role && live != Some(id.as_str()) {
                    return Err(
                        "An unresolved dispatch mutation blocks all role aliases/days".into(),
                    );
                }
            }
            "not_sent" => {
                let raw = after.ok_or("Stored dispatch NotSent evidence is missing")?;
                if raw.len() > LIMIT {
                    return Err("Stored terminal evidence is too large".into());
                }
                let terminal: Terminal = serde_json::from_str(&raw).map_err(|_| error())?;
                terminal.validate()?;
                if terminal.raw()? != raw {
                    return Err("Stored terminal evidence is noncanonical".into());
                }
            }
            _ => return Err("This prerequisite cannot certify resource/finance completion".into()),
        }
        structural_verified(signature)?;
    }
    Ok(())
}

pub(super) fn role_fence(
    db: &Transaction<'_>,
    role: &str,
    live: Option<&str>,
) -> Result<(), String> {
    // Original claim rows and new rows share this exact table and exemption.
    // check_role already invokes validate_existing_mutations after checking legacy claim rows.
    check_role(db, role, live)
}

pub(super) fn require_file(receipt: &ReceiptOrigin, state: &str) -> Result<(), String> {
    checked_path(&receipt.journal.path, true)?;
    receipt.database(|db| {
        checked_path(&receipt.journal.path, true)?;
        Journal::check(db, &receipt.identity, "dispatch")?;
        schema(db, false)?;
        role_fence(db, &receipt.role_key, Some(&receipt.id))?;
        let after: Option<String> = db
            .query_row(
                "SELECT after_json FROM dispatch_claim_receipts_v1 WHERE id=?",
                [&receipt.id],
                |row| row.get(0),
            )
            .map_err(|_| error())?;
        if let Some(raw) = &after {
            if state != "attempted" {
                return Err("Unexpected native progress state".into());
            }
            progress::validate_pending(&receipt.before, raw)?;
        }
        require_progress_row(db, receipt, state, after.as_deref())
    })?;
    checked_path(&receipt.journal.path, true)
}

pub(super) fn require_progress_row(
    db: &Transaction<'_>,
    receipt: &ReceiptOrigin,
    state: &str,
    after: Option<&str>,
) -> Result<(), String> {
    let row: (String, String, String, i64, String, String, Option<String>) = db
        .query_row(
            "SELECT role_key,identity,cycle,day,state,before_json,after_json
         FROM dispatch_claim_receipts_v1 WHERE id=?",
            [&receipt.id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .map_err(|_| error())?;
    if row
        != (
            receipt.role_key.clone(),
            receipt.identity.clone(),
            receipt.cycle.clone(),
            receipt.day,
            state.into(),
            receipt.before.clone(),
            after.map(str::to_owned),
        )
    {
        return Err("Original dispatch progress row identity/state/evidence changed".into());
    }
    Ok(())
}

pub(super) fn require_terminal(
    receipt: &ReceiptOrigin,
    state: &str,
    terminal: &str,
) -> Result<(), String> {
    checked_path(&receipt.journal.path, true)?;
    // Opening is existing-only through the ORIGINAL ReceiptOrigin helper.
    receipt.database(|db| {
        checked_path(&receipt.journal.path, true)?;
        Journal::check(db, &receipt.identity, "dispatch")?;
        schema(db, false)?;
        role_fence(db, &receipt.role_key, None)?;
        let row: (String, String, String, i64, String, String, Option<String>) = db
            .query_row(
                "SELECT role_key,identity,cycle,day,state,before_json,after_json
             FROM dispatch_claim_receipts_v1 WHERE id=?",
                [&receipt.id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .map_err(|_| error())?;
        if row
            != (
                receipt.role_key.clone(),
                receipt.identity.clone(),
                receipt.cycle.clone(),
                receipt.day,
                state.into(),
                receipt.before.clone(),
                Some(terminal.into()),
            )
        {
            return Err("Original terminal dispatch mutation row changed".into());
        }
        Ok(())
    })?;
    checked_path(&receipt.journal.path, true)
}

#[cfg(test)]
pub(super) fn fixture_connection(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db
}

pub(super) fn replacement_clear(db:&Connection)->Result<(),String>{
    let impostors:u64=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE lower(name) IN ('dispatch_claim_receipts_v1','dispatch_claim_role_v1') AND name NOT IN ('dispatch_claim_receipts_v1','dispatch_claim_role_v1')",[],|row|row.get(0)).map_err(|_|error())?;if impostors!=0{return Err(error());}
    super::super::schema_boundary::require_original_preimage(db)?;
    if object(db,TABLE)?.is_none(){return Ok(());}
    validate_role_rows(db,&"0".repeat(64),None)?;
    let pending:u64=db.query_row("SELECT COUNT(*) FROM dispatch_claim_receipts_v1 WHERE state IN ('reserved','attempted')",[],|row|row.get(0)).map_err(|_|error())?;
    if pending!=0{return Err("Original dispatch claim/mutation pending blocks source switch or update across aliases/days".into());}Ok(())
}
