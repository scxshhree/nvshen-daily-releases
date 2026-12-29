//! One durable quick-battle action and its optional debit share one SQLite transaction.
use super::*;
use crate::{
    quickbattle::{fingerprint, scope_record, Mode, StoredSettlement, StoredTarget},
    spending::{quickbattle::QuickFinish, Gate},
    transport::quickbattle::{Settlement, Target},
};
use rusqlite::OptionalExtension;

const TABLE: &str = "quickbattle_actions";
const LIMIT: usize = 1024 * 1024;

pub(super) fn schema(db: &Connection) -> Result<(), Error> {
    let kind: Option<String> = db
        .query_row(
            "SELECT type FROM sqlite_master WHERE name='quickbattle_actions'",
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
        .prepare("PRAGMA table_info(quickbattle_actions)")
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
    let names = [
        "id",
        "identity",
        "day",
        "run_id",
        "step",
        "target_json",
        "state",
        "wire_json",
        "terminal_json",
        "created",
        "updated",
    ];
    if fields.len() != names.len()
        || fields.iter().enumerate().any(|(index, row)| {
            let integer = ["day", "step", "created", "updated"].contains(&row.0.as_str());
            let nullable = ["id", "wire_json", "terminal_json"].contains(&row.0.as_str());
            row.0 != names[index]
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
        "CREATE TABLE IF NOT EXISTS quickbattle_actions (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,
        run_id TEXT NOT NULL,step INTEGER NOT NULL,target_json TEXT NOT NULL,
        state TEXT NOT NULL,wire_json TEXT,terminal_json TEXT,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE UNIQUE INDEX IF NOT EXISTS quickbattle_run_step
        ON quickbattle_actions(identity,run_id,step);",
    )
    .map_err(|_| Error::Storage)?;
    schema(db)
}

fn encode<T: Serialize>(value: &T) -> Result<String, Error> {
    let raw = serde_json::to_string(value).map_err(|_| Error::Storage)?;
    if raw.len() > LIMIT {
        return Err(Error::Storage);
    }
    Ok(raw)
}
fn decode<T: serde::de::DeserializeOwned + Serialize>(raw: &str) -> Result<T, Error> {
    if raw.len() > LIMIT {
        return Err(Error::Storage);
    }
    let value = serde_json::from_str(raw).map_err(|_| Error::Storage)?;
    if encode(&value)? != raw {
        return Err(Error::Storage);
    }
    Ok(value)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    cursor: u64,
    now: i64,
    scope: Value,
}
impl Wire {
    fn validate(&self, target: &StoredTarget) -> Result<(), Error> {
        scope_record(&self.scope, target.rid, &target.server, target.day)
            .map_err(|_| Error::Proof)?;
        if self.cursor < target.before.cursor
            || self.now < target.before.now
            || self.scope["serverTime"].as_i64() != Some(self.now)
        {
            return Err(Error::Proof);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Terminal {
    Confirmed { proof: Box<StoredSettlement> },
    NotSent { original_sha256: String },
}
struct Row {
    id: String,
    target: StoredTarget,
    raw: String,
    state: String,
    wire: Option<Wire>,
    terminal: Option<Terminal>,
}
impl Row {
    fn pending(&self) -> bool {
        ["reserved", "attempted"].contains(&self.state.as_str())
    }
}

type BudgetLink = (String, i64, String, i64, Option<i64>, i64, String);

fn budget_link(db: &Connection, id: &str, target: &StoredTarget, state: &str) -> Result<(), Error> {
    if !Journal::exists(db, "entries")? {
        return if target.mode == Mode::Paid50 {
            Err(Error::Storage)
        } else {
            Ok(())
        };
    }
    let entry: Option<BudgetLink> = db
        .query_row(
            "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",
            [id],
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
        .optional()
        .map_err(|_| Error::Storage)?;
    if target.mode != Mode::Paid50 {
        return if entry.is_none() {
            Ok(())
        } else {
            Err(Error::Storage)
        };
    }
    let entry = entry.ok_or(Error::Storage)?;
    let expected = match (state, entry.6.as_str()) {
        ("reserved" | "attempted", "pending") => None,
        ("attempted", "accounted") => Some(50),
        ("confirmed", "confirmed") => Some(50),
        ("not_sent", "cancelled") => None,
        _ => return Err(Error::Storage),
    };
    if entry.0 != target.identity
        || entry.1 != target.day
        || entry.2 != "quickbattle"
        || entry.3 != 50
        || entry.4 != expected
        || entry.5 != 0
    {
        return Err(Error::Storage);
    }
    if entry.6 == "accounted" {
        if !Journal::exists(db, "resolution_audit")? {
            return Err(Error::Storage);
        }
        let audit: (String, String, String, i64, String, i64) = db
            .query_row(
                "SELECT identity,original_state,resolution,reserved,evidence,created
             FROM resolution_audit WHERE entry_id=?",
                [id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .map_err(|_| Error::Storage)?;
        if audit.0 != target.identity
            || audit.1 != "pending"
            || audit.2 != "accounted"
            || audit.3 != 50
            || audit.4.is_empty()
            || audit.5 <= 0
        {
            return Err(Error::Storage);
        }
    }
    Ok(())
}

fn rows(db: &Connection, identity: &str) -> Result<Vec<Row>, Error> {
    rows_for_owner295(db, identity, None)
}

fn rows_for_owner295(
    db: &Connection,
    identity: &str,
    owner: Option<&role_owner::RoleOwner>,
) -> Result<Vec<Row>, Error> {
    schema(db)?;
    if !Journal::exists(db, TABLE)? {
        return Ok(vec![]);
    }
    let mut statement = db
        .prepare(
            if owner.is_some() {
                "SELECT id,day,run_id,step,target_json,state,wire_json,terminal_json,created,updated,identity
                 FROM quickbattle_actions WHERE ? IS NOT NULL ORDER BY rowid"
            } else {
                "SELECT id,day,run_id,step,target_json,state,wire_json,terminal_json,created,updated,identity
                 FROM quickbattle_actions WHERE identity=? ORDER BY rowid"
            },
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut output = Vec::new();
    let mut scanned300 = 0usize;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        scanned300 += 1;
        if scanned300 > 100_000 {
            return Err(Error::Storage);
        }
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(1).map_err(|_| Error::Storage)?;
        let run_id: String = row.get(2).map_err(|_| Error::Storage)?;
        let step: u8 = row.get(3).map_err(|_| Error::Storage)?;
        let raw: String = row.get(4).map_err(|_| Error::Storage)?;
        let target: StoredTarget = decode(&raw)?;
        let stored_identity: String = row.get(10).map_err(|_| Error::Storage)?;
        target.validate().map_err(|_| Error::Storage)?;
        let state: String = row.get(5).map_err(|_| Error::Storage)?;
        let wire: Option<String> = row.get(6).map_err(|_| Error::Storage)?;
        let terminal: Option<String> = row.get(7).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(8).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(9).map_err(|_| Error::Storage)?;
        if id.len() != 32
            || !id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || target.identity != stored_identity
            || target.day != day
            || target.run_id != run_id
            || target.index != step
            || created <= 0
            || updated < created
            || !["reserved", "attempted", "confirmed", "not_sent"].contains(&state.as_str())
            || ["reserved", "attempted"].contains(&state.as_str()) == terminal.is_some()
            || ["attempted", "confirmed"].contains(&state.as_str()) != wire.is_some()
        {
            return Err(Error::Storage);
        }
        let wire: Option<Wire> = wire.as_deref().map(decode).transpose()?;
        if let Some(wire) = &wire {
            wire.validate(&target)?;
        }
        let terminal: Option<Terminal> = terminal.as_deref().map(decode).transpose()?;
        match (&terminal, state.as_str()) {
            (Some(Terminal::Confirmed { proof }), "confirmed") => {
                proof.validate(&target).map_err(|_| Error::Storage)?;
                if Some(proof.wire_sequence) != wire.as_ref().map(|wire| wire.cursor) {
                    return Err(Error::Storage);
                }
            }
            (Some(Terminal::NotSent { original_sha256 }), "not_sent")
                if *original_sha256 == fingerprint(&target).map_err(|_| Error::Storage)? => {}
            (None, "reserved" | "attempted") => {}
            _ => return Err(Error::Storage),
        }
        budget_link(db, &id, &target, &state)?;
        if owner.is_some_and(|owner| {
            stored_identity != identity && !owner.matches_role(target.rid, &target.server)
        }) {
            continue;
        }
        output.push(Row {
            id,
            target,
            raw,
            state,
            wire,
            terminal,
        });
    }
    Ok(output)
}

pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool, Error> {
    Ok(rows(db, identity)?.iter().any(Row::pending))
}

pub(super) fn pending_except_archived(db: &Connection, journal: &Journal, free_day: Option<i64>) -> Result<bool, Error> {
    let rows = rows_for_owner295(db, &journal.identity, journal.role_owner.as_ref())?;
    let Some(day) = free_day else { return Ok(rows.iter().any(Row::pending)); };
    let archived = super::labyrinth::archived_debits(db, &journal.identity, day)?;
    Ok(rows.iter().any(|row| row.pending() && !(row.state == "attempted"
        && row.target.mode == Mode::Paid50 && row.target.day < day
        && row.target.identity == journal.identity && archived.contains(&row.id))))
}

pub(super) fn check_for_labyrinth(db: &Connection, owner: &role_owner::RoleOwner,
    archived: &std::collections::BTreeSet<String>) -> Result<(), Error> {
    for row in rows_for_owner295(db, owner.identity(), Some(owner))? {
        if row.pending() && !(row.state == "attempted" && row.target.mode == Mode::Paid50
            && row.target.identity == owner.identity() && archived.contains(&row.id)) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}

pub(crate) fn check_native_role_reservation295(
    db: &Connection,
    owner: &role_owner::RoleOwner,
) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() && rows_for_owner295(db, owner.identity(), Some(owner))?
        .iter()
        .any(Row::pending)
    {
        return Err(Error::Pending);
    }
    Ok(())
}

fn diamond_fence(db: &Connection, identity: &str, allowed: Option<&str>) -> Result<(), Error> {
    if !Journal::exists(db, "entries")? {
        return if allowed.is_none() {
            Ok(())
        } else {
            Err(Error::Storage)
        };
    }
    let mut statement = db
        .prepare(
            "SELECT id,day,category,reserved,spent,income,state,created,updated
         FROM entries WHERE identity=? ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut found = allowed.is_none();
    let mut count = 0usize;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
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
            || created <= 0
            || updated < created
            || spent.is_some_and(|n| n < 0)
            || !crate::spending::CATEGORIES.contains(&category.as_str())
            || !["pending", "confirmed", "accounted", "cancelled"].contains(&state.as_str())
            || ["confirmed", "accounted"].contains(&state.as_str()) && spent.is_none()
            || state == "pending" && spent.is_some()
        {
            return Err(Error::Storage);
        }
        if allowed == Some(id.as_str()) {
            if found || state != "pending" || category != "quickbattle" || reserved != 50 {
                return Err(Error::Changed);
            }
            found = true;
        } else if !crate::spending::is_full_approval_active() && (state == "pending"
            || state == "accounted" && (reserved > 50 || category == "quickbattle"))
        {
            return Err(Error::Pending);
        }
    }
    if !found {
        return Err(Error::Changed);
    }
    Ok(())
}

fn clear(journal: &Journal, db: &Connection, owner: Option<(&str, &str)>) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() {
    crate::economic::stonedun::check_journal_reservation(db, journal)?;
    crate::economic::battlepass::check_foreign_reservation(db, &journal.identity)?;
    if Journal::records_in(db, &journal.identity)?
        .iter()
        .any(|row| row.state.pending())
        || tower::validate_storage(db, &journal.identity)?
        || equipment_daily_selected::validate_storage(db, &journal.identity)?
    {
        return Err(Error::Pending);
    }
    }
    let mut found = owner.is_none();
    let mut debit = None;
    // Keep the original attempt blocking a new run after a saved-account rebind.
    for row in rows_for_owner295(db, &journal.identity, journal.role_owner.as_ref())? {
        if !row.pending() {
            continue;
        }
        if found || !owner.is_some_and(|(id, raw)| id == row.id && raw == row.raw) { if crate::spending::is_full_approval_active() { continue; }
            return Err(Error::Pending);
        }
        found = true;
        if row.target.mode == Mode::Paid50 {
            debit = owner.map(|(id, _)| id);
        }
    }
    if !found {
        return Err(Error::Changed);
    }
    diamond_fence(db, &journal.identity, debit)
}

impl Journal {
    pub(crate) fn quickbattle_path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn quickbattle_preflight(&self) -> Result<(), Error> {
        self.check_selected_equipment_legacy_admission()?;
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(());
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        Self::schema(&db)?;
        clear(self, &db, None)
    }

    pub(crate) fn quickbattle_pending(&self) -> Result<bool, Error> {
        self.quickbattle_pending_for_daily(None)
    }

    pub(crate) fn quickbattle_pending_for_daily(&self, free_day: Option<i64>) -> Result<bool, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(false);
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        Self::schema(&db)?;
        pending_except_archived(&db,self,free_day)
    }

    pub(crate) fn reserve_quickbattle(&self, target: Target) -> Result<QuickPermit, Error> {
        #[cfg(all(test,windows))]
        crate::transport::recruit_native_read::action::reverse127_writer(
            if target.stored().mode==Mode::Paid50 {"quick-paid"}else{"quick-free"},&self.path,&self.identity);
        target.recheck().map_err(|_| Error::Changed)?;
        let stored = target.stored();
        stored.validate().map_err(|_| Error::Invalid)?;
        self.check_bound_role(stored.rid, &stored.server)?;
        if stored.identity != self.identity
            || target.journal_path().map_err(|_| Error::Changed)? != self.path.as_path()
        {
            return Err(Error::Changed);
        }
        let raw = encode(stored)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let budget = target.budget().cloned();
        self.database(|db| {
            clear(self, db, None)?;
            if stored.mode == Mode::Paid50 {
                budget
                    .as_ref()
                    .ok_or(Error::Changed)?
                    .reserve_quickbattle_in(
                        db,
                        &self.path,
                        &self.identity,
                        &id,
                        stored.before.wallet.as_ref().ok_or(Error::Proof)?.gold,
                        stored.before.now,
                    )
                    .map_err(|_| Error::Pending)?;
            }
            create(db)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO quickbattle_actions VALUES (?,?,?,?,?,?,'reserved',NULL,NULL,?,?)",
                params![
                    id,
                    self.identity,
                    stored.day,
                    stored.run_id,
                    stored.index,
                    raw,
                    now,
                    now
                ],
            )
            .map_err(|_| Error::Storage)?;
            rows(db, &self.identity)?;
            Ok(())
        })?;
        Ok(QuickPermit {
            journal: self.clone(),
            id,
            target,
            raw,
            budget,
            state: "reserved",
            wire: None,
            ended: false,
        })
    }
}

pub(crate) struct QuickPermit {
    journal: Journal,
    id: String,
    target: Target,
    raw: String,
    budget: Option<Gate>,
    state: &'static str,
    wire: Option<Wire>,
    ended: bool,
}
impl QuickPermit {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn attempted(&self) -> bool {
        self.state == "attempted"
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"quickbattleReceipt":self.id,"state":self.state,
            "mode":self.target.stored().mode,"day":self.target.stored().day,
            "runId":self.target.stored().run_id,"step":self.target.stored().index})
    }
    fn original(&self, db: &Connection) -> Result<(), Error> {
        clear(&self.journal, db, Some((&self.id, &self.raw)))?;
        let row = rows(db, &self.journal.identity)?
            .into_iter()
            .find(|row| row.id == self.id)
            .ok_or(Error::Changed)?;
        if row.raw != self.raw
            || row.state != self.state
            || self.ended
            || encode(&row.wire)? != encode(&self.wire)?
            || row.terminal.is_some()
        {
            return Err(Error::Changed);
        }
        if self.target.stored().mode == Mode::Paid50 {
            self.budget
                .as_ref()
                .ok_or(Error::Changed)?
                .check_quickbattle_in(
                    db,
                    &self.journal.path,
                    &self.journal.identity,
                    &self.id,
                    self.target.stored().day,
                    "pending",
                )
                .map_err(|_| Error::Changed)?;
        }
        Ok(())
    }

    pub(crate) fn handoff(
        &mut self,
        mut final_check: impl FnMut() -> Result<(u64, i64, Value), String>,
    ) -> Result<u64, String> {
        if self.state != "reserved" || self.ended {
            return Err("Quick-battle permit was already handed off".into());
        }
        self.target.recheck()?;
        let wire = self
            .journal
            .database(|db| {
                self.original(db)?;
                let (cursor, now, scope) = final_check().map_err(|_| Error::Changed)?;
                let initial = Wire { cursor, now, scope };
                initial.validate(self.target.stored())?;
                if db
                    .execute(
                        "UPDATE quickbattle_actions SET state='attempted',wire_json=?,updated=?
                 WHERE id=? AND identity=? AND state='reserved' AND target_json=?",
                        params![
                            encode(&initial)?,
                            chrono::Utc::now().timestamp(),
                            self.id,
                            self.journal.identity,
                            self.raw
                        ],
                    )
                    .map_err(|_| Error::Storage)?
                    != 1
                {
                    return Err(Error::Changed);
                }
                let (cursor, now, scope) = final_check().map_err(|_| Error::Changed)?;
                let final_wire = Wire { cursor, now, scope };
                final_wire.validate(self.target.stored())?;
                if final_wire.cursor != initial.cursor {
                    return Err(Error::Changed);
                }
                db.execute(
                    "UPDATE quickbattle_actions SET wire_json=? WHERE id=?",
                    params![encode(&final_wire)?, self.id],
                )
                .map_err(|_| Error::Storage)?;
                Ok(final_wire)
            })
            .map_err(|error| error.to_string())?;
        self.state = "attempted";
        let cursor = wire.cursor;
        self.wire = Some(wire);
        Ok(cursor)
    }

    pub(crate) fn unsent(&mut self) -> Result<(), String> {
        if self.state != "reserved" || self.ended {
            return Err("Attempted quick battle cannot become not-sent".into());
        }
        let terminal = Terminal::NotSent {
            original_sha256: fingerprint(self.target.stored())?,
        };
        self.journal
            .database(|db| {
                self.original(db)?;
                if let Some(budget) = self
                    .budget
                    .as_ref()
                    .filter(|_| self.target.stored().mode == Mode::Paid50)
                {
                    budget
                        .finish_quickbattle_in(
                            db,
                            &self.journal.path,
                            &self.journal.identity,
                            &self.id,
                            self.target.stored().day,
                            QuickFinish::NotSent,
                        )
                        .map_err(|_| Error::Changed)?;
                }
                if db
                    .execute(
                        "UPDATE quickbattle_actions SET state='not_sent',terminal_json=?,updated=?
                WHERE id=? AND identity=? AND state='reserved' AND target_json=?",
                        params![
                            encode(&terminal)?,
                            chrono::Utc::now().timestamp(),
                            self.id,
                            self.journal.identity,
                            self.raw
                        ],
                    )
                    .map_err(|_| Error::Storage)?
                    != 1
                {
                    return Err(Error::Changed);
                }
                Ok(())
            })
            .map_err(|error| error.to_string())?;
        self.state = "not_sent";
        self.ended = true;
        self.reopen("not_sent")
    }

    pub(crate) fn settle(&mut self, proof: &Settlement) -> Result<(), String> {
        if self.state != "attempted" || self.ended || !proof.matches(&self.target) {
            return Err("Quick-battle settlement belongs to another live permit".into());
        }
        proof.stored().validate(self.target.stored())?;
        if self.wire.as_ref().map(|wire| wire.cursor) != Some(proof.stored().wire_sequence) {
            return Err("Quick-battle settlement wire boundary changed".into());
        }
        let terminal = Terminal::Confirmed {
            proof: Box::new(proof.stored().clone()),
        };
        self.journal
            .database(|db| {
                self.original(db)?;
                if self.target.stored().mode == Mode::Paid50 {
                    self.budget
                        .as_ref()
                        .ok_or(Error::Changed)?
                        .finish_quickbattle_in(
                            db,
                            &self.journal.path,
                            &self.journal.identity,
                            &self.id,
                            self.target.stored().day,
                            QuickFinish::Confirmed,
                        )
                        .map_err(|_| Error::Changed)?;
                }
                if db
                    .execute(
                        "UPDATE quickbattle_actions SET state='confirmed',terminal_json=?,updated=?
                WHERE id=? AND identity=? AND state='attempted' AND target_json=? AND wire_json=?",
                        params![
                            encode(&terminal)?,
                            chrono::Utc::now().timestamp(),
                            self.id,
                            self.journal.identity,
                            self.raw,
                            encode(&self.wire.as_ref().ok_or(Error::Changed)?)?
                        ],
                    )
                    .map_err(|_| Error::Storage)?
                    != 1
                {
                    return Err(Error::Changed);
                }
                Ok(())
            })
            .map_err(|error| error.to_string())?;
        self.state = "confirmed";
        self.ended = true;
        self.reopen("confirmed")
    }

    fn reopen(&self, expected: &str) -> Result<(), String> {
        self.journal
            .checked_paths()
            .map_err(|error| error.to_string())?;
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "Quick-battle receipt reopen failed")?;
        let row = rows(&db, &self.journal.identity)
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|row| row.id == self.id)
            .ok_or("Quick-battle receipt disappeared")?;
        if row.raw != self.raw || row.state != expected {
            return Err("Quick-battle receipt did not reopen as committed".into());
        }
        if self.target.stored().mode == Mode::Paid50 {
            let budget_state = if expected == "confirmed" {
                "confirmed"
            } else {
                "cancelled"
            };
            self.budget
                .as_ref()
                .ok_or("Original quick-battle budget missing")?
                .check_quickbattle_in(
                    &db,
                    &self.journal.path,
                    &self.journal.identity,
                    &self.id,
                    self.target.stored().day,
                    budget_state,
                )
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn account_unknown(&mut self) -> Result<u64, String> {
        if !self.attempted() || self.ended || self.target.stored().mode != Mode::Paid50 {
            return Ok(0);
        }
        self.journal
            .database(|db| {
                self.original(db)?;
                self.budget
                    .as_ref()
                    .ok_or(Error::Changed)?
                    .finish_quickbattle_in(
                        db,
                        &self.journal.path,
                        &self.journal.identity,
                        &self.id,
                        self.target.stored().day,
                        QuickFinish::AccountedUnknown,
                    )
                    .map_err(|_| Error::Changed)?;
                // The attempted task row and wire evidence intentionally remain unresolved.
                Ok(())
            })
            .map_err(|error| error.to_string())?;
        Ok(50)
    }
}

#[cfg(test)]
#[path = "economic_quickbattle_tests.rs"]
mod tests;
pub(crate) struct DailyQuickTerminal{journal:Journal,id:String,raw:String,target:Target}
impl QuickPermit{pub(crate) fn daily_terminal(&self)->Result<DailyQuickTerminal,String>{if !self.ended||self.state!="confirmed"{return Err("Original quick-battle terminal was not committed".into());}self.reopen("confirmed")?;Ok(DailyQuickTerminal{journal:self.journal.clone(),id:self.id.clone(),raw:self.raw.clone(),target:self.target.clone()})}}
impl DailyQuickTerminal{pub(crate) fn require(&self,admission:&crate::economic_callers::quickbattle::QuickAdmission,index:usize)->Result<(),String>{if self.target.stored().run_id!=admission.run_id()||self.target.stored().identity!=admission.identity()||usize::from(self.target.stored().index)!=index||self.target.stored().options!=*admission.options(){return Err("Foreign DAILY quick-battle confirmed prefix".into());}self.journal.checked_paths().map_err(|e|e.to_string())?;let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e|e.to_string())?;let row=rows(&db,&self.journal.identity).map_err(|e|e.to_string())?.into_iter().find(|row|row.id==self.id).ok_or("Original quick-battle confirmed row missing")?;if row.raw!=self.raw||row.state!="confirmed"{return Err("Original quick-battle confirmed row changed".into());}Ok(())}}

