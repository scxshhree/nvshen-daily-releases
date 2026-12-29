//! One fixed first20 reservation in the original Python-compatible database.
use super::*;
use crate::{
    tower::native::first_buy::{FirstBuyGuard, StoredBuy, StoredTerminal, TowerFirstBuy},
    transport::{TowerBuyReceipt, TowerObservation},
};

const ACTIONS: &str = "tower_first_buys";
const LINKS: &str = "tower_funding_links";
const LIMIT: usize = 4 * 1024 * 1024;

pub(super) fn schema(db: &Connection) -> Result<(), Error> {
    sweep::schema(db)?;
    for (table, expected) in [
        (
            ACTIONS,
            &[
                "id",
                "identity",
                "day",
                "quote_json",
                "state",
                "terminal_json",
                "created",
                "updated",
            ][..],
        ),
        (
            LINKS,
            &[
                "action_id",
                "debit_id",
                "identity",
                "day",
                "quote_sha256",
                "policy_sha256",
                "amount",
            ][..],
        ),
    ] {
        let kind: Option<String> = db
            .query_row(
                "SELECT type FROM sqlite_master WHERE name=?",
                [table],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| Error::Storage)?;
        if kind.as_deref().is_some_and(|kind| kind != "table") {
            return Err(Error::Storage);
        }
        if kind.is_none() {
            continue;
        }
        let sql = if table == ACTIONS {
            "PRAGMA table_info(tower_first_buys)"
        } else {
            "PRAGMA table_info(tower_funding_links)"
        };
        let mut statement = db.prepare(sql).map_err(|_| Error::Storage)?;
        let actual = statement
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
        if actual.len() != expected.len()
            || actual.iter().enumerate().any(|(index, row)| {
                let integer = ["day", "amount", "created", "updated"].contains(&row.0.as_str());
                let nullable = index == 0 || row.0 == "terminal_json";
                row.0 != expected[index]
                    || row.1 != if integer { "INTEGER" } else { "TEXT" }
                    || row.2 == nullable
                    || row.3 != u32::from(index == 0)
            })
        {
            return Err(Error::Storage);
        }
    }
    let a = Journal::exists(db, ACTIONS)?;
    let b = Journal::exists(db, LINKS)?;
    if a != b {
        return Err(Error::Storage);
    }
    if b {
        let mut statement = db
            .prepare("PRAGMA index_list(tower_funding_links)")
            .map_err(|_| Error::Storage)?;
        let indices = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(4)?,
                ))
            })
            .map_err(|_| Error::Storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Error::Storage)?;
        let mut unique = Vec::new();
        for (name, enabled, partial) in indices {
            if !enabled || partial {
                continue;
            }
            let mut statement = db
                .prepare("SELECT name FROM pragma_index_info(?) ORDER BY seqno")
                .map_err(|_| Error::Storage)?;
            unique.push(
                statement
                    .query_map([name], |row| row.get::<_, String>(0))
                    .map_err(|_| Error::Storage)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| Error::Storage)?,
            );
        }
        if !unique.contains(&vec!["action_id".into()]) || !unique.contains(&vec!["debit_id".into()])
        {
            return Err(Error::Storage);
        }
    }
    Ok(())
}

use rusqlite::OptionalExtension;

fn create(db: &Connection) -> Result<(), Error> {
    schema(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS entries (
        id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
        category TEXT NOT NULL, reserved INTEGER NOT NULL, spent INTEGER,
        income INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL,
        created INTEGER NOT NULL, updated INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS tower_first_buys (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,
        quote_json TEXT NOT NULL,state TEXT NOT NULL,terminal_json TEXT,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS tower_funding_links (
        action_id TEXT PRIMARY KEY,debit_id TEXT NOT NULL UNIQUE,
        identity TEXT NOT NULL,day INTEGER NOT NULL,quote_sha256 TEXT NOT NULL,
        policy_sha256 TEXT NOT NULL,amount INTEGER NOT NULL CHECK(amount=20));",
    )
    .map_err(|_| Error::Storage)?;
    Journal::schema(db)
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Terminal {
    Observed { proof: StoredTerminal },
    Rechecked { proof: crate::tower::native::first_buy::ObservedFirstBuy },
    NotSent { reason: Unsent },
}
#[derive(Serialize, Deserialize)]
enum Unsent {
    Unhanded,
    ActorBeforeWire,
}

struct BuyRow {
    id: String,
    debit: String,
    quote: StoredBuy,
    quote_json: String,
    state: String,
}

fn rows(db: &Connection, identity: &str) -> Result<Vec<BuyRow>, Error> {
    rows_for_owner295(db, identity, None)
}

pub(super) fn purchase_baseline(db:&Connection,identity:&str,day:i64,after:i64)->Result<Vec<crate::transport::Packet>,Error>{
    let candidates=rows(db,identity)?.into_iter().filter(|row|row.quote.day()==day && row.quote.time()>after
        && matches!(row.state.as_str(),"attempted"|"confirmed")).collect::<Vec<_>>();
    let [row]=candidates.as_slice() else{return Err(Error::Proof)};
    row.quote.pre_purchase_packets()
}

fn rows_for_owner295(
    db: &Connection,
    identity: &str,
    owner: Option<&role_owner::RoleOwner>,
) -> Result<Vec<BuyRow>, Error> {
    schema(db)?;
    if !Journal::exists(db, ACTIONS)? {
        return Ok(vec![]);
    }
    if !Journal::exists(db, "entries")? {
        return Err(Error::Storage);
    }
    let orphans: u64 = db
        .query_row(
            "SELECT COUNT(*) FROM tower_funding_links l
         LEFT JOIN tower_first_buys a ON a.id=l.action_id
         LEFT JOIN entries e ON e.id=l.debit_id
         WHERE a.id IS NULL OR e.id IS NULL OR a.identity<>l.identity
         OR e.identity<>l.identity",
            [],
            |row| row.get(0),
        )
        .map_err(|_| Error::Storage)?;
    if orphans != 0 {
        return Err(Error::Storage);
    }
    let mut statement = db
        .prepare(
            if owner.is_some() {
                "SELECT a.id,a.day,a.quote_json,a.state,a.terminal_json,a.created,a.updated,
        l.debit_id,l.identity,l.day,l.quote_sha256,l.policy_sha256,l.amount,
        e.identity,e.day,e.category,e.reserved,e.spent,e.income,e.state,e.created,e.updated,a.identity
        FROM tower_first_buys a LEFT JOIN tower_funding_links l ON l.action_id=a.id
        LEFT JOIN entries e ON e.id=l.debit_id WHERE ? IS NOT NULL ORDER BY a.rowid"
            } else {
                "SELECT a.id,a.day,a.quote_json,a.state,a.terminal_json,a.created,a.updated,
        l.debit_id,l.identity,l.day,l.quote_sha256,l.policy_sha256,l.amount,
        e.identity,e.day,e.category,e.reserved,e.spent,e.income,e.state,e.created,e.updated,a.identity
        FROM tower_first_buys a LEFT JOIN tower_funding_links l ON l.action_id=a.id
        LEFT JOIN entries e ON e.id=l.debit_id WHERE a.identity=? ORDER BY a.rowid"
            },
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut output = Vec::new();
    let mut identifiers = std::collections::BTreeSet::new();
    let mut scanned300 = 0usize;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        scanned300 += 1;
        if scanned300 > 100_000 {
            return Err(Error::Storage);
        }
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(1).map_err(|_| Error::Storage)?;
        let raw: String = row.get(2).map_err(|_| Error::Storage)?;
        if raw.len() > LIMIT {
            return Err(Error::Storage);
        }
        let quote: StoredBuy = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
        let stored_identity: String = row.get(22).map_err(|_| Error::Storage)?;
        if owner.is_some() && !digest_valid(&stored_identity) {
            return Err(Error::Storage);
        }
        quote.validate().map_err(|_| Error::Storage)?;
        let state: String = row.get(3).map_err(|_| Error::Storage)?;
        let terminal: Option<String> = row.get(4).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(5).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(6).map_err(|_| Error::Storage)?;
        let debit: String = row.get(7).map_err(|_| Error::Storage)?;
        let linked_identity: String = row.get(8).map_err(|_| Error::Storage)?;
        let linked_day: i64 = row.get(9).map_err(|_| Error::Storage)?;
        let quote_hash: String = row.get(10).map_err(|_| Error::Storage)?;
        let policy: String = row.get(11).map_err(|_| Error::Storage)?;
        let amount: i64 = row.get(12).map_err(|_| Error::Storage)?;
        let entry_identity: String = row.get(13).map_err(|_| Error::Storage)?;
        let entry_day: i64 = row.get(14).map_err(|_| Error::Storage)?;
        let category: String = row.get(15).map_err(|_| Error::Storage)?;
        let reserved: i64 = row.get(16).map_err(|_| Error::Storage)?;
        let spent: Option<i64> = row.get(17).map_err(|_| Error::Storage)?;
        let income: i64 = row.get(18).map_err(|_| Error::Storage)?;
        let entry_state: String = row.get(19).map_err(|_| Error::Storage)?;
        let entry_created: i64 = row.get(20).map_err(|_| Error::Storage)?;
        let entry_updated: i64 = row.get(21).map_err(|_| Error::Storage)?;
        if id.len() != 32
            || debit.len() != 32
            || !id
                .bytes()
                .chain(debit.bytes())
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || !identifiers.insert(id.clone())
            || day != quote.day()
            || linked_day != day
            || entry_day != day
            || linked_identity != stored_identity
            || entry_identity != stored_identity
            || quote_hash != quote.digest()?
            || policy != quote.policy()
            || amount != 20
            || reserved != 20
            || category != "tower"
            || income != 0
            || created <= 0
            || updated < created
            || entry_created <= 0
            || entry_updated < entry_created
            || !["reserved", "attempted", "confirmed", "rejected", "not_sent"]
                .contains(&state.as_str())
        {
            return Err(Error::Storage);
        }
        if ["reserved", "attempted"].contains(&state.as_str()) {
            if terminal.is_some() || entry_state != "pending" || spent.is_some() {
                return Err(Error::Storage);
            }
        } else {
            let raw = terminal.ok_or(Error::Storage)?;
            if raw.len() > LIMIT {
                return Err(Error::Storage);
            }
            let terminal: Terminal = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
            match terminal {
                Terminal::Rechecked {proof} => {
                    proof.validate(&quote).map_err(|_|Error::Storage)?;
                    if state!="confirmed" || entry_state!="confirmed" || spent!=Some(20) {return Err(Error::Storage);}
                }
                Terminal::Observed { proof } => {
                    let positive = proof.validate(&quote).map_err(|_| Error::Storage)?;
                    if positive {
                        if state != "confirmed" || entry_state != "confirmed" || spent != Some(20) {
                            return Err(Error::Storage);
                        }
                    } else if state != "rejected" || entry_state != "cancelled" || spent.is_some() {
                        return Err(Error::Storage);
                    }
                }
                Terminal::NotSent { .. } => {
                    if state != "not_sent" || entry_state != "cancelled" || spent.is_some() {
                        return Err(Error::Storage);
                    }
                }
            }
        }
        let role = quote.role();
        if owner.is_some_and(|owner| {
            stored_identity != identity && !owner.matches_role(role.rid, &role.server_id)
        }) {
            continue;
        }
        output.push(BuyRow {
            id,
            debit,
            quote,
            quote_json: raw,
            state,
        });
    }
    Ok(output)
}

pub(super) fn blocks_recruit(db:&Connection,identity:&str,free_day:Option<i64>)->Result<bool,Error>{
    let paid=rows(db,identity)?.iter().any(|r| matches!(r.state.as_str(),"reserved"|"attempted"));
    let free=sweep::blocks_recruit(db,identity,free_day)?;
    Ok(paid || free)
}

pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool, Error> {
    let paid = rows(db, identity)?
        .iter()
        .any(|row| ["reserved", "attempted"].contains(&row.state.as_str()));
    let free = sweep::validate_storage(db, identity)?;
    Ok(paid || free)
}

pub(crate) fn check_native_role_reservation295(
    db: &Connection,
    owner: &role_owner::RoleOwner,
) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() && rows_for_owner295(db, owner.identity(), Some(owner))?
        .iter()
        .any(|row| ["reserved", "attempted"].contains(&row.state.as_str()))
    {
        return Err(Error::Pending);
    }
    sweep::check_native_role_reservation295(db, owner)
}

pub(super) fn pending(journal: &Journal) -> Result<bool, Error> { if crate::spending::is_full_approval_active() { return Ok(false); }
    journal.checked_paths()?;
    if !journal.path.try_exists().map_err(|_| Error::Storage)? {
        return Ok(false);
    }
    let db = Connection::open_with_flags(&journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| Error::Storage)?;
    db.busy_timeout(Duration::from_secs(5))
        .map_err(|_| Error::Storage)?;
    validate_storage(&db, &journal.identity)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TowerBuyOutcome {
    Bought,
    Rejected,
    NotSent,
}

pub(crate) struct TowerBuyPermit {
    journal: Journal,
    id: String,
    debit: String,
    original: TowerFirstBuy,
    quote_json: String,
    local: Local,
    owner: sweep::PendingTowerOwner,
}

pub(crate) struct TowerHandoff {
    guard: FirstBuyGuard,
}
impl TowerHandoff {
    pub(crate) fn guard(&self) -> &FirstBuyGuard {
        &self.guard
    }
}

impl Journal {
    pub(crate) fn recheck_tower_first_buy(&self,day:i64,observation:&TowerObservation,
        check:impl Fn()->Result<(),String>)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let candidates=rows(&db,&self.identity)?.into_iter().filter(|row|row.quote.day()==day &&
            matches!(row.state.as_str(),"attempted"|"reserved")).collect::<Vec<_>>();
        drop(db);
        if candidates.is_empty(){return Ok(false);}
        let [row]=candidates.as_slice() else {return Err(Error::Pending)};
        if row.state!="attempted" {return Err(Error::Pending);}
        let role=row.quote.role();
        self.check_bound_role(role.rid,&role.server_id)?;
        check().map_err(|_|Error::Changed)?;
        let proof=crate::tower::native::first_buy::ObservedFirstBuy::capture(&row.quote,observation)?;
        let raw=serde_json::to_string(&Terminal::Rechecked{proof}).map_err(|_|Error::Proof)?;
        if raw.len()>LIMIT {return Err(Error::Proof);}
        self.database(|db|{
            let other:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE identity=? AND day=? AND id<>? AND state IN ('pending','accounted'))",
                params![self.identity,day,row.debit],|r|r.get(0)).map_err(|_|Error::Storage)?;
            if other || rows(db,&self.identity)?.iter().any(|v|v.quote.day()==day && v.id!=row.id && v.state!="not_sent" && v.state!="rejected") {return Err(Error::Pending);}
            let now=chrono::Utc::now().timestamp();
            if db.execute("UPDATE tower_first_buys SET state='confirmed', terminal_json=?, updated=MAX(updated,?)
                WHERE id=? AND identity=? AND day=? AND state='attempted' AND terminal_json IS NULL AND quote_json=?",
                params![raw,now,row.id,self.identity,day,row.quote_json]).map_err(|_|Error::Storage)?!=1
              || db.execute("UPDATE entries SET state='confirmed',spent=20,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND day=? AND category='tower' AND state='pending' AND reserved=20 AND spent IS NULL AND income=0",
                params![now,row.debit,self.identity,day]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            rows(db,&self.identity)?;
            check().map_err(|_|Error::Changed)?;
            Ok(true)
        })
    }
    pub(crate) fn reserve_first_tower_buy(
        &self,
        original: TowerFirstBuy,
    ) -> Result<TowerBuyPermit, Error> {
        #[cfg(all(test, windows))]
        crate::transport::recruit_native_read::action::reverse127_writer(
            "tower-buy", &self.path, &self.identity,
        );
        original.recheck()?;
        let admitted = original.admission()?;
        if self.path != admitted.journal().path || self.identity != admitted.identity() {
            return Err(Error::Changed);
        }
        self.check_bound_role(admitted.role().rid, &admitted.role().server_id)?;
        let quote = original.stored();
        let balance = quote.validate()?;
        let quote_json = serde_json::to_string(quote).map_err(|_| Error::Invalid)?;
        if quote_json.len() > LIMIT {
            return Err(Error::Invalid);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let debit = uuid::Uuid::new_v4().simple().to_string();
        let owner = sweep::PendingTowerOwner::buy(&id, &debit, &quote_json);
        self.database(|db| {
            sweep::check_owner_in(self, db, None)?;
            if !crate::spending::is_full_approval_active() && self.records(db)?.iter().any(|row| row.state.pending()) {
                return Err(Error::Pending);
            }
            create(db)?;
            let existing = rows(db, &self.identity)?;
            if existing
                .iter()
                .any(|row| ["reserved", "attempted"].contains(&row.state.as_str())
                    && (row.quote.day()==quote.day() || !crate::spending::is_full_approval_active()))
            {
                return Err(Error::Pending);
            }
            if existing
                .iter()
                .any(|row| row.quote.day() == quote.day() && row.state == "confirmed")
            {
                return Err(Error::Confirmed);
            }
            admitted
                .budget()
                .reserve_first_tower_in(
                    db,
                    &self.path,
                    &self.identity,
                    &debit,
                    balance,
                    quote.time(),
                )
                .map_err(|_| Error::Pending)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO tower_first_buys VALUES (?,?,?,?,'reserved',NULL,?,?)",
                params![id, self.identity, quote.day(), quote_json, now, now],
            )
            .map_err(|_| Error::Storage)?;
            db.execute(
                "INSERT INTO tower_funding_links VALUES (?,?,?,?,?,?,20)",
                params![
                    id,
                    debit,
                    self.identity,
                    quote.day(),
                    quote.digest()?,
                    quote.policy()
                ],
            )
            .map_err(|_| Error::Storage)?;
            rows(db, &self.identity)?;
            Ok(())
        })?;
        admitted.run().claim(owner.clone())?;
        drop(admitted);
        Ok(TowerBuyPermit {
            journal: self.clone(),
            id,
            debit,
            original,
            quote_json,
            local: Local::Reserved,
            owner,
        })
    }
}

impl TowerBuyPermit {
    fn original_row(&self, db: &Connection, expected: &str) -> Result<BuyRow, Error> {
        sweep::check_owner_in(&self.journal, db, Some(&self.owner))?;
        let row = rows(db, &self.journal.identity)?
            .into_iter()
            .find(|row| row.id == self.id)
            .ok_or(Error::Changed)?;
        if row.debit != self.debit || row.quote_json != self.quote_json || row.state != expected {
            return Err(Error::Changed);
        }
        Ok(row)
    }
    fn prepare_durable(&mut self) -> Result<(), Error> {
        if self.local != Local::Reserved {
            return Err(Error::Changed);
        }
        self.original.recheck()?;
        self.journal.database(|db| {
            self.original_row(db, "reserved")?; if !crate::spending::is_full_approval_active() {
            if self
                .journal
                .records(db)?
                .iter()
                .any(|row| row.state.pending())
            {
                return Err(Error::Pending);
            } }
            let changed = db
                .execute(
                    "UPDATE tower_first_buys SET state='attempted',updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state='reserved' AND quote_json=?",
                    params![
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            rows(db, &self.journal.identity)?;
            Ok(())
        })?;
        self.local = Local::Prepared;
        Ok(())
    }
    fn settle(&mut self, terminal: Terminal) -> Result<TowerBuyOutcome, Error> {
        self.settle_checked(terminal, None)
    }
    fn settle_checked(
        &mut self,
        terminal: Terminal,
        publication: Option<&crate::tower::native::sweep::TowerPublication<'_>>,
    ) -> Result<TowerBuyOutcome, Error> {
        let (state, entry, spent, outcome) = match &terminal {
            Terminal::Rechecked { .. } => return Err(Error::Proof),
            Terminal::Observed { proof } => {
                if proof.validate(self.original.stored())? {
                    ("confirmed", "confirmed", Some(20), TowerBuyOutcome::Bought)
                } else {
                    ("rejected", "cancelled", None, TowerBuyOutcome::Rejected)
                }
            }
            Terminal::NotSent { .. } => ("not_sent", "cancelled", None, TowerBuyOutcome::NotSent),
        };
        let from = match self.local {
            Local::Reserved => "reserved",
            Local::Prepared | Local::Handed => "attempted",
            _ => return Err(Error::Changed),
        };
        let raw = serde_json::to_string(&terminal).map_err(|_| Error::Proof)?;
        if raw.len() > LIMIT {
            return Err(Error::Proof);
        }
        let result = self.journal.database(|db| {
            self.original_row(db, from)?;
            if let Some(publication) = publication {
                self.original.recheck()?;
                publication.check(
                    self.original.admission()?.run().stamp(),
                    &self.original.stored().digest()?,
                )?;
            }
            let changed = db
                .execute(
                    "UPDATE entries SET state=?,spent=?,income=0,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state='pending'",
                    params![
                        entry,
                        spent,
                        chrono::Utc::now().timestamp(),
                        self.debit,
                        self.journal.identity
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            let changed = db
                .execute(
                    "UPDATE tower_first_buys SET state=?,terminal_json=?,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state=? AND quote_json=?",
                    params![
                        state,
                        raw,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        from,
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            rows(db, &self.journal.identity)?;
            if let Some(publication) = publication {
                #[cfg(test)]
                sweep::terminal_testing::checkpoint();
                self.original.recheck()?;
                publication.check(
                    self.original.admission()?.run().stamp(),
                    &self.original.stored().digest()?,
                )?;
            }
            Ok(outcome)
        });
        if result.is_ok() {
            if let Err(error) = self.original.admission()?.run().release_step(&self.owner) {
                self.local = Local::Failed;
                return Err(error);
            }
        }
        self.local = if result.is_ok() {
            Local::Finished
        } else {
            Local::Failed
        };
        result
    }
    pub(crate) fn cancel_unhanded(&mut self) -> Result<(), Error> {
        if !matches!(self.local, Local::Reserved | Local::Prepared) {
            return Err(Error::Changed);
        }
        self.settle(Terminal::NotSent {
            reason: Unsent::Unhanded,
        })?;
        Ok(())
    }
    pub(crate) async fn send_once(
        &mut self,
        session: &Session,
        cancel: &CancellationToken,
    ) -> Result<TowerBuyReceipt, Error> {
        if self.local != Local::Reserved {
            return Err(Error::Changed);
        }
        let guard = match self.original.prepare(session, cancel).await {
            Ok(guard) => guard,
            Err(reason) => {
                eprintln!("通天塔首次购买准备失败：{reason}");
                self.cancel_unhanded()?;
                return Err(Error::Changed);
            }
        };
        if let Err(error) = self.prepare_durable() {
            self.cancel_unhanded()?;
            return Err(error);
        }
        if guard.quote_hash()? != self.original.stored().digest()? {
            self.cancel_unhanded()?;
            return Err(Error::Changed);
        }
        if let Err(error) = self.original.recheck() {
            self.cancel_unhanded()?;
            return Err(error);
        }
        self.local = Local::Handed;
        match session
            .request_first_tower_buy(TowerHandoff { guard }, cancel)
            .await
        {
            Ok(receipt) => Ok(receipt),
            Err(error) => {
                if error.outcome == Outcome::NotSent {
                    self.settle(Terminal::NotSent {
                        reason: Unsent::ActorBeforeWire,
                    })?;
                }
                Err(Error::Changed)
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn finish(
        &mut self,
        receipt: TowerBuyReceipt,
        after: TowerObservation,
    ) -> Result<TowerBuyOutcome, Error> {
        if self.local != Local::Handed {
            return Err(Error::Changed);
        }
        self.original.recheck()?;
        if receipt.quote_hash()? != self.original.stored().digest()? {
            return Err(Error::Proof);
        }
        let proof = receipt.prove(&self.original, &after)?;
        self.settle(Terminal::Observed { proof })
    }

    pub(crate) async fn publication<'a>(
        &self,
        session: &'a Session,
        clock: &'a crate::run_scope::NativeTime,
        cancel: &'a CancellationToken,
    ) -> Result<crate::tower::native::sweep::TowerPublication<'a>, Error> {
        self.original.publication(session, clock, cancel).await
    }

    pub(crate) fn finish_committed(
        &mut self,
        receipt: TowerBuyReceipt,
        after: TowerObservation,
        publication: &crate::tower::native::sweep::TowerPublication<'_>,
    ) -> Result<BuyCommittedOutcome, Error> {
        if self.local != Local::Handed {
            return Err(Error::Changed);
        }
        self.original.recheck()?;
        publication.check(
            self.original.admission()?.run().stamp(),
            &self.original.stored().digest()?,
        )?;
        if receipt.quote_hash()? != self.original.stored().digest()? {
            return Err(Error::Proof);
        }
        let proof = receipt.prove(&self.original, &after)?;
        match self.settle_checked(Terminal::Observed { proof }, Some(publication))? {
            TowerBuyOutcome::Bought => Ok(BuyCommittedOutcome::Bought(sweep::committed_buy(
                &self.original,
                after,
            )?)),
            TowerBuyOutcome::Rejected => Ok(BuyCommittedOutcome::Rejected),
            TowerBuyOutcome::NotSent => Err(Error::Proof),
        }
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "Retain the original owned committed-step payload and its sealed transaction API."
)]
pub(crate) enum BuyCommittedOutcome {
    Bought(sweep::CommittedTowerStep),
    Rejected,
}

#[path = "economic_tower_sweep.rs"]
pub(crate) mod sweep;

#[cfg(test)]
#[path = "economic_tower_tests.rs"]
mod tests;
