//! One durable family run and exact step history in the existing economic ledger.
use super::*;
use crate::{
    pass_receipt_model::{self as data, Progress, Step, StoredTarget, Terminal, Wire},
    transport::pass_receipts::{
        AckProof, Completion, DebitProof, NativeClose, NativeStep, NativeTarget, NativeWire,
        StateProof,
    },
};
use rusqlite::OptionalExtension;

const TABLE: &str = "battlepass_runs";
#[path="economic_pass_composite.rs"]
mod composite;
pub(crate) use composite::CompositePassTerminal;
const NAMES: &[&str] = &[
    "id",
    "identity",
    "role_key",
    "run_id",
    "day",
    "query",
    "canonical",
    "target_json",
    "state",
    "confirmed_claims",
    "progress_json",
    "created",
    "updated",
];

pub(super) fn schema(db: &Connection) -> Result<(), Error> {
    let kind: Option<(String,String)> = db
        .query_row(
            "SELECT name,type FROM sqlite_master WHERE name='battlepass_runs' COLLATE NOCASE",
            [],
            |row| Ok((row.get(0)?,row.get(1)?)),
        )
        .optional()
        .map_err(|_| Error::Storage)?;
    let Some(kind) = kind else {
        return Ok(());
    };
    if kind != (TABLE.into(),"table".into()) {
        return Err(Error::Storage);
    }
    let mut statement = db
        .prepare("PRAGMA table_info(battlepass_runs)")
        .map_err(|_| Error::Storage)?;
    let fields = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, u32>(5)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if fields.len() != NAMES.len()
        || fields.iter().enumerate().any(|(index, row)| {
            let integer = ["day", "query", "confirmed_claims", "created", "updated"]
                .contains(&row.0.as_str());
            row.0 != NAMES[index]
                || row.1 != if integer { "INTEGER" } else { "TEXT" }
                || row.2 != (index != 0)
                || row.3 != u32::from(index == 0)
        })
    {
        return Err(Error::Storage);
    }
    for (name, expected) in [
        ("battlepass_identity_state", ["identity", "state"]),
        ("battlepass_role_state", ["role_key", "state"]),
    ] {
        let index: Option<(String, String)> = db
            .query_row(
                "SELECT type,tbl_name FROM sqlite_master WHERE name=?",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|_| Error::Storage)?;
        if index != Some(("index".into(), TABLE.into())) {
            return Err(Error::Storage);
        }
        let sql = match name {
            "battlepass_identity_state" => "PRAGMA index_info(battlepass_identity_state)",
            _ => "PRAGMA index_info(battlepass_role_state)",
        };
        let mut query = db.prepare(sql).map_err(|_| Error::Storage)?;
        let actual = query
            .query_map([], |row| row.get::<_, String>(2))
            .map_err(|_| Error::Storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Error::Storage)?;
        if actual != expected {
            return Err(Error::Storage);
        }
    }
    // The final original Pass lease replays the table under the same held
    // connection. Extra triggers/index predicates must not rewrite or filter
    // that original owner while the claim is entering the socket.
    let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='battlepass_runs'",[],|r|r.get(0)).map_err(|_|Error::Storage)?;
    let indexes=db.prepare("PRAGMA index_list(battlepass_runs)").map_err(|_|Error::Storage)?.query_map([],|r|Ok((r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?))).map_err(|_|Error::Storage)?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|Error::Storage)?;
    let expected=[("sqlite_autoindex_battlepass_runs_1".into(),true,"pk".into(),false),("battlepass_identity_state".into(),false,"c".into(),false),("battlepass_role_state".into(),false,"c".into(),false)];
    if triggers!=0||indexes.len()!=expected.len()||expected.iter().any(|row|!indexes.contains(row)){return Err(Error::Storage);}
    Ok(())
}
fn create(db: &Connection) -> Result<(), Error> {
    schema(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS battlepass_runs (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,run_id TEXT NOT NULL,
        day INTEGER NOT NULL,query INTEGER NOT NULL,canonical TEXT NOT NULL,target_json TEXT NOT NULL,
        state TEXT NOT NULL,confirmed_claims INTEGER NOT NULL,progress_json TEXT NOT NULL,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS battlepass_identity_state ON battlepass_runs(identity,state);
        CREATE INDEX IF NOT EXISTS battlepass_role_state ON battlepass_runs(role_key,state);",
    ).map_err(|_|Error::Storage)?;
    schema(db)
}

struct Row {
    id: String,
    target: StoredTarget,
    target_raw: String,
    progress: Progress,
    progress_raw: String,
}
fn encode<T: Serialize>(value: &T) -> Result<String, Error> {
    data::encode(value).map_err(|_| Error::Storage)
}
fn role_key(target: &StoredTarget) -> Result<String, Error> {
    crate::legacy_admission::battlepass::receipt_key(target.rid, &target.server)
        .map_err(|_| Error::Storage)
}
type BudgetLink = (String, i64, String, i64, Option<i64>, i64, String);

fn budget_link(db: &Connection, row: &Row) -> Result<(), Error> {
    if !Journal::exists(db, "entries")? {
        return if row.target.recipe.cost == 0 {
            Ok(())
        } else {
            Err(Error::Storage)
        };
    }
    let value: Option<BudgetLink> = db
        .query_row(
            "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",
            [&row.id],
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
        .optional()
        .map_err(|_| Error::Storage)?;
    if row.target.recipe.cost == 0 {
        return if value.is_none() {
            Ok(())
        } else {
            Err(Error::Storage)
        };
    }
    let value = value.ok_or(Error::Storage)?;
    let cost = i64::from(row.target.recipe.cost);
    let expected = if row.progress.state() == "not_sent" {
        ("cancelled", None, 0i64)
    } else if row.progress.debit().is_some() {
        (
            "confirmed",
            Some(cost),
            i64::try_from(row.progress.income(&row.target)).map_err(|_| Error::Storage)?,
        )
    } else if value.6 == "accounted" && row.progress.pending() {
        if !Journal::exists(db, "resolution_audit")? {
            return Err(Error::Storage);
        }
        let audit: (String, String, String, i64, String, i64) = db
            .query_row(
                "SELECT identity,original_state,resolution,reserved,evidence,created
             FROM resolution_audit WHERE entry_id=?",
                [&row.id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .map_err(|_| Error::Storage)?;
        if audit.0 != row.target.identity
            || audit.1 != "pending"
            || audit.2 != "accounted"
            || audit.3 != cost
            || audit.4.is_empty()
            || audit.5 <= 0
        {
            return Err(Error::Storage);
        }
        ("accounted", Some(cost), 0)
    } else {
        ("pending", None, 0)
    };
    if value
        != (
            row.target.identity.clone(),
            row.target.day,
            "pass".into(),
            cost,
            expected.1,
            expected.2,
            expected.0.into(),
        )
    {
        return Err(Error::Storage);
    }
    Ok(())
}
fn rows(db: &Connection, identity: &str, key: Option<&str>) -> Result<Vec<Row>, Error> {
    schema(db)?;
    if !Journal::exists(db, TABLE)? {
        return Ok(vec![]);
    }
    let mut statement = db
        .prepare(
            "SELECT id,identity,role_key,run_id,day,query,canonical,target_json,state,
         confirmed_claims,progress_json,created,updated FROM battlepass_runs
         WHERE identity=? OR role_key=? ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut source = statement
        .query(params![identity, key.unwrap_or("")])
        .map_err(|_| Error::Storage)?;
    let mut output = Vec::new();
    while let Some(raw) = source.next().map_err(|_| Error::Storage)? {
        if output.len() >= 100_000 {
            return Err(Error::Storage);
        }
        let id: String = raw.get(0).map_err(|_| Error::Storage)?;
        let identity: String = raw.get(1).map_err(|_| Error::Storage)?;
        let key: String = raw.get(2).map_err(|_| Error::Storage)?;
        let run: String = raw.get(3).map_err(|_| Error::Storage)?;
        let day: i64 = raw.get(4).map_err(|_| Error::Storage)?;
        let query: u16 = raw.get(5).map_err(|_| Error::Storage)?;
        let canonical: String = raw.get(6).map_err(|_| Error::Storage)?;
        let target_raw: String = raw.get(7).map_err(|_| Error::Storage)?;
        let state: String = raw.get(8).map_err(|_| Error::Storage)?;
        let claims: usize = raw.get(9).map_err(|_| Error::Storage)?;
        let progress_raw: String = raw.get(10).map_err(|_| Error::Storage)?;
        let created: i64 = raw.get(11).map_err(|_| Error::Storage)?;
        let updated: i64 = raw.get(12).map_err(|_| Error::Storage)?;
        let target: StoredTarget = data::decode(&target_raw).map_err(|_| Error::Storage)?;
        let progress: Progress = data::decode(&progress_raw).map_err(|_| Error::Storage)?;
        crate::migration_lineage::with_record(db,&target_raw,||progress.validate(&target),|_|"迁移历史来源校验失败".to_owned()).map_err(|_|Error::Storage)?;
        if !data::id(&id)
            || identity != target.identity
            || key != role_key(&target)?
            || run != target.run_id
            || day != target.day
            || query != target.query
            || canonical != target.canonical().map_err(|_| Error::Storage)?
            || state != progress.state()
            || claims != progress.confirmed_claims(&target)
            || progress
                .native_close
                .as_ref()
                .is_some_and(|close| close.receipt != id)
            || created <= 0
            || updated < created
        {
            return Err(Error::Storage);
        }
        let row = Row {
            id,
            target,
            target_raw,
            progress,
            progress_raw,
        };
        budget_link(db, &row)?;
        output.push(row);
    }
    Ok(output)
}

/// Replay every existing Pass row with the original strict rows/Progress reader
/// while the source-switch or updater already holds this exact Connection.
/// This only refuses unresolved/corrupt state; it never rewrites old receipts.
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    schema(db)?;
    if !Journal::exists(db,TABLE)? {return Ok(());}
    let mut query=db.prepare("SELECT DISTINCT identity FROM battlepass_runs ORDER BY identity").map_err(|_|Error::Storage)?;
    let mut cursor=query.query([]).map_err(|_|Error::Storage)?;
    let mut identities=Vec::new();
    while let Some(row)=cursor.next().map_err(|_|Error::Storage)? {
        if identities.len()>=100_000 {return Err(Error::Storage);}
        identities.push(row.get::<_,String>(0).map_err(|_|Error::Storage)?);
    }
    drop(cursor);drop(query);
    for identity in identities {
        if !crate::spending::is_full_approval_active() && rows(db,&identity,None)?.iter().any(|row|row.progress.pending()) {return Err(Error::Pending);}
    }
    Ok(())
}

pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool, Error> {
    Ok(rows(db, identity, None)?
        .iter()
        .any(|row| row.progress.pending()))
}
pub(crate) fn check_foreign_reservation(db: &Connection, identity: &str) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() && validate_storage(db, identity)? {
        Err(Error::Pending)
    } else {
        Ok(())
    }
}
pub(super) fn check_foreign_role_reservation274(
    db: &Connection,
    owner: &super::role_owner::RoleOwner,
) -> Result<(), Error> {
    let (rid, server) = owner.actual_role274();
    let key = crate::legacy_admission::battlepass::receipt_key(rid, server)
        .map_err(|_| Error::Invalid)?;
    if !crate::spending::is_full_approval_active() && rows(db, owner.identity(), Some(&key))?
        .iter()
        .any(|row| row.progress.pending())
    {
        Err(Error::Pending)
    } else {
        Ok(())
    }
}

fn diamond_fence(db: &Connection, identity: &str, own: Option<&Row>) -> Result<(), Error> {
    if !Journal::exists(db, "entries")? {
        return Ok(());
    }
    let mut statement = db
        .prepare(
            "SELECT id,day,category,reserved,spent,income,state,created,updated
         FROM entries WHERE identity=? ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut source = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut count = 0;
    while let Some(row) = source.next().map_err(|_| Error::Storage)? {
        count += 1;
        if count > 100_000 {
            return Err(Error::Storage);
        }
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(1).map_err(|_| Error::Storage)?;
        let category: String = row.get(2).map_err(|_| Error::Storage)?;
        let reserved: i64 = row.get(3).map_err(|_| Error::Storage)?;
        let spent: Option<i64> = row.get(4).map_err(|_| Error::Storage)?;
        let income: i64 = row.get(5).map_err(|_| Error::Storage)?;
        let state: String = row.get(6).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(7).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(8).map_err(|_| Error::Storage)?;
        if id.is_empty()
            || day <= 0
            || reserved < 0
            || income < 0
            || spent.is_some_and(|v| v < 0)
            || !crate::spending::CATEGORIES.contains(&category.as_str())
            || !["pending", "confirmed", "accounted", "cancelled"].contains(&state.as_str())
            || ["confirmed", "accounted"].contains(&state.as_str()) && spent.is_none()
            || state == "pending" && spent.is_some()
            || created <= 0
            || updated < created
        {
            return Err(Error::Storage);
        }
        if own.is_some_and(|owner| owner.id == id && owner.target.recipe.cost > 0) {
            budget_link(db, own.ok_or(Error::Changed)?)?;
        } else if !crate::spending::is_full_approval_active() && (state == "pending"
            || state == "accounted" && (reserved > 50 || category == "pass"))
        {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
fn foreign(
    journal: &Journal,
    db: &Connection,
    key: Option<&str>,
    owner: Option<&Row>,
) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() {
    if let Some(role)=&journal.role_owner{super::crossarena::check_role_pending(db,role)?;super::crossladder::check_role_pending(db,role)?;super::elitematch::check_role_pending(db,role)?;super::gemrealm::check_role_pending(db,role)?;super::arena_team::check_role_pending(db,role)?;super::shop_purchase::check_role_pending(db,role)?;super::guild_modes::check_role_pending(db,role)?;super::home_progression::check_role_pending(db,role)?;super::stargod_draw::check_role_pending(db,role)?;super::trial_training::check_role_pending(db,role)?;super::practise_primus::check_role_pending(db,role)?;super::additional_play::check_role_pending(db,role)?;crate::economic::helper::check_role_pending(db,role)?;}
    if let Some(role)=journal.role_owner.as_ref(){super::blackshop::check_role_pending(db,role)?;super::interstellar::check_role_pending(db,role)?;}
    else{super::crossarena::check_identity_pending(db,&journal.identity)?;super::crossladder::check_identity_pending(db,&journal.identity)?;super::elitematch::check_identity_pending(db,&journal.identity)?;super::gemrealm::check_identity_pending(db,&journal.identity)?;super::arena_team::check_identity_pending(db,&journal.identity)?;super::shop_purchase::check_identity_pending(db,&journal.identity)?;super::guild_modes::check_identity_pending(db,&journal.identity)?;super::home_progression::check_identity_pending(db,&journal.identity)?;super::stargod_draw::check_identity_pending(db,&journal.identity)?;super::trial_training::check_identity_pending(db,&journal.identity)?;super::practise_primus::check_identity_pending(db,&journal.identity)?;super::blackshop::check_identity_pending(db,&journal.identity)?;super::interstellar::check_identity_pending(db,&journal.identity)?;}
    crate::economic::stonedun::check_journal_reservation(db, journal)?;
    if Journal::records_in(db, &journal.identity)?
        .iter()
        .any(|row| row.state.pending())
        || tower::validate_storage(db, &journal.identity)?
        || equipment_daily_selected::validate_storage(db, &journal.identity)?
        || quickbattle::validate_storage(db, &journal.identity)?
    {
        return Err(Error::Pending);
    }
    }
    if !crate::spending::is_full_approval_active() { for row in rows(db, &journal.identity, key)? {
        if row.progress.pending()
            && !owner.is_some_and(|own| {
                own.id == row.id
                    && own.target_raw == row.target_raw
                    && own.progress_raw == row.progress_raw
            })
        {
            return Err(Error::Pending);
        }
    }
    } diamond_fence(db, &journal.identity, owner)
}

fn history(target: &StoredTarget, previous: &[Row]) -> Result<(), Error> {
    let (rules, _) = data::rules().map_err(|_| Error::Storage)?;
    let current =
        crate::battlepass::State::parse(target.query, target.initial.frame.data.clone(), &rules)
            .map_err(|_| Error::Storage)?;
    let confirmed = previous
        .iter()
        .filter(|row| row.target.identity == target.identity && row.target.run_id == target.run_id)
        .try_fold(0usize, |sum, row| {
            sum.checked_add(row.progress.confirmed_claims(&row.target))
                .ok_or(Error::Storage)
        })?;
    let options =
        crate::battlepass::Options::parse(Some(&target.options)).map_err(|_| Error::Invalid)?;
    if confirmed
        .checked_add(target.remaining as usize)
        .ok_or(Error::Storage)?
        > options.max_claim as usize
    {
        return Err(Error::Changed);
    }
    for row in previous {
        if row.target.rid != target.rid
            || row.target.server != target.server
            || row.target.query != target.query
            || row.progress.pending()
            || row.progress.state() == "not_sent"
        {
            continue;
        }
        if row.target_raw == encode(target)? {
            return Err(Error::Confirmed);
        }
        if matches!(target.query, 24952 | 29331 | 29620)
            && row
                .target
                .deadline
                .zip(target.deadline)
                .is_some_and(|(old, new)| new.checked_add(3).is_none_or(|bound| bound < old))
        {
            return Err(Error::Changed);
        }
        if matches!(target.query, 29331 | 29620)
            && row
                .target
                .deadline
                .zip(target.deadline)
                .is_some_and(|(old, new)| old.abs_diff(new) <= 3)
        {
            if row.target.recipe.actions[0].group != target.recipe.actions[0].group {
                return Err(Error::Changed);
            }
            let claimed = current.claimed_tracks().map_err(|_| Error::Changed)?;
            let final_state = match row.progress.terminal.as_ref() {
                Some(Terminal::ManagedDelivery { final_state, .. }) => final_state,
                _ => return Err(Error::Storage),
            };
            let previous_state = crate::battlepass::State::parse(
                row.target.query,
                final_state.frame.data.clone(),
                &rules,
            )
            .map_err(|_| Error::Storage)?;
            let previously_claimed = previous_state
                .claimed_tracks()
                .map_err(|_| Error::Storage)?;
            if previous_state.value()["junior_status"] == 1 && current.value()["junior_status"] != 1
                || previous_state.value()["senior_status"] == 1
                    && current.value()["senior_status"] != 1
                || previously_claimed
                    .junior
                    .iter()
                    .any(|id| !claimed.junior.contains(id))
                || previously_claimed
                    .senior
                    .iter()
                    .any(|id| !claimed.senior.contains(id))
            {
                return Err(Error::Changed);
            }
            if row.target.recipe.cost > 0 && target.recipe.cost > 0 {
                return Err(Error::Confirmed);
            }
        }
        if target.query == 24952
            && row.target.deadline == target.deadline
            && row.target.initial.frame.data["period"] == target.initial.frame.data["period"]
        {
            let last = row
                .progress
                .steps
                .last()
                .and_then(|step| step.after.as_ref())
                .ok_or(Error::Storage)?;
            let previous = crate::battlepass::State::parse(24952, last.frame.data.clone(), &rules)
                .map_err(|_| Error::Storage)?;
            for old in previous.value()["list"].as_array().ok_or(Error::Storage)? {
                let new = current.value()["list"]
                    .as_array()
                    .ok_or(Error::Storage)?
                    .iter()
                    .find(|new| new["id"] == old["id"])
                    .ok_or(Error::Changed)?;
                if old["award_status"] == 1 && new["award_status"] != 1
                    || old["rmb_award_status"] == 1 && new["rmb_award_status"] != 1
                {
                    return Err(Error::Changed);
                }
            }
        }
        // Prayer equal counts may legitimately recur in later cycles.
    }
    Ok(())
}

impl Journal {
    pub(crate) fn pass_path(&self) -> &Path {
        &self.path
    }
    pub(crate) fn pass_pending(&self) -> Result<bool, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(false);
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        validate_storage(&db, &self.identity)
    }
    pub(crate) fn pass_preflight(&self, rid: u32, server: &str) -> Result<(), Error> {
        self.check_bound_role(rid, server)?;
        self.check_selected_equipment_legacy_admission()?;
        self.checked_paths()?;
        let key = crate::legacy_admission::battlepass::receipt_key(rid, server)
            .map_err(|_| Error::Invalid)?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(());
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        Self::schema(&db)?;
        foreign(self, &db, Some(&key), None)
    }
    pub(crate) fn reserve_pass(&self, target: NativeTarget) -> Result<PassPermit, Error> {
        #[cfg(all(test,windows))]
        crate::transport::recruit_native_read::action::reverse127_writer(
            if target.stored().recipe.cost>0 {"pass-paid"}else{"pass-free"},&self.path,&self.identity);
        target.recheck().map_err(|_| Error::Changed)?;
        let stored = target.stored();
        self.check_bound_role(stored.rid, &stored.server)?;
        if stored.identity != self.identity || target.admission().path() != self.path {
            return Err(Error::Changed);
        }
        let raw = encode(stored)?;
        let progress = Progress::reserved(stored);
        progress.validate(stored).map_err(|_| Error::Invalid)?;
        let progress_raw = encode(&progress)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let key = role_key(stored)?;
        #[cfg(all(test,windows))]
        review_v8::point("reserve");
        target.admission().prepare_original_journal().map_err(|_|Error::Changed)?;
        let reservation = self.database(|db| {
            foreign(self, db, Some(&key), None)?;
            history(stored, &rows(db, &self.identity, Some(&key))?)?;
            if stored.recipe.cost > 0 {
                target
                    .gate()
                    .ok_or(Error::Changed)?
                    .reserve_pass_in(db, &self.path, &id, stored)
                    .map_err(|_| Error::Pending)?;
            }
            create(db)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO battlepass_runs VALUES (?,?,?,?,?,?,?,?,'reserved',0,?,?,?)",
                params![
                    id,
                    self.identity,
                    key,
                    stored.run_id,
                    stored.day,
                    stored.query,
                    stored.canonical().map_err(|_| Error::Invalid)?,
                    raw,
                    progress_raw,
                    now,
                    now
                ],
            )
            .map_err(|_| Error::Storage)?;
            rows(db, &self.identity, Some(&key))?;
            Ok(())
        });
        if let Err(error) = reservation {
            target.admission().retain_sentinel();
            return Err(error);
        }
        let permit = PassPermit {
            journal: self.clone(),
            id,
            target,
            target_raw: raw,
            progress,
            progress_raw,
            clean: false,
        };
        permit.reopen()?;
        Ok(permit)
    }
}

pub(crate) struct PassWireOwner {
    id: String,
    target_raw: String,
    progress_raw: String,
    target: NativeTarget,
    index: usize,
    before: crate::pass_receipt_model::StateFact,
    wire: Wire,
}
impl PassWireOwner {
    pub(crate) fn receipt_id(&self) -> &str {
        &self.id
    }
    pub(crate) fn wire(&self) -> &Wire {
        &self.wire
    }
    pub(crate) fn matches(
        &self,
        target: &NativeTarget,
        index: usize,
        before: &crate::pass_receipt_model::StateFact,
    ) -> bool {
        self.target.same(target) && self.index == index && self.before == *before
    }
}

pub(crate) struct PassPermit {
    journal: Journal,
    id: String,
    target: NativeTarget,
    target_raw: String,
    progress: Progress,
    progress_raw: String,
    clean: bool,
}
impl Drop for PassPermit {
    fn drop(&mut self) {
        if !self.clean {
            self.target.admission().retain_sentinel();
        }
    }
}
#[derive(Clone, Copy)]
enum BudgetChange {
    None,
    Debit,
    Refund,
    Unsent,
}
impl PassPermit {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn progress(&self) -> &Progress {
        &self.progress
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "passReceipt":self.id,"state":self.progress.state(),
            "confirmedClaims":self.progress.confirmed_claims(self.target.stored()),
            "verifiedResourceDelivery":self.progress.state()=="confirmed",
            "resourceVerification":if self.progress.state()=="native_confirmed" {
                "NotMeasuredByOriginalContract"
            }else if self.progress.state()=="confirmed" {"Verified"}else{"Unresolved"},
            "confirmedDebit":self.progress.debit().map(|_|self.target.stored().recipe.cost),
            "verifiedRefund":self.progress.income(self.target.stored()),
            "awaitingNativeClose":self.progress.awaiting_native_close,
            "nativeCloseRecorded":self.progress.native_close.is_some(),
        })
    }
    fn original(&self, db: &Connection) -> Result<Row, Error> {
        let row = rows(
            db,
            &self.journal.identity,
            Some(&role_key(self.target.stored())?),
        )?
        .into_iter()
        .find(|row| row.id == self.id)
        .ok_or(Error::Changed)?;
        if row.target_raw != self.target_raw || row.progress_raw != self.progress_raw || self.clean
        {
            return Err(Error::Changed);
        }
        foreign(&self.journal, db, Some(&role_key(&row.target)?), Some(&row))?;
        Ok(row)
    }
    fn reopen(&self) -> Result<(), Error> {
        self.target.recheck().map_err(|_| Error::Changed)?;
        self.journal.checked_paths()?;
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        let row = rows(
            &db,
            &self.journal.identity,
            Some(&role_key(self.target.stored())?),
        )?
        .into_iter()
        .find(|row| row.id == self.id)
        .ok_or(Error::Changed)?;
        if row.target_raw != self.target_raw || row.progress_raw != self.progress_raw {
            return Err(Error::Changed);
        }
        Ok(())
    }
    fn save(&mut self, proposed: Progress, budget: BudgetChange) -> Result<(), Error> {
        self.target.recheck().map_err(|_| Error::Changed)?;
        proposed
            .validate(self.target.stored())
            .map_err(|_| Error::Proof)?;
        let raw = encode(&proposed)?;
        self.journal.database(|db| {
            self.original(db)?;
            if self.target.stored().recipe.cost > 0 {
                let gate = self.target.gate().ok_or(Error::Changed)?;
                match budget {
                    BudgetChange::None => {}
                    BudgetChange::Debit => gate
                        .confirm_pass_debit_in(
                            db,
                            &self.journal.path,
                            &self.id,
                            self.target.stored(),
                            &proposed,
                        )
                        .map_err(|_| Error::Changed)?,
                    BudgetChange::Refund => gate
                        .record_pass_refund_in(
                            db,
                            &self.journal.path,
                            &self.id,
                            self.target.stored(),
                            &proposed,
                        )
                        .map_err(|_| Error::Changed)?,
                    BudgetChange::Unsent => gate
                        .cancel_pass_unsent_in(
                            db,
                            &self.journal.path,
                            &self.id,
                            self.target.stored(),
                            &proposed,
                        )
                        .map_err(|_| Error::Changed)?,
                }
            }
            if db.execute(
                "UPDATE battlepass_runs SET state=?,confirmed_claims=?,progress_json=?,updated=?
                 WHERE id=? AND identity=? AND target_json=? AND progress_json=?",
                params![proposed.state(),proposed.confirmed_claims(self.target.stored()),raw,
                    chrono::Utc::now().timestamp(),self.id,self.journal.identity,self.target_raw,
                    self.progress_raw],
            ).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            rows(
                db,
                &self.journal.identity,
                Some(&role_key(self.target.stored())?),
            )?;
            self.target.recheck().map_err(|_| Error::Changed)?;
            Ok(())
        })?;
        self.progress = proposed;
        self.progress_raw = raw;
        #[cfg(all(test,windows))]
        review_v8::after_state_commit(&self.progress);
        self.reopen()
    }
    pub(crate) fn reserve_next(&mut self, step: &NativeStep) -> Result<(), Error> {
        if !step.matches(&self.target)
            || !self.progress.pending()
            || self.progress.terminal.is_some()
            || step.index() != self.progress.steps.len()
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.steps.push(Step {
            before: step.fact().clone(),
            wire: None,
            ack: None,
            after: None,
            debit: None,
        });
        self.save(proposed, BudgetChange::None)
    }
    pub(crate) fn handoff(&mut self, proof: NativeWire) -> Result<PassWireOwner, Error> {
        let index = self.progress.steps.len() - 1;
        let step = &self.progress.steps[index];
        if !self.progress.pending()
            || self.progress.terminal.is_some()
            || step.wire.is_some()
            || !proof.matches(&self.target, index, &step.before)
        {
            return Err(Error::Changed);
        }
        let before = step.before.clone();
        let mut proposed = self.progress.clone();
        proposed.steps[index].wire = Some(proof.stored().clone());
        self.save(proposed, BudgetChange::None)?;
        Ok(PassWireOwner {
            id: self.id.clone(),
            target_raw: self.target_raw.clone(),
            progress_raw: self.progress_raw.clone(),
            target: self.target.clone(),
            index,
            before,
            wire: proof.stored().clone(),
        })
    }
    pub(crate) fn record_state(&mut self, proof: &StateProof) -> Result<(), Error> {
        let index = self.progress.steps.len() - 1;
        let step = &self.progress.steps[index];
        let wire = step.wire.as_ref().ok_or(Error::Changed)?;
        if !self.progress.pending()
            || self.progress.terminal.is_some()
            || step.after.is_some()
            || !proof.matches(&self.target, &self.id, index, wire)
            || step.ack.as_ref() != Some(proof.ack())
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.steps[index].ack = Some(proof.ack().clone());
        proposed.steps[index].after = Some(proof.after().clone());
        self.save(proposed, BudgetChange::None)
    }
    pub(crate) fn record_ack(&mut self, proof: &AckProof) -> Result<(), Error> {
        let index = self.progress.steps.len() - 1;
        let step = &self.progress.steps[index];
        if !self.progress.pending()
            || self.progress.terminal.is_some()
            || step.ack.is_some()
            || !proof.matches(
                &self.target,
                &self.id,
                index,
                step.wire.as_ref().ok_or(Error::Changed)?,
            )
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.steps[index].ack = Some(proof.ack().clone());
        self.save(proposed, BudgetChange::None)
    }
    pub(crate) fn record_debit(&mut self, proof: &DebitProof) -> Result<(), Error> {
        let step = &self.progress.steps[0];
        if !self.progress.pending()
            || self.progress.terminal.is_some()
            || self.progress.steps.len() != 1
            || step.debit.is_some()
            || !proof.matches(
                &self.target,
                &self.id,
                step.wire.as_ref().ok_or(Error::Changed)?.cursor,
            )
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.steps[0].debit = Some(proof.resources().clone());
        self.save(proposed, BudgetChange::Debit)
    }
    pub(crate) fn complete(&mut self, proof: &Completion) -> Result<(), Error> {
        if !self.progress.pending()
            || self.progress.terminal.is_some()
            || !proof.matches(&self.target, &self.id, &self.progress)
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.terminal = Some(proof.terminal().clone());
        proposed.awaiting_native_close = true;
        self.save(proposed, BudgetChange::Refund)
    }
    pub(crate) fn close_after_native_check(&mut self, proof: NativeClose) -> Result<(), Error> {
        if !self.progress.awaiting_native_close
            || self.progress.native_close.is_some()
            || !proof.matches(&self.target, &self.id, &self.progress)
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.native_close = Some(proof.evidence().clone());
        // save commits and strictly reopens the close evidence with the fence still held.
        self.save(proposed, BudgetChange::None)?;
        if !proof.committed_matches(&self.target, &self.id, &self.progress) {
            return Err(Error::Proof);
        }
        let mut released = self.progress.clone();
        released.awaiting_native_close = false;
        released
            .validate(self.target.stored())
            .map_err(|_| Error::Proof)?;
        let raw = encode(&released)?;
        // Only this live sealed proof reaches the release after its committed evidence reopened.
        self.journal.database(|db| {
            self.original(db)?;
            if !proof.committed_matches(&self.target, &self.id, &self.progress) {
                return Err(Error::Proof);
            }
            if db
                .execute(
                    "UPDATE battlepass_runs SET progress_json=?,updated=?
                 WHERE id=? AND identity=? AND target_json=? AND progress_json=?",
                    params![
                        raw,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.target_raw,
                        self.progress_raw
                    ],
                )
                .map_err(|_| Error::Storage)?
                != 1
            {
                return Err(Error::Changed);
            }
            let row = rows(
                db,
                &self.journal.identity,
                Some(&role_key(self.target.stored())?),
            )?
            .into_iter()
            .find(|row| row.id == self.id)
            .ok_or(Error::Changed)?;
            if row.target_raw != self.target_raw
                || row.progress_raw != raw
                || row.progress.pending()
            {
                return Err(Error::Changed);
            }
            self.target.recheck().map_err(|_| Error::Changed)?;
            Ok(())
        })?;
        self.progress = released;
        self.progress_raw = raw;
        self.clean = true;
        #[cfg(all(test,windows))]
        review_v8::point("released");
        Ok(())
    }
    pub(crate) fn cancel_never_handed(&mut self) -> Result<(), Error> {
        if self.progress.terminal.is_some()
            || self.progress.steps.len() != 1
            || self.progress.steps[0].wire.is_some()
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.terminal = Some(Terminal::NotSent {
            original_sha256: data::hash(self.target_raw.as_bytes()),
        });
        self.save(proposed, BudgetChange::Unsent)?;
        self.clean = true;
        Ok(())
    }
    pub(crate) fn retain_unknown(&mut self, detail: &str) -> Result<(), Error> {
        self.target.admission().retain_sentinel();
        if !self.progress.pending()
            || detail.is_empty()
            || detail.len() > 2048
            || self.progress.unknown.len() >= 16
        {
            return Err(Error::Changed);
        }
        let mut proposed = self.progress.clone();
        proposed.unknown.push(detail.into());
        self.save(proposed, BudgetChange::None)
    }
}

#[cfg(test)]
#[path = "pass_receipt_tests.rs"]
mod tests;

#[path="battlepass_terminal_v8.rs"]
mod complete_daily_v8;
pub(crate) use complete_daily_v8::DailyPassTerminalV8;

#[cfg(all(test,windows))]#[path="battlepass_review_hooks_v8.rs"]pub(crate) mod review_v8;

/// The same-database immediate transaction holds other writers through write_all.
/// It changes no rows and always rolls back when the socket lease ends.
pub(crate) struct PassSocketGuardV8 { db:Connection }
impl Drop for PassSocketGuardV8 { fn drop(&mut self) { let _=self.db.execute_batch("ROLLBACK"); } }
impl PassWireOwner {
    pub(crate) fn socket_guard_v8(&self)->Result<PassSocketGuardV8,Error> {
        self.target.recheck().map_err(|_|Error::Changed)?;
        let journal=self.target.admission().journal();journal.checked_paths()?;
        #[cfg(all(test,windows))]review_v8::point("helper-final-before-open");
        let db=Connection::open_with_flags(journal.pass_path(),OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]review_v8::point("helper-final-before-sql");
        #[cfg(all(test,windows))]review_v8::point("socket-before-lock");
        #[cfg(all(test,windows))]
        let mut composite_origin_busy=review_v8::composite_origin_before_begin(&db).map_err(|_|Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))] {
            if let Some(scope)=composite_origin_busy.as_mut(){scope.locked();}
            drop(composite_origin_busy);
        }
        #[cfg(all(test,windows))]review_v8::point("socket-after-lock");
        let key=role_key(self.target.stored())?;
        let original=rows(&db,&journal.identity,Some(&key))?;
        let row=original.iter().find(|row|row.id==self.id).ok_or(Error::Changed)?;
        if row.target_raw!=self.target_raw||row.progress_raw!=self.progress_raw
            ||row.progress.steps.get(self.index).is_none_or(|step|step.before!=self.before||step.wire.as_ref()!=Some(&self.wire)||step.ack.is_some()||step.after.is_some()) {
            return Err(Error::Changed);
        }
        foreign(journal,&db,Some(&key),Some(row))?;
        super::bossrealm::check_role_pending(&db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
        super::guildsecret::check_role_pending(&db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
        // Same original Pass lock/connection; never acquire a second lease.
        super::endless2::check_role_pending(&db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
        super::blackshop::check_role_pending(&db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::interstellar::check_role_pending(&db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
        #[cfg(all(test,windows))]crate::transport::economic_socket_combination::record_lease("pass");
        journal.checked_paths()?;self.target.recheck().map_err(|_|Error::Changed)?;
        Ok(PassSocketGuardV8{db})
    }
}
