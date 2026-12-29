//! Versioned server-selected daily rows in the original economic journal.
use super::*;
use crate::{
    equipment_daily_selected::{StoredQuote, StoredTerminal, COIN, QUEST, ROOTS},
    transport::equipment_daily_selected::{SelectedPlan, SelectedProof},
};
use rusqlite::OptionalExtension;
use std::{collections::BTreeSet, sync::Arc};

const TABLE: &str = "equipment_daily_selected_v1";
const LIMIT: usize = 1024 * 1024;
const NAMES: [&str; 13] = [
    "id",
    "identity",
    "domain",
    "canonical",
    "action_json",
    "cost_json",
    "day",
    "quote_json",
    "state",
    "terminal_json",
    "unknown_json",
    "created",
    "updated",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
enum Action {
    EquipDailyServerSelected { root: u32 },
}
impl Action {
    fn from_quote(quote: &StoredQuote) -> Result<Self, Error> {
        if !ROOTS.contains(&quote.root) {
            return Err(Error::Invalid);
        }
        Ok(Self::EquipDailyServerSelected { root: quote.root })
    }
    fn canonical(day: i64) -> Result<String, Error> {
        encode(&json!(["equipment-daily", day, QUEST]), MAX_PROOF)
    }
    fn costs(&self) -> Value {
        let Self::EquipDailyServerSelected { root } = self;
        json!({"coin":COIN,"material":{"baseId":root-1,"quantity":3,
            "allocationPolicy":"server-selected"}})
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Terminal {
    EquipmentDailyServerSelectedConfirmedV1 { proof: StoredTerminal },
    DailyObjectiveObserved { proof: [crate::equipment_daily_selected::Frame; 3] },
    NotSentUnhandedV1,
}
fn objective_observed(quote:&StoredQuote, proof:&[crate::equipment_daily_selected::Frame;3])->Result<(),Error>{
    let [role,list,clock]=proof;
    let codec=Codec::bundled().map_err(|_|Error::Proof)?;
    let role_data=role.data(codec).map_err(|_|Error::Proof)?;
    let quests=list.data(codec).map_err(|_|Error::Proof)?;
    let at=clock.data(codec).map_err(|_|Error::Proof)?["time"].as_i64().ok_or(Error::Proof)?;
    let mut matching=quests["quest_list"].as_array().ok_or(Error::Proof)?.iter().filter(|q|q["id"]==QUEST);
    let q=matching.next().ok_or(Error::Proof)?;
    if [role.command,list.command,clock.command]!=[10301,10400,1199] || !(role.sequence<list.sequence && list.sequence<clock.sequence)
        || role_data["rid"]!=quote.role.rid || role_data["srv_id"]!=quote.role.server_id || role_data["name"]!=quote.role.name
        || quote.complete_daily_v8.is_none() || at<quote.time+60 || crate::spending::server_day(at).ok()!=Some(quote.day)
        || matching.next().is_some() || q["finish"]!=2 || q["progress"]!=json!([]) {return Err(Error::Proof);}
    Ok(())
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Unknown {
    quote_sha256: String,
    business_confirmed: bool,
    evidence: Value,
}
struct Row {
    id: String,
    quote: StoredQuote,
    raw: String,
    state: String,
    unknown: Vec<Unknown>,
}
impl Row {
    fn pending(&self) -> bool {
        matches!(self.state.as_str(), "reserved" | "attempted")
    }
}

fn schema(db: &Connection) -> Result<(), Error> {
    let kind: Option<String> = db
        .query_row(
            "SELECT type FROM sqlite_master WHERE name='equipment_daily_selected_v1'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| Error::Storage)?;
    let Some(kind) = kind else {
        return Ok(());
    };
    if kind != "table" || !Journal::exists(db, "economic_actions")? {
        return Err(Error::Storage);
    }
    let mut statement = db
        .prepare("PRAGMA table_info(equipment_daily_selected_v1)")
        .map_err(|_| Error::Storage)?;
    let columns = statement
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
    if columns.len() != NAMES.len()
        || columns.iter().enumerate().any(|(index, row)| {
            let integer = ["day", "created", "updated"].contains(&row.0.as_str());
            let nullable = index == 0 || row.0 == "terminal_json";
            row.0 != NAMES[index]
                || row.1 != if integer { "INTEGER" } else { "TEXT" }
                || row.2 == nullable
                || row.3 != u32::from(index == 0)
        })
    {
        return Err(Error::Storage);
    }
    Ok(())
}
fn create(db: &Connection) -> Result<(), Error> {
    schema(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS equipment_daily_selected_v1 (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,domain TEXT NOT NULL,canonical TEXT NOT NULL,
        action_json TEXT NOT NULL,cost_json TEXT NOT NULL,day INTEGER NOT NULL,
        quote_json TEXT NOT NULL,state TEXT NOT NULL,terminal_json TEXT,unknown_json TEXT NOT NULL,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);",
    )
    .map_err(|_| Error::Storage)?;
    schema(db)
}
fn rows(db: &Connection, identity: &str) -> Result<Vec<Row>, Error> {
    schema(db)?;
    if !digest_valid(identity) {
        return Err(Error::Invalid);
    }
    if !Journal::exists(db, TABLE)? {
        return Ok(vec![]);
    }
    let mut statement = db
        .prepare(
            "SELECT id,identity,domain,canonical,action_json,cost_json,
        day,quote_json,state,terminal_json,unknown_json,created,updated
        FROM equipment_daily_selected_v1 WHERE identity=? ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut output = Vec::new();
    let mut identifiers = BTreeSet::new();
    let mut confirmed = BTreeSet::new();
    let codec = Codec::bundled().map_err(|_| Error::Storage)?;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        if output.len() >= 100_000 {
            return Err(Error::Storage);
        }
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let stored_identity: String = row.get(1).map_err(|_| Error::Storage)?;
        let domain: String = row.get(2).map_err(|_| Error::Storage)?;
        let canonical: String = row.get(3).map_err(|_| Error::Storage)?;
        let action: String = row.get(4).map_err(|_| Error::Storage)?;
        let costs: String = row.get(5).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(6).map_err(|_| Error::Storage)?;
        let raw: String = row.get(7).map_err(|_| Error::Storage)?;
        if raw.len() > LIMIT {
            return Err(Error::Storage);
        }
        let quote: StoredQuote = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
        pure_proof_cache::validate(pure_proof_cache::Family::EquipmentQuote, &raw, || {
            quote.validate(codec).map(|_| ()).map_err(|_| Error::Storage)
        })?;
        let selected = Action::from_quote(&quote)?;
        let state: String = row.get(8).map_err(|_| Error::Storage)?;
        let terminal: Option<String> = row.get(9).map_err(|_| Error::Storage)?;
        let unknown: String = row.get(10).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(11).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(12).map_err(|_| Error::Storage)?;
        if id.len() != 32
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || !identifiers.insert(id.clone())
            || stored_identity != identity
            || domain != Domain::EquipmentDaily.key()
            || day != quote.day
            || canonical != Action::canonical(day)?
            || action != encode(&selected, MAX_PROOF)?
            || costs != encode(&selected.costs(), MAX_PROOF)?
            || raw != serde_json::to_string(&quote).map_err(|_| Error::Storage)?
            || !["reserved", "attempted", "confirmed", "not_sent", "observed_daily"].contains(&state.as_str())
            || unknown.len() > LIMIT
            || created <= 0
            || updated < created
        {
            return Err(Error::Storage);
        }
        let unknown: Vec<Unknown> = serde_json::from_str(&unknown).map_err(|_| Error::Storage)?;
        if unknown.len() > MAX_RESOLUTIONS
            || state == "reserved" && !unknown.is_empty()
            || unknown.iter().any(|event| {
                event.business_confirmed
                    || event.quote_sha256 != quote.hash().unwrap_or_default()
                    || !event.evidence.is_object()
            })
        {
            return Err(Error::Storage);
        }
        if matches!(state.as_str(), "reserved" | "attempted") {
            if terminal.is_some() {
                return Err(Error::Storage);
            }
        } else {
            let terminal = terminal.ok_or(Error::Storage)?;
            if terminal.len() > LIMIT {
                return Err(Error::Storage);
            }
            let parsed: Terminal = serde_json::from_str(&terminal).map_err(|_| Error::Storage)?;
            match parsed {
                Terminal::EquipmentDailyServerSelectedConfirmedV1 { proof }
                    if state == "confirmed" =>
                {
                    // Both inputs are immutable JSON; recheck row state and uniqueness on every read.
                    let key = format!("{raw}\0{terminal}");
                    pure_proof_cache::validate(pure_proof_cache::Family::EquipmentSettlement, &key, || {
                        proof.validate(&quote).map(|_| ()).map_err(|_| Error::Storage)
                    })?;
                    if !confirmed.insert(canonical) {
                        return Err(Error::Storage);
                    }
                }
                Terminal::DailyObjectiveObserved{proof} if state=="observed_daily"=>{
                    objective_observed(&quote,&proof).map_err(|_|Error::Storage)?;
                    if !confirmed.insert(canonical) {return Err(Error::Storage);}
                }
                Terminal::NotSentUnhandedV1 if state == "not_sent" => {}
                _ => return Err(Error::Storage),
            }
        }
        output.push(Row {
            id,
            quote,
            raw,
            state,
            unknown,
        });
    }
    Ok(output)
}

pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool, Error> {
    Ok(rows(db, identity)?.iter().any(Row::pending))
}
pub(crate) fn check_foreign_role_reservation297(
    db: &Connection,
    owner: &role_owner::RoleOwner,
) -> Result<(), Error> {
    check_equipment_role_pending(db, owner, false)
}
pub(super) fn check_other_equipment_role_pending(db: &Connection, journal: &Journal) -> Result<(), Error> {
    match &journal.role_owner {
        Some(owner) => check_equipment_role_pending(db, owner, true),
        None => Ok(()),
    }
}
fn check_equipment_role_pending(
    db: &Connection,
    owner: &role_owner::RoleOwner,
    skip_current_identity: bool,
) -> Result<(), Error> {
    schema(db)?;
    if !Journal::exists(db, TABLE)? {
        return Ok(());
    }
    let mut statement = db
        .prepare("SELECT DISTINCT identity FROM equipment_daily_selected_v1 ORDER BY identity")
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([]).map_err(|_| Error::Storage)?;
    let mut identities = Vec::new();
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        let identity: String = row.get(0).map_err(|_| Error::Storage)?;
        if identities.len() >= 100_000 || !digest_valid(&identity) {
            return Err(Error::Storage);
        }
        identities.push(identity);
    }
    let mut pending = false;
    Journal::schema(db)?;
    for identity in identities {
        if skip_current_identity && identity == owner.identity() { continue; }
        // Inspect all equipment records for alias ownership, but do not recursively
        // validate unrelated roles' battle and recruit journals at each send.
        let selected = rows(db, &identity)?;
        if selected.iter().any(|row| identity==owner.identity()
            || owner.matches_role(row.quote.role.rid,&row.quote.role.server_id)) {
            Journal::economic_records_only(db,&identity)?;
        }
        pending |= selected.iter().any(|row| {
            row.pending()
                && (identity == owner.identity()
                    || owner.matches_role(row.quote.role.rid, &row.quote.role.server_id))
        });
    }
    if pending { Err(Error::Pending) } else { Ok(()) }
}
pub(super) fn validate_legacy_links(
    db: &Connection,
    identity: &str,
    legacy: &[Record],
) -> Result<(), Error> {
    let selected = rows(db, identity)?;
    if selected.iter().any(Row::pending) && legacy.iter().any(|row| row.state.pending()) {
        return Err(Error::Storage);
    }
    for current in selected.iter().filter(|row| matches!(row.state.as_str(),"confirmed"|"observed_daily")) {
        let canonical = Action::canonical(current.quote.day)?;
        if legacy.iter().any(|row| {
            row.state == State::Confirmed
                && row.quote.action.canonical(row.quote.day).ok().as_ref() == Some(&canonical)
        }) {
            return Err(Error::Storage);
        }
    }
    Ok(())
}
pub(super) fn check_legacy_reserve(
    db: &Connection,
    identity: &str,
    quote: &Quote,
) -> Result<(), Error> {
    for row in rows(db, identity)? {
        if row.pending() {
            return Err(Error::Pending);
        }
        if matches!(row.state.as_str(),"confirmed"|"observed_daily")
            && Action::canonical(row.quote.day)? == quote.action.canonical(quote.day)?
        {
            return Err(Error::Confirmed);
        }
    }
    Ok(())
}
pub(crate) fn check_spending_reservation(db: &Connection, identity: &str) -> Result<(), Error> {
    if Journal::records_in(db, identity)?
        .iter()
        .any(|row| row.state.pending())
        || rows(db, identity)?.iter().any(Row::pending)
    {
        return Err(Error::Pending);
    }
    Ok(())
}
fn diamond_fence(db: &Connection, identity: &str, daily_day: Option<i64>) -> Result<(), Error> {
    if !Journal::exists(db, "entries")? {
        return Ok(());
    }
    let mut statement = db
        .prepare(
            "SELECT day,category,reserved,spent,income,state,created,updated,id
        FROM entries WHERE identity=? ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut count = 0;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        count += 1;
        let day: i64 = row.get(0).map_err(|_| Error::Storage)?;
        let category: String = row.get(1).map_err(|_| Error::Storage)?;
        let reserved: i64 = row.get(2).map_err(|_| Error::Storage)?;
        let spent: Option<i64> = row.get(3).map_err(|_| Error::Storage)?;
        let income: i64 = row.get(4).map_err(|_| Error::Storage)?;
        let state: String = row.get(5).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(6).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(7).map_err(|_| Error::Storage)?;
        if count > 100_000
            || day <= 0
            || !crate::spending::CATEGORIES.contains(&category.as_str())
            || reserved < 0
            || income < 0
            || spent.is_some_and(|value| value < 0)
            || !["pending", "confirmed", "accounted", "cancelled"].contains(&state.as_str())
            || matches!(state.as_str(), "confirmed" | "accounted") && spent.is_none()
            || state == "pending" && spent.is_some()
            || created <= 0
            || updated < created
        {
            return Err(Error::Storage);
        }
        if state == "pending" { return Err(Error::Pending); }
        if state == "accounted" && (reserved > 50 || category == "tower") {
            if let Some(now) = daily_day.filter(|_| crate::spending::is_full_approval_active()) {
                let id: String = row.get(8).map_err(|_| Error::Storage)?;
                if super::labyrinth::unrelated_daily_debits(db, identity, now)?.contains(&id) { continue; }
            }
            return Err(Error::Pending);
        }
    }
    Ok(())
}
fn owner_rows(
    journal: &Journal,
    db: &Connection,
    owner: Option<(&str, &str)>,
    canonical: Option<&str>, daily_day: Option<i64>,
) -> Result<(), Error> {
    equipment_daily_selected_foreign_in(db, journal)?;
    journal.check_other_economic_role_pending(db)?;
    check_other_equipment_role_pending(db, journal)?;
    diamond_fence(db, &journal.identity, daily_day)?;
    let mut found = owner.is_none();
    for row in rows(db, &journal.identity)? {
        if row.pending() {
            if !owner.is_some_and(|(id, raw)| row.id == id && row.raw == raw) {
                return Err(Error::Pending);
            }
            if found {
                return Err(Error::Storage);
            }
            found = true;
        }
        if matches!(row.state.as_str(),"confirmed"|"observed_daily") && canonical == Some(Action::canonical(row.quote.day)?.as_str())
        {
            return Err(Error::Confirmed);
        }
    }
    if !found {
        return Err(Error::Changed);
    }
    Ok(())
}
impl Journal {
    pub(crate) fn equipment_attempted_today(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        Ok(rows(&db,&self.identity)?.iter().any(|r|r.state=="attempted"&&r.quote.day==day&&r.quote.complete_daily_v8.is_some()))
    }
    pub(crate) fn observe_equipment_objective(&self,day:i64,packets:[Packet;3])->Result<(),Error>{
        let codec=Codec::bundled().map_err(|_|Error::Proof)?;
        let proof=packets.iter().map(|p|crate::equipment_daily_selected::Frame::capture(codec,p).map_err(|_|Error::Proof))
            .collect::<Result<Vec<_>,_>>()?.try_into().map_err(|_|Error::Proof)?;
        self.database(|db|{
            let mut found=rows(db,&self.identity)?.into_iter().filter(|r|r.state=="attempted"&&r.quote.day==day);
            let row=found.next().ok_or(Error::Changed)?;
            if found.next().is_some(){return Err(Error::Storage);}
            self.check_bound_role(row.quote.role.rid,&row.quote.role.server_id)?;
            objective_observed(&row.quote,&proof)?;
            let terminal=serde_json::to_string(&Terminal::DailyObjectiveObserved{proof}).map_err(|_|Error::Storage)?;
            if db.execute("UPDATE equipment_daily_selected_v1 SET state='observed_daily',terminal_json=?1,updated=MAX(updated,?2)
                WHERE id=?3 AND identity=?4 AND state='attempted' AND quote_json=?5 AND terminal_json IS NULL",
                params![terminal,chrono::Utc::now().timestamp(),row.id,self.identity,row.raw]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            rows(db,&self.identity)?;
            Ok(())
        })
    }
    pub(crate) fn expire_unhanded_equipment(&self, now:i64, day:i64) -> Result<usize,Error> {
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(0);}
        self.database(|db| {
            let mut count=0;
            for row in rows(db,&self.identity)? {
                if row.state!="reserved" || row.quote.day!=day || !row.unknown.is_empty()
                    || !owner.matches_role(row.quote.role.rid,&row.quote.role.server_id)
                    || row.quote.complete_daily_v8.is_none() || now.saturating_sub(row.quote.started)<600 {continue;}
                // handoff commits the exact quote as attempted before a sender can exist.
                // A competing handoff must compare the same reserved state under its lock.
                count+=db.execute("UPDATE equipment_daily_selected_v1 SET state='not_sent',
                    terminal_json=?1,updated=MAX(updated,?2) WHERE id=?3 AND identity=?4 AND day=?5
                    AND state='reserved' AND quote_json=?6 AND terminal_json IS NULL AND unknown_json='[]'
                    AND updated<=?7",params![encode(&Terminal::NotSentUnhandedV1,MAX_PROOF)?,now,
                    row.id,self.identity,day,row.raw,now-600]).map_err(|_|Error::Storage)?;
            }
            if count!=0 { rows(db,&self.identity)?; }
            Ok(count)
        })
    }
    pub(crate) fn check_selected_equipment_legacy_admission(&self) -> Result<(), Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(());
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        if validate_storage(&db, &self.identity)? {
            return Err(Error::Pending);
        }
        check_other_equipment_role_pending(&db, self)
    }
    #[cfg(test)]
    pub(crate) fn check_selected_equipment_admission(&self) -> Result<(), Error> {
        self.check_equipment_admission_on(None)
    }
    pub(crate) fn check_equipment_admission_on(&self, daily_day: Option<i64>) -> Result<(), Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(());
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        let tx=db.unchecked_transaction().map_err(|_|Error::Storage)?;
        owner_rows(self, &tx, None, None, daily_day)?;
        tx.rollback().map_err(|_|Error::Storage)
    }
    pub(crate) fn reserve_selected_equipment(
        &self,
        original: Arc<SelectedPlan>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<SelectedPermit, Error> {
        #[cfg(test)]
        let _busy = testing::reservation(self);
        original.admission().recheck().map_err(|_| Error::Changed)?;
        let held = original.admission().journal().map_err(|_| Error::Changed)?;
        if self.path != held.path || self.identity != held.identity {
            return Err(Error::Changed);
        }
        self.check_bound_role(
            original.admission().role().rid, &original.admission().role().server_id,
        )?;
        let quote = original.stored();
        // Old receipts can lack a bag window, but a new send must prove the material is present.
        if quote.inventory_v8.is_none() {
            return Err(Error::Proof);
        }
        quote
            .validate(Codec::bundled().map_err(|_| Error::Invalid)?)
            .map_err(|_| Error::Proof)?;
        let raw = serde_json::to_string(quote).map_err(|_| Error::Invalid)?;
        if raw.len() > LIMIT {
            return Err(Error::Invalid);
        }
        let canonical = Action::canonical(quote.day)?;
        let action = Action::from_quote(quote)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.database(|db| {
            check()?;
            owner_rows(self, db, None, Some(&canonical), original.admission().daily_v8().map(|_| quote.day))?;
            if Journal::records_in(db, &self.identity)?.iter().any(|row| {
                row.state == State::Confirmed
                    && row.quote.action.canonical(row.quote.day).ok().as_ref() == Some(&canonical)
            }) {
                return Err(Error::Confirmed);
            }
            create(db)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO equipment_daily_selected_v1 VALUES
                (?,?,?,?,?,?,?,?, 'reserved',NULL,'[]',?,?)",
                params![
                    id,
                    self.identity,
                    Domain::EquipmentDaily.key(),
                    canonical,
                    encode(&action, MAX_PROOF)?,
                    encode(&action.costs(), MAX_PROOF)?,
                    quote.day,
                    raw,
                    now,
                    now
                ],
            )
            .map_err(|_| Error::Storage)?;
            rows(db, &self.identity)?;
            check()
        })?;
        #[cfg(test)]
        self.selected_equipment_checkpoint(testing::Point::Reserved);
        let permit = SelectedPermit {
            journal: self.clone(),
            id,
            raw,
            original,
            local: Local::Reserved,daily_terminal:None,
        };
        permit.require_original_file("reserved", None)?;
        check()?;
        Ok(permit)
    }
}

pub(crate) struct SelectedHandoff {
    original: Arc<SelectedPlan>,
}
impl SelectedHandoff {
    pub(crate) fn original(&self) -> &Arc<SelectedPlan> {
        &self.original
    }
}
pub(crate) struct SelectedPermit {
    journal: Journal,
    id: String,
    raw: String,
    original: Arc<SelectedPlan>,
    local: Local,
    daily_terminal:Option<String>,
}
impl SelectedPermit {
    fn require_original_file(&self, expected: &str, terminal: Option<&str>) -> Result<(), Error> {
        self.journal.checked_paths()?;
        if !self.journal.path.is_file() {
            return Err(Error::Storage);
        }
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        if !rows(&db, &self.journal.identity)?
            .iter()
            .any(|row| row.id == self.id && row.raw == self.raw && row.state == expected)
        {
            return Err(Error::Changed);
        }
        if let Some(terminal) = terminal {
            let saved:Option<String>=db.query_row(
                "SELECT terminal_json FROM equipment_daily_selected_v1 WHERE id=? AND identity=?",
                params![self.id,self.journal.identity],|row|row.get(0),
            ).map_err(|_|Error::Storage)?;
            if saved.as_deref() != Some(terminal) {
                return Err(Error::Changed);
            }
        }
        self.journal.checked_paths()?;
        Ok(())
    }
    fn original_row(&self, db: &Connection, expected: &str) -> Result<Row, Error> {
        owner_rows(&self.journal, db, Some((&self.id, &self.raw)), None, self.original.admission().daily_v8().map(|_| self.original.stored().day))?;
        let row = rows(db, &self.journal.identity)?
            .into_iter()
            .find(|row| row.id == self.id)
            .ok_or(Error::Changed)?;
        if row.raw != self.raw || row.state != expected {
            return Err(Error::Changed);
        }
        Ok(row)
    }
    pub(crate) fn handoff(
        &mut self,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<SelectedHandoff, Error> {
        if self.local != Local::Reserved {
            return Err(Error::Changed);
        }
        self.require_original_file("reserved", None)?;
        self.journal.database(|db| {
            check()?;
            self.original_row(db, "reserved")?;
            let changed = db
                .execute(
                    "UPDATE equipment_daily_selected_v1
                SET state='attempted',updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state='reserved' AND quote_json=?",
                    params![
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.raw
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            self.original_row(db, "attempted")?;
            check()
        })?;
        self.local = Local::Handed;
        #[cfg(test)]
        self.journal
            .selected_equipment_checkpoint(testing::Point::Attempted);
        self.require_original_file("attempted", None)?;
        check()?;
        Ok(SelectedHandoff {
            original: Arc::clone(&self.original),
        })
    }
    pub(crate) fn confirm(
        &mut self,
        proof: SelectedProof,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Value, Error> {
        if self.local != Local::Handed || !Arc::ptr_eq(proof.original(), &self.original) {
            return Err(Error::Changed);
        }
        self.require_original_file("attempted", None)?;
        let evidence = proof
            .stored()
            .validate(self.original.stored())
            .map_err(|_| Error::Proof)?;
        if &evidence != proof.evidence() {
            return Err(Error::Proof);
        }
        let terminal = serde_json::to_string(&Terminal::EquipmentDailyServerSelectedConfirmedV1 {
            proof: proof.stored().clone(),
        })
        .map_err(|_| Error::Proof)?;
        if terminal.len() > LIMIT {
            return Err(Error::Proof);
        }
        #[cfg(test)]
        self.journal
            .selected_equipment_checkpoint(testing::Point::Proof);
        let saved = self.journal.database(|db| {
            check()?;
            self.original_row(db, "attempted")?;
            let changed = db
                .execute(
                    "UPDATE equipment_daily_selected_v1 SET state='confirmed',
                terminal_json=?,updated=MAX(updated,?) WHERE id=? AND identity=?
                AND state='attempted' AND quote_json=?",
                    params![
                        terminal,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.raw
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            if !rows(db, &self.journal.identity)?
                .iter()
                .any(|row| row.id == self.id && row.raw == self.raw && row.state == "confirmed")
            {
                return Err(Error::Changed);
            }
            let saved:Option<String>=db.query_row(
                "SELECT terminal_json FROM equipment_daily_selected_v1 WHERE id=? AND identity=?",
                params![self.id,self.journal.identity],|row|row.get(0),
            ).map_err(|_|Error::Storage)?;
            if saved.as_deref() != Some(terminal.as_str()) {
                return Err(Error::Changed);
            }
            #[cfg(test)]
            self.journal
                .selected_equipment_checkpoint(testing::Point::BeforeCommit);
            check()
        });
        self.local = if saved.is_ok() {
            Local::Finished
        } else {
            Local::Failed
        };
        if saved.is_ok(){self.daily_terminal=Some(terminal.clone());}
        saved?;
        #[cfg(test)]
        self.journal
            .selected_equipment_checkpoint(testing::Point::AfterCommit);
        self.require_original_file("confirmed", Some(&terminal))?;
        check()?;
        Ok(evidence)
    }
    pub(crate) fn record_unknown(&self, evidence: Value) -> Result<(), Error> {
        if self.local != Local::Handed || !evidence.is_object() {
            return Err(Error::Changed);
        }
        self.require_original_file("attempted", None)?;
        self.journal.database(|db|{
            let mut row=self.original_row(db,"attempted")?;
            if row.unknown.len()>=MAX_RESOLUTIONS { return Err(Error::Storage); }
            row.unknown.push(Unknown {
                quote_sha256:self.original.stored().hash().map_err(|_|Error::Proof)?,
                business_confirmed:false,evidence,
            });
            let raw=serde_json::to_string(&row.unknown).map_err(|_|Error::Proof)?;
            if raw.len()>LIMIT { return Err(Error::Proof); }
            let changed=db.execute("UPDATE equipment_daily_selected_v1 SET unknown_json=?,
                updated=MAX(updated,?) WHERE id=? AND identity=? AND state='attempted' AND quote_json=?",
                params![raw,chrono::Utc::now().timestamp(),self.id,self.journal.identity,self.raw])
                .map_err(|_|Error::Storage)?;
            if changed!=1 { return Err(Error::Changed); }
            self.original_row(db,"attempted")?;
            let saved:String=db.query_row(
                "SELECT unknown_json FROM equipment_daily_selected_v1 WHERE id=? AND identity=?",
                params![self.id,self.journal.identity],|row|row.get(0),
            ).map_err(|_|Error::Storage)?;
            if saved!=raw {return Err(Error::Changed);}
            Ok(())
        })
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::{
        collections::BTreeMap,
        sync::{Mutex, OnceLock},
    };
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub(crate) enum Point {
        BeforeReserve,
        Reserved,
        Attempted,
        Ack,
        Proof,
        BeforeCommit,
        AfterCommit,
        Publication,
    }
    type Key = (PathBuf, Point);
    type Callback = Box<dyn FnOnce() + Send>;
    static HOOKS: OnceLock<Mutex<BTreeMap<Key, Callback>>> = OnceLock::new();
    pub(crate) struct Hook {
        key: Key,
    }
    pub(crate) fn install(
        journal: &Journal,
        point: Point,
        action: impl FnOnce() + Send + 'static,
    ) -> Hook {
        let key = (journal.path.clone(), point);
        assert!(HOOKS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(key.clone(), Box::new(action))
            .is_none());
        Hook { key }
    }
    impl Drop for Hook {
        fn drop(&mut self) {
            HOOKS
                .get_or_init(Default::default)
                .lock()
                .unwrap()
                .remove(&self.key);
        }
    }
    pub(super) fn hit(journal: &Journal, point: Point) -> bool {
        let action = HOOKS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .remove(&(journal.path.clone(), point));
        if let Some(action) = action {
            action();
            true
        } else {
            false
        }
    }
    pub(super) struct BusyReset {
        previous: Option<BusyObservation>,
    }
    impl Drop for BusyReset {
        fn drop(&mut self) {
            BUSY_OBSERVATION.with(|slot| *slot.borrow_mut() = self.previous.take());
        }
    }
    pub(super) fn reservation(journal: &Journal) -> Option<BusyReset> {
        let previous = BUSY_OBSERVATION.with(|slot| slot.borrow_mut().take());
        if hit(journal, Point::BeforeReserve) {
            Some(BusyReset { previous })
        } else {
            BUSY_OBSERVATION.with(|slot| *slot.borrow_mut() = previous);
            None
        }
    }
}
#[cfg(test)]
impl Journal {
    pub(crate) fn selected_equipment_checkpoint(&self, point: testing::Point) {
        let _ = testing::hit(self, point);
    }
}

#[cfg(test)]
#[path = "economic_equipment_daily_selected_tests.rs"]
mod tests;

impl SelectedPermit{
    pub(crate) fn require_daily_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if self.local!=Local::Finished{return Err("Original DAILY equipment permit remains unresolved".into());}
        self.original.admission().require_daily_step(step)?;self.require_original_file("confirmed",Some(self.daily_terminal.as_deref().ok_or("Original DAILY equipment terminal custody missing")?)).map_err(|e|e.to_string())
    }
    pub(crate) fn confirmed_daily_evidence(&self,step:&crate::daily_complete::DailyStep)->Result<Value,String>{
        self.require_daily_step(step)?;let terminal:Terminal=serde_json::from_str(self.daily_terminal.as_deref().ok_or("Original DAILY equipment terminal missing")?).map_err(|_|"Original DAILY equipment terminal malformed")?;
        match terminal{Terminal::EquipmentDailyServerSelectedConfirmedV1{proof}=>proof.validate(self.original.stored()).map_err(|e|e.to_string()),_=>Err("缺少原始装备合成结算凭据".into())}
    }
}
