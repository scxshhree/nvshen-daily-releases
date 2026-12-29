//! Canonical role-wide dispatch batch permits in the original free Journal.
use super::*;
use crate::{
    assets::SessionNonce,
    economic_callers::dispatch_claim::DispatchAdmission,
    free_rewards::dispatch_claim_native::{Quote, Settlement},
    legacy_admission::dispatch_claim::DispatchLegacy,
    run_scope::SendGuard,
    settings::dispatch_claim::Admission,
};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    Reservation,
    Attempt,
    Confirmation,
    FinalHandoff,
    FinalReceiptRead,
}
#[cfg(test)]
type BoundaryCallback = (Boundary, Box<dyn FnOnce()>);
#[cfg(test)]
std::thread_local! {
    static BOUNDARY:std::cell::RefCell<Option<BoundaryCallback>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn set_boundary(at: Boundary, callback: Box<dyn FnOnce()>) {
    BOUNDARY.with(|slot| *slot.borrow_mut() = Some((at, callback)));
}
#[cfg(test)]
fn boundary(at: Boundary) {
    let callback = BOUNDARY.with(|slot| {
        let selected = slot
            .borrow()
            .as_ref()
            .is_some_and(|(phase, _)| *phase == at);
        if selected {
            slot.borrow_mut().take().map(|(_, callback)| callback)
        } else {
            None
        }
    });
    if let Some(callback) = callback {
        callback();
    }
}
fn schema(db: &Transaction<'_>) -> Result<(), String> {
    schema_boundary::require_original_preimage(db)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS dispatch_claim_receipts_v1 (
        id TEXT PRIMARY KEY, role_key TEXT NOT NULL, identity TEXT NOT NULL,
        cycle TEXT NOT NULL, day INTEGER NOT NULL, state TEXT NOT NULL,
        before_json TEXT NOT NULL, after_json TEXT, created INTEGER NOT NULL, updated INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key);")
        .map_err(|_| error())?;
    let mut statement = db
        .prepare("PRAGMA table_info(dispatch_claim_receipts_v1)")
        .map_err(|_| error())?;
    let columns = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|_| error())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| error())?;
    let expected: [(String, String, i64, i64); 10] = [
        ("id", "TEXT", 0, 1),
        ("role_key", "TEXT", 1, 0),
        ("identity", "TEXT", 1, 0),
        ("cycle", "TEXT", 1, 0),
        ("day", "INTEGER", 1, 0),
        ("state", "TEXT", 1, 0),
        ("before_json", "TEXT", 1, 0),
        ("after_json", "TEXT", 0, 0),
        ("created", "INTEGER", 1, 0),
        ("updated", "INTEGER", 1, 0),
    ]
    .map(|(name, kind, nonnull, pk)| (name.to_string(), kind.to_string(), nonnull, pk));
    if columns != expected {
        return Err("Original dispatch claim receipt schema changed".into());
    }
    Ok(())
}
fn clear(db: &Transaction<'_>, role: &str) -> Result<(), String> {
    check_role(db, role, None)
}
fn check_role(db: &Connection, role: &str, live: Option<&str>) -> Result<(), String> {
    // Both original claims and mutations are verified by the same role-aware pass.
    mutations::validate_existing_mutations(db, role, live)?;
    Ok(())
}
#[derive(Clone)]
struct ReceiptOrigin {
    journal: Journal,
    id: String,
    role_key: String,
    identity: String,
    cycle: String,
    day: i64,
    before: String,
}
impl ReceiptOrigin {
    fn database<T>(
        &self,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        crate::accounts::no_redirect(&self.journal.path).map_err(|_| error())?;
        let mut connection = Connection::open_with_flags(
            &self.journal.path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(|_| error())?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|_| error())?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|_| error())?;
        #[cfg(all(test, windows))]
        schema_boundary::sql_wait_probe::install_pending(&connection)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| error())?;
        let result = operation(&transaction)?;
        transaction.commit().map_err(|_| error())?;
        Ok(result)
    }
    fn require_row(&self, db: &Transaction<'_>, state: &str) -> Result<(), String> {
        let row: (String, String, String, i64, String, String, Option<String>) = db
            .query_row(
                "SELECT role_key,identity,cycle,day,state,before_json,after_json
             FROM dispatch_claim_receipts_v1 WHERE id=?",
                [&self.id],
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
                self.role_key.clone(),
                self.identity.clone(),
                self.cycle.clone(),
                self.day,
                state.to_string(),
                self.before.clone(),
                None,
            )
        {
            return Err(
                "Original dispatch receipt identity/state changed; no row was rewritten".into(),
            );
        }
        Ok(())
    }
    fn recheck_attempted(&self) -> Result<(), String> {
        #[cfg(test)]
        boundary(Boundary::FinalHandoff);
        self.database(|db| {
            Journal::check(db, &self.identity, "dispatch")?;
            schema(db)?;
            #[cfg(test)]
            boundary(Boundary::FinalReceiptRead);
            check_role(db, &self.role_key, Some(&self.id))?;
            self.require_row(db, "attempted")
        })
    }
}
#[derive(Clone)]
pub(crate) struct Handoff {
    receipt: ReceiptOrigin,
    quote: Quote,
    caller: DispatchAdmission,
    admission: Admission,
    legacy: DispatchLegacy,
    guard: SendGuard,
}
impl Handoff {
    pub(crate) fn native(&self) -> &SendGuard {
        &self.guard
    }
    pub(crate) fn recheck_receipt(&self) -> Result<(), String> {
        if self.receipt.journal.path.as_path() != self.caller.journal_path()
            || self.receipt.identity != self.caller.identity()
            || self.receipt.day != self.guard.service_day()
        {
            return Err(
                "Dispatch final receipt belongs to another original Journal/admission/day".into(),
            );
        }
        self.receipt.recheck_attempted()
    }
    pub(crate) fn recheck_admission(&self) -> Result<(), String> {
        self.caller.recheck()?;
        self.admission.recheck()?;
        self.legacy.check()
    }
    pub(crate) fn check(
        &self,
        nonce: SessionNonce,
        codec: &Codec,
        cache: &VecDeque<Packet>,
        cursor: u64,
        now: i64,
    ) -> Result<(), String> {
        if nonce != self.quote.nonce() || nonce != self.caller.nonce() {
            return Err("Dispatch actor identity changed".into());
        }
        self.quote.check_window(codec, cache, cursor, now)
    }
}
pub(crate) struct DispatchPermit {
    journal: Journal,
    id: String,
    role_key: String,
    cycle: String,
    before: String,
    day: i64,
    handoff: Handoff,
    attempted: bool,
    handed: bool,
    finished: bool,
}
impl Journal {
    pub(crate) fn dispatch_recovery_digest(
        &self,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<String, String> {
        self.dispatch_public_preflight(identity, rid, server, true)?;
        let mut records: Vec<(String, String, String)> = Vec::new();
        if self.path.exists() {
            let role = crate::legacy_giftcode::role_digest(rid, server)?;
            let mut connection =
                Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .map_err(|_| error())?;
            connection
                .busy_timeout(Duration::from_secs(5))
                .map_err(|_| error())?;
            let tx = connection.transaction().map_err(|_| error())?;
            for (table, filter, selected) in [
                ("dispatch_claim_receipts_v1", "role_key=?", role.as_str()),
                (
                    "free_reward_receipts",
                    "identity=? AND task IN ('dispatch','hangji')",
                    identity,
                ),
            ] {
                let exists: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM sqlite_master WHERE name=?",
                        [table],
                        |row| row.get(0),
                    )
                    .map_err(|_| error())?;
                if exists == 0 {
                    continue;
                }
                let sql = format!("SELECT id,state,before_json,after_json FROM {table} WHERE {filter} ORDER BY id");
                let mut statement = tx.prepare(&sql).map_err(|_| error())?;
                let mut rows = statement.query([selected]).map_err(|_| error())?;
                while let Some(row) = rows.next().map_err(|_| error())? {
                    let id: String = row.get(0).map_err(|_| error())?;
                    let state: String = row.get(1).map_err(|_| error())?;
                    let before: String = row.get(2).map_err(|_| error())?;
                    let after: Option<String> = row.get(3).map_err(|_| error())?;
                    if records.len() >= 100_000 {
                        return Err(error());
                    }
                    let digest = format!(
                        "{:x}",
                        Sha256::digest(
                            serde_json::to_vec(&(table, &id, state, before, after))
                                .map_err(|_| error())?,
                        )
                    );
                    records.push((table.to_owned(), id, digest));
                }
            }
            tx.commit().map_err(|_| error())?;
        }
        Ok(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&records).map_err(|_| error())?,)
        ))
    }
    pub(crate) fn dispatch_public_preflight(
        &self,
        identity: &str,
        rid: u32,
        server: &str,
        idle: bool,
    ) -> Result<(), String> {
        if !identity_valid(identity)
            || !self.path.is_absolute()
            || self.path.file_name().and_then(|name| name.to_str())
                != Some("free-rewards-v1.sqlite3")
        {
            return Err("Original dispatch preflight journal/identity is invalid".into());
        }
        let role = crate::legacy_giftcode::role_digest(rid, server)?;
        crate::accounts::no_redirect(&self.path).map_err(|_| error())?;
        if let Some(parent) = self.path.parent() {
            crate::accounts::no_redirect(parent).map_err(|_| error())?;
        }
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut path = self.path.as_os_str().to_owned();
            path.push(suffix);
            crate::accounts::no_redirect(Path::new(&path)).map_err(|_| error())?;
        }
        if !self.path.exists() {
            return Ok(());
        }
        let mut db =
            Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| error())?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| error())?;
        let tx = db.transaction().map_err(|_| error())?;
        Self::check(&tx, identity, "dispatch")?;
        if idle {
            Self::check(&tx, identity, "hangji")?;
        }
        schema_boundary::require_original_preimage(&tx)?;
        let exists: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='dispatch_claim_receipts_v1'",
                [],
                |row| row.get(0),
            )
            .map_err(|_| error())?;
        if exists != 0 {
            check_role(&tx, &role, None)?;
        }
        tx.commit().map_err(|_| error())
    }

    pub(crate) fn reserve_dispatch_claim(
        &self,
        caller: &DispatchAdmission,
        quote: &Quote,
        admission: &Admission,
        legacy: &DispatchLegacy,
        guard: &SendGuard,
    ) -> Result<DispatchPermit, String> {
        let identity = caller.identity();
        let role = caller.role();
        caller.recheck()?;
        if self.path.as_path() != caller.journal_path()
            || quote.nonce() != caller.nonce()
            || admission.evidence() != caller.row().evidence()
        {
            return Err("Dispatch original admission/journal/actor pairing changed".into());
        }
        if !identity_valid(identity)
            || admission.options().dry
            || !admission.options().enabled
            || quote.state().finished().is_empty()
        {
            return Err("Dispatch claim requires a live original enabled reward phase".into());
        }
        admission.recheck()?;
        legacy.check()?;
        let scope = guard.evidence();
        if scope["rid"].as_u64() != Some(u64::from(role.rid))
            || scope["server"].as_str() != Some(role.server_id.as_str())
            || scope["name"].as_str() != Some(role.name.as_str())
        {
            return Err("Dispatch quote role differs from its original native scope".into());
        }
        quote.state().check_maturation(guard.server_time())?;
        let role_key = crate::legacy_giftcode::role_digest(role.rid, &role.server_id)?;
        let finished: Vec<_> = quote
            .state()
            .order_list
            .iter()
            .filter(|order| order.status == 3)
            .map(|order| (order.order_id, order.order_bid, order.end_time))
            .collect();
        let cycle = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(&role_key, finished)).map_err(|_| error())?)
        );
        let before = proof(
            &json!({"kind":"dispatch-claim-original","quote":quote.evidence(),
            "role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name},
            "identity":identity,"admission":admission.evidence(),"scope":guard.evidence()}),
        )?;
        let day = guard.service_day();
        let id = uuid::Uuid::new_v4().simple().to_string();
        #[cfg(test)]
        boundary(Boundary::Reservation);
        self.database(|db| {
            Self::check(db, identity, "dispatch")?;
            schema(db)?;
            mutations::retire_previous_ticket(db,&role_key,identity,day)?;
            clear(db, &role_key)?;
            let confirmed: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM dispatch_claim_receipts_v1
                WHERE role_key=? AND cycle=? AND state='confirmed'",
                    params![role_key, cycle],
                    |row| row.get(0),
                )
                .map_err(|_| error())?;
            if confirmed != 0 {
                return Err("This original finished dispatch set is already settled".into());
            }
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO dispatch_claim_receipts_v1 VALUES (?,?,?,?,?,'reserved',?,NULL,?,?)",
                params![id, role_key, identity, cycle, day, before, now, now],
            )
            .map_err(|_| error())?;
            Ok(())
        })?;
        let receipt = ReceiptOrigin {
            journal: self.clone(),
            id: id.clone(),
            role_key: role_key.clone(),
            identity: identity.into(),
            cycle: cycle.clone(),
            day,
            before: before.clone(),
        };
        Ok(DispatchPermit {
            journal: self.clone(),
            id,
            role_key,
            cycle,
            before,
            day,
            handoff: Handoff {
                receipt,
                quote: quote.clone(),
                caller: caller.clone(),
                admission: admission.clone(),
                legacy: legacy.clone(),
                guard: guard.clone(),
            },
            attempted: false,
            handed: false,
            finished: false,
        })
    }
}
impl DispatchPermit {
    pub(crate) fn terminal_saved(&self) -> bool {
        self.finished
    }
    pub(crate) fn same_caller(&self, caller: &DispatchAdmission) -> bool {
        self.handoff.caller.same(caller)
    }
    fn transition(&mut self, from: &str, to: &str, after: Option<String>) -> Result<(), String> {
        if self.finished {
            return Err("Dispatch claim receipt is already terminal".into());
        }
        if self.journal.path != self.handoff.receipt.journal.path {
            return Err("Dispatch transition no longer belongs to its original Journal".into());
        }
        self.handoff.receipt.database(|db| {
            schema(db)?;
            self.handoff.receipt.require_row(db,from)?;
            let changed = db.execute("UPDATE dispatch_claim_receipts_v1 SET state=?,after_json=?,updated=?
                WHERE id=? AND role_key=? AND identity=? AND cycle=? AND day=? AND before_json=? AND state=? AND after_json IS NULL",
                params![to,after,chrono::Utc::now().timestamp(),self.id,self.role_key,
                    self.handoff.receipt.identity,self.cycle,self.day,self.before,from]).map_err(|_| error())?;
            if changed != 1 { return Err("Original dispatch receipt changed".into()); }
            Ok(())
        })?;
        self.finished = to != "attempted";
        Ok(())
    }
    pub(crate) fn prepare(&mut self) -> Result<(), String> {
        if self.attempted || self.handed || self.finished {
            return Err("Dispatch permit cannot be reused".into());
        }
        self.handoff.admission.recheck()?;
        self.handoff.legacy.check()?;
        #[cfg(test)]
        boundary(Boundary::Attempt);
        self.transition("reserved", "attempted", None)?;
        self.attempted = true;
        Ok(())
    }
    pub(crate) fn cancel_unsent(&mut self, reason: &str) -> Result<(), String> {
        if self.handed {
            return Err("A handed dispatch batch cannot be called unsent".into());
        }
        let from = if self.attempted {
            "attempted"
        } else {
            "reserved"
        };
        self.transition(
            from,
            "not_sent",
            Some(proof(
                &json!({"kind":"dispatch-confirmed-unsent","reason":reason}),
            )?),
        )
    }
    pub(crate) async fn send_once(
        &mut self,
        session: &Session,
        guard: SendGuard,
        cancel: &CancellationToken,
    ) -> Result<Packet, String> {
        if !self.attempted || self.handed || self.finished || guard.service_day() != self.day {
            return Err("Dispatch prepared permit is unavailable or belongs to another day".into());
        }
        self.handoff.guard = guard;
        self.handed = true;
        match session
            .send_dispatch_claim(self.handoff.clone(), cancel)
            .await
        {
            Ok(packet) => Ok(packet),
            Err(cause) => {
                let mut detail = cause.to_string();
                if cause.outcome == Outcome::NotSent {
                    if let Err(saved) = self.transition(
                        "attempted",
                        "not_sent",
                        Some(proof(&json!({
                            "kind":"dispatch-actor-confirmed-unsent","reason":detail,
                            "scope":self.handoff.guard.evidence()
                        }))?),
                    ) {
                        detail.push_str(&format!("; not-sent receipt failed: {saved}"));
                    }
                }
                Err(detail)
            }
        }
    }
    pub(crate) fn confirm(&mut self, settlement: &Settlement) -> Result<(), String> {
        if !self.attempted
            || !self.handed
            || !settlement.belongs_to(&self.handoff.quote)
            || !settlement
                .claimed()
                .is_subset(&self.handoff.quote.state().finished())
            || settlement.claimed().is_empty()
        {
            return Err("Dispatch settlement is not this batch's owned subset".into());
        }
        #[cfg(test)]
        boundary(Boundary::Confirmation);
        self.transition("attempted", "confirmed", Some(proof(settlement.proof())?))
    }
}

#[cfg(test)]
#[path = "dispatch_claim_tests.rs"]
mod tests;

#[path = "dispatch_mutation_receipts.rs"]
pub(crate) mod mutations;

#[path = "dispatch_claim_schema_boundary.rs"]
pub(crate) mod schema_boundary;

#[cfg(all(test, windows))]
#[path = "dispatch_claim_terminal_fixture.rs"]
pub(crate) mod terminal_fixture;

pub(crate) struct ConfirmedClaimTerminal{
    handoff:Handoff,terminal:String,settlement:Settlement,
    custody:std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>,
}
impl ConfirmedClaimTerminal{
    pub(crate) fn require_original(&self)->Result<(),String>{
        self.handoff.admission.check_result_custody()?;self.custody.current()?;
        if self.custody.path()!=self.handoff.receipt.journal.path||!self.settlement.belongs_to(&self.handoff.quote)
            ||proof(self.settlement.proof())?!=self.terminal{return Err("Original dispatch claim terminal lost its exact settlement".into());}
        self.handoff.receipt.database(|db|{
            Journal::check(db,&self.handoff.receipt.identity,"dispatch")?;schema(db)?;check_role(db,&self.handoff.receipt.role_key,None)?;
            let row:(String,String,String,i64,String,String,Option<String>)=db.query_row("SELECT role_key,identity,cycle,day,state,before_json,after_json FROM dispatch_claim_receipts_v1 WHERE id=?",[&self.handoff.receipt.id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?))).map_err(|_|error())?;
            let r=&self.handoff.receipt;if row!=(r.role_key.clone(),r.identity.clone(),r.cycle.clone(),r.day,"confirmed".into(),r.before.clone(),Some(self.terminal.clone())){return Err("Original dispatch claim terminal whole row changed".into());}Ok(())
        })?;self.custody.current()?;self.handoff.admission.check_result_custody()
    }
    pub(crate) fn count(&self)->usize{self.settlement.claimed().len()}
    pub(crate) fn nonce(&self)->SessionNonce{self.handoff.caller.nonce()}
    pub(crate) fn identity(&self)->&str{&self.handoff.receipt.identity}
}
impl DispatchPermit{
    pub(crate) fn confirmed_terminal_original(&self,settlement:&Settlement,custody:std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>)->Result<std::sync::Arc<ConfirmedClaimTerminal>,String>{
        if !self.finished||!self.attempted||!self.handed||!settlement.belongs_to(&self.handoff.quote){return Err("Dispatch claim has no committed original terminal".into());}
        let fact=std::sync::Arc::new(ConfirmedClaimTerminal{handoff:self.handoff.clone(),terminal:proof(settlement.proof())?,settlement:settlement.clone(),custody});fact.require_original()?;Ok(fact)
    }
}

pub(super) fn replacement_clear(db:&Connection)->Result<(),String>{mutations::replacement_clear(db)}

pub(super) fn validate_transfer(db:&Connection)->Result<(),String>{schema_boundary::require_original_preimage(db)?;let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='dispatch_claim_receipts_v1')",[],|r|r.get(0)).map_err(|_|error())?;if !exists{return Ok(());}mutations::validate_existing_mutations(db,&"0".repeat(64),None)}
