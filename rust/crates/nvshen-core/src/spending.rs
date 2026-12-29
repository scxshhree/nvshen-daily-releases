//! Compatible with the Python diamond ledger; no automatic deletion or pending reset.
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use thiserror::Error;

tokio::task_local! {
    static FULL_APPROVAL_TASK: bool;
}

thread_local! {
    static FULL_APPROVAL_THREAD: Cell<bool> = const { Cell::new(false) };
}

static FULL_APPROVAL_GLOBAL_DEPTH: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn is_full_approval_active() -> bool {
    if FULL_APPROVAL_TASK
        .try_with(|flag| *flag)
        .unwrap_or(false)
        || FULL_APPROVAL_THREAD.with(Cell::get)
    {
        return true;
    }
    #[cfg(not(test))]
    {
        FULL_APPROVAL_GLOBAL_DEPTH.load(Ordering::Acquire) > 0
    }
    #[cfg(test)]
    {
        false
    }
}

struct FullApprovalScopeGuard;
impl Drop for FullApprovalScopeGuard {
    fn drop(&mut self) {
        FULL_APPROVAL_GLOBAL_DEPTH.fetch_sub(1, Ordering::Release);
    }
}

pub(crate) async fn scope_full_approval<F: Future>(enabled: bool, fut: F) -> F::Output {
    if !enabled {
        return fut.await;
    }
    FULL_APPROVAL_GLOBAL_DEPTH.fetch_add(1, Ordering::AcqRel);
    let _global_guard = FullApprovalScopeGuard;
    FULL_APPROVAL_TASK.scope(true, fut).await
}

pub(crate) fn run_with_full_approval<T>(enabled: bool, f: impl FnOnce() -> T) -> T {
    if !enabled {
        return f();
    }
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            FULL_APPROVAL_THREAD.with(|cell| cell.set(self.0));
        }
    }
    let prev = FULL_APPROVAL_THREAD.with(|cell| cell.replace(true));
    let _guard = Reset(prev);
    f()
}

pub const CATEGORIES: &[&str] = &[
    "dispatch",
    "tower",
    "guildboss",
    "labyrinth",
    "pass",
    "merchant",
    "other",
    "stargod",
    "quickbattle",
];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub day_limit: u64,
    pub reserve: u64,
    pub categories: BTreeMap<String, u64>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            day_limit: 3000,
            reserve: 1000,
            categories: [
                ("dispatch", 600),
                ("tower", 20),
                ("guildboss", 20),
                ("labyrinth", 2000),
                ("pass", 400),
                ("merchant", 0),
                ("other", 0),
                ("stargod", 700),
                ("quickbattle", 50),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect(),
        }
    }
}

impl Policy {
    pub fn validate(&self) -> Result<(), Error> {
        if self.categories.len() != CATEGORIES.len()
            || CATEGORIES
                .iter()
                .any(|key| !self.categories.contains_key(*key))
            || [self.day_limit, self.reserve]
                .iter()
                .chain(self.categories.values())
                .any(|n| *n > 10_000_000)
        {
            return Err(Error::InvalidPolicy);
        }
        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("钻石预算无效，未执行付费操作")]
    InvalidPolicy,
    #[error("服务器日期未确认，未执行付费操作")]
    InvalidDay,
    #[error("钻石价格或余额未确认，未执行付费操作")]
    InvalidAmount,
    #[error("此角色有待核实的钻石扣款，暂停付费操作")]
    Pending,
    #[error("每日钻石额度不足，未发送付费操作")]
    Limit,
    #[error("本次消费会低于最低保留钻石，未发送付费操作")]
    Reserve,
    #[error("钻石账本不可用，原记录未删除")]
    Storage,
    #[error("付费操作已经发送、跨日或记录已变化")]
    Changed,
}

const REQUIRED_SCHEMA_OBJECTS: &[(&str, &str)] = &[
    ("table", "entries"),
    ("table", "recruit_draw_attempts_v1"),
    ("table", "recruit_cleanup_attempts_v1"),
    ("index", "recruit_draw_attempts_v1_identity_state"),
    ("index", "recruit_draw_attempts_v1_role_state"),
    ("index", "recruit_cleanup_attempts_v1_identity_state"),
    ("index", "recruit_cleanup_attempts_v1_role_state"),
];

#[derive(Clone)]
pub struct Gate {
    path: PathBuf,
    identity: String,
    role_owner: crate::economic::role_owner::RoleOwner,
    policy: Policy,
    full_approval: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub unlimited: bool,
    pub allow_accounted_quickbattle: bool,
    pub full_approval: bool,
}

impl Options {
    pub fn for_full_approval(mut self, enabled: bool) -> Self {
        self.full_approval = enabled;
        if enabled {
            self.unlimited = true;
        }
        self
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub day: i64,
    pub spent: i64,
    pub accounted: i64,
    pub income: i64,
    pub pending: i64,
    pub categories: BTreeMap<String, i64>,
}

pub struct Debit {
    gate: Gate,
    id: String,
    category: String,
    amount: i64,
    day: i64,
    attempted: bool,
    finished: bool,
}

pub fn server_day(timestamp: i64) -> Result<i64, Error> {
    if !(1_600_000_000..=4_102_444_800).contains(&timestamp) {
        return Err(Error::InvalidDay);
    }
    Ok((timestamp + 28800) / 86400)
}

/// Python's existing digest uses ensure_ascii=True and default comma/colon spaces.
pub fn identity(account: &str, channel: &str, rid: u32, server: &str) -> Result<String, Error> {
    if account.is_empty()
        || account.len() > 256
        || channel.is_empty()
        || rid == 0
        || server.is_empty()
    {
        return Err(Error::InvalidPolicy);
    }
    fn ascii(text: &str) -> String {
        let json = serde_json::to_string(text).unwrap();
        let mut output = String::new();
        for character in json.chars() {
            if character.is_ascii() && character != '\u{7f}' {
                output.push(character);
            } else {
                for unit in character.encode_utf16(&mut [0; 2]) {
                    output.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
        output
    }
    let text = format!(
        "[{}, {}, {}, {}]",
        ascii(account),
        ascii(channel),
        rid,
        ascii(server)
    );
    Ok(format!("{:x}", Sha256::digest(text.as_bytes())))
}

#[path = "spending_recruit.rs"]
mod recruit;
#[path="spending_cleanup_preflight130.rs"]
mod cleanup_preflight;

impl Gate {
    pub fn new(
        path: &Path,
        account: &str,
        channel: &str,
        rid: u32,
        server: &str,
        policy: Policy,
    ) -> Result<Self, Error> {
        policy.validate()?;
        let identity = identity(account, channel, rid, server)?;
        let role_owner = crate::economic::role_owner::RoleOwner::capture(
            &identity, rid, server,
        ).map_err(|_| Error::InvalidPolicy)?;
        Ok(Self {
            path: path.into(),
            identity,
            role_owner,
            policy,
            full_approval: false,
        })
    }

    pub fn with_full_approval(mut self, enabled: bool) -> Self {
        self.full_approval = enabled;
        self
    }

    pub fn full_approval(&self) -> bool {
        self.full_approval
    }

    pub fn options(&self) -> Options {
        Options::default().for_full_approval(self.full_approval)
    }

    fn schema_exists_readonly(connection: &Connection) -> Result<bool, Error> {
        let mut stmt = connection
            .prepare("SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2 LIMIT 1")
            .map_err(|_| Error::Storage)?;
        for (kind, name) in REQUIRED_SCHEMA_OBJECTS {
            let present = stmt
                .query_row(params![kind, name], |_| Ok(()))
                .optional()
                .map_err(|_| Error::Storage)?
                .is_some();
            if !present {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn database<T>(
        &self,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        crate::accounts::no_redirect(&self.path).map_err(|_| Error::Storage)?;
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::accounts::no_redirect(parent).map_err(|_| Error::Storage)?;
            std::fs::create_dir_all(parent).map_err(|_| Error::Storage)?;
        }
        crate::accounts::no_redirect(&self.path).map_err(|_| Error::Storage)?;
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut path = self.path.as_os_str().to_owned();
            path.push(suffix);
            crate::accounts::no_redirect(Path::new(&path)).map_err(|_| Error::Storage)?;
        }
        let mut connection = Connection::open(&self.path).map_err(|_| Error::Storage)?;
        connection
            .busy_timeout(crate::run_scope::live_window(5, 30))
            .map_err(|_| Error::Storage)?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|_| Error::Storage)?;
        let run_ddl = !Self::schema_exists_readonly(&connection)?;
        if run_ddl {
            let ddl_tx = connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| Error::Storage)?;
            ddl_tx
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS entries (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
                category TEXT NOT NULL, reserved INTEGER NOT NULL,
                spent INTEGER, income INTEGER NOT NULL DEFAULT 0,
                state TEXT NOT NULL, created INTEGER NOT NULL, updated INTEGER NOT NULL);",
                )
                .map_err(|_| Error::Storage)?;
            crate::economic::recruit::schema(&ddl_tx).map_err(|_| Error::Storage)?;
            ddl_tx.commit().map_err(|_| Error::Storage)?;
        }
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| Error::Storage)?;
        let value = operation(&transaction)?;
        transaction.commit().map_err(|_| Error::Storage)?;
        Ok(value)
    }

    pub fn begin(
        &self,
        category: &str,
        amount: u64,
        balance: u64,
        server_timestamp: i64,
        options: Options,
    ) -> Result<Debit, Error> {
        if !CATEGORIES.contains(&category)
            || amount == 0
            || amount > i64::MAX as u64
            || balance > i64::MAX as u64
        {
            return Err(Error::InvalidAmount);
        }
        let day = server_day(server_timestamp)?;
        let amount = amount as i64;
        let balance = balance as i64;
        if balance < amount {
            return Err(Error::Reserve);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let options = if self.full_approval || is_full_approval_active() {
            options.for_full_approval(true)
        } else {
            options
        };
        self.database(|db| self.reserve_in(db, &id, category, amount, balance, day, options))?;
        Ok(Debit {
            gate: self.clone(),
            id,
            category: category.into(),
            amount,
            day,
            attempted: false,
            finished: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn reserve_in(
        &self,
        db: &Transaction<'_>,
        id: &str,
        category: &str,
        amount: i64,
        balance: i64,
        day: i64,
        options: Options,
    ) -> Result<(), Error> {
        let allow_pending = |error: crate::economic::Error| -> Result<(), Error> {
            match error {
                crate::economic::Error::Pending if options.full_approval => Ok(()),
                crate::economic::Error::Pending => Err(Error::Pending),
                _ => Err(Error::Storage),
            }
        };
        // The dungeon gate checks recruit reservations first for this same role and transaction.
        if let Err(error) = crate::economic::stonedun::check_gate_reservation(db, self) {
            allow_pending(error)?;
        }
        if let Err(error) = crate::economic::tower::sweep::check_spending_reservation(db, &self.identity) {
            allow_pending(error)?;
        }
        self.check_financial_rules_in(db,category,amount,balance,day,options)?;
        let now = chrono::Utc::now().timestamp();
        db.execute(
            "INSERT INTO entries VALUES (?,?,?,?,?,NULL,0,'pending',?,?)",
            params![id, self.identity, day, category, amount, now, now],
        )
        .map_err(|_| Error::Storage)?;
        entry_roles::record(db,id,&self.role_owner).map_err(|_|Error::Storage)?;
        Ok(())
    }

    fn check_financial_rules_in(&self,db:&Connection,category:&str,amount:i64,balance:i64,
        day:i64,options:Options)->Result<(),Error> {
        if !CATEGORIES.contains(&category) || amount<=0 || balance<amount {
            return Err(Error::Reserve);
        }
        let entries_present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entries')",
            [],|row|row.get(0)).map_err(|_|Error::Storage)?;
        if !entries_present {
            if !options.unlimited && !options.full_approval && (amount as u64>self.policy.day_limit || amount as u64>self.policy.categories[category]) {
                return Err(Error::Limit);
            }
            if ((!options.full_approval && !options.unlimited) || category == "dispatch") && balance-amount<self.policy.reserve as i64 {return Err(Error::Reserve);}
            return Ok(());
        }
        // Original same-identity SQL below stays exact. Only immutable role
        // bindings from other identities add pending/usage to this request.
        let alias=entry_roles::financial_aliases(db,&self.role_owner,category,day,options)?;
        if !options.full_approval {
            let mut query = db.prepare("SELECT id FROM entries WHERE identity=? AND (state='pending' OR
                (state='accounted' AND NOT(category='quickbattle' AND ?) AND (reserved>50 OR category=?)))")
                .map_err(|_| Error::Storage)?;
            let mut pending = query.query(params![self.identity,category == "other" && options.allow_accounted_quickbattle,category])
                .map_err(|_| Error::Storage)?;
            let mut archives = None;
            while let Some(row) = pending.next().map_err(|_| Error::Storage)? {
                if !is_full_approval_active() { return Err(Error::Pending); }
                // A typed native gate still enforces its policy and role. Only
                // previously audited, archived charges can be foreign history.
                if archives.is_none() {
                    archives = Some((if category=="pass"{crate::economic::labyrinth::archived_debits}else{crate::economic::labyrinth::unrelated_daily_debits})(db, &self.identity, day)
                        .map_err(|_| Error::Storage)?);
                }
                let id: String = row.get(0).map_err(|_| Error::Storage)?;
                if !archives.as_ref().is_some_and(|ids| ids.contains(&id)) { return Err(Error::Pending); }
            }
        }
        let invalid:i64 = db.query_row("SELECT COUNT(*) FROM entries WHERE identity=? AND (reserved<0 OR income<0 OR spent<0 OR
                (state IN ('confirmed','accounted') AND spent IS NULL) OR state NOT IN ('pending','confirmed','accounted','cancelled'))",
                [&self.identity],|r| r.get(0)).map_err(|_| Error::Storage)?;
        if invalid > 0 {
            return Err(Error::Storage);
        }
        let (total,part):(i64,i64) = db.query_row("SELECT COALESCE(SUM(spent),0),COALESCE(SUM(CASE WHEN category=? THEN spent ELSE 0 END),0)
                FROM entries WHERE identity=? AND day=? AND state IN ('confirmed','accounted')",params![category,self.identity,day],|r| Ok((r.get(0)?,r.get(1)?))).map_err(|_| Error::Storage)?;
        let total=total.checked_add(alias.total).ok_or(Error::Storage)?;
        let part=part.checked_add(alias.part).ok_or(Error::Storage)?;
        if !options.unlimited
            && !options.full_approval
            && (total.checked_add(amount).ok_or(Error::Storage)? as u64 > self.policy.day_limit
                || part.checked_add(amount).ok_or(Error::Storage)? as u64
                    > self.policy.categories[category])
        {
            return Err(Error::Limit);
        }
        if ((!options.full_approval && !options.unlimited) || category == "dispatch")
            && balance - amount < self.policy.reserve as i64
        {
            return Err(Error::Reserve);
        }
        Ok(())
    }

    pub(crate) fn reserve_first_tower_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        identity: &str,
        id: &str,
        balance: u32,
        timestamp: i64,
    ) -> Result<(), Error> {
        if self.path != path || self.identity != identity || balance < 20 {
            return Err(Error::Changed);
        }
        self.reserve_in(
            db,
            id,
            "tower",
            20,
            i64::from(balance),
            server_day(timestamp)?,
            self.options(),
        )
    }

    pub fn summary(&self, server_timestamp: i64) -> Result<Summary, Error> {
        let day = server_day(server_timestamp)?;
        self.database(|db| {
            let mut summary = Summary {day,categories:CATEGORIES.iter().map(|s| (s.to_string(),0)).collect(),..Summary::default()};
            let mut statement = db.prepare("SELECT day,category,reserved,spent,income,state FROM entries WHERE identity=? ORDER BY created,id").map_err(|_| Error::Storage)?;
            let mut rows = statement.query([&self.identity]).map_err(|_| Error::Storage)?;
            while let Some(row) = rows.next().map_err(|_| Error::Storage)? {
                let date:i64 = row.get(0).map_err(|_| Error::Storage)?; let category:String = row.get(1).map_err(|_| Error::Storage)?;
                let reserved:i64 = row.get(2).map_err(|_| Error::Storage)?; let spent:Option<i64> = row.get(3).map_err(|_| Error::Storage)?;
                let income:i64 = row.get(4).map_err(|_| Error::Storage)?; let state:String = row.get(5).map_err(|_| Error::Storage)?;
                if reserved < 0 || income < 0 || spent.is_some_and(|n| n < 0) || !CATEGORIES.contains(&category.as_str())
                    || !["pending","confirmed","accounted","cancelled"].contains(&state.as_str()) { return Err(Error::Storage); }
                if state == "pending" { summary.pending = summary.pending.checked_add(reserved).ok_or(Error::Storage)?; }
                if date == day && ["confirmed","accounted"].contains(&state.as_str()) {
                    let spent = spent.ok_or(Error::Storage)?;
                    summary.spent = summary.spent.checked_add(spent).ok_or(Error::Storage)?;
                    let part = summary.categories.get_mut(&category).ok_or(Error::Storage)?;
                    *part = part.checked_add(spent).ok_or(Error::Storage)?;
                    if state == "accounted" { summary.accounted = summary.accounted.checked_add(spent).ok_or(Error::Storage)?; }
                    if state == "confirmed" { summary.income = summary.income.checked_add(income).ok_or(Error::Storage)?; }
                }
            }
            Ok(summary)
        })
    }
}

impl Debit {
    pub(crate) fn entry_id(&self)->&str { &self.id }
    pub fn mark_sent(&mut self, server_timestamp: i64) -> Result<(), Error> {
        if self.attempted || self.finished || server_day(server_timestamp)? != self.day {
            return Err(Error::Changed);
        }
        self.attempted = true;
        Ok(())
    }

    pub fn confirm(&mut self, spent: u64, income: u64) -> Result<(), Error> {
        if !self.attempted
            || self.finished
            || spent > self.amount as u64
            || income > i64::MAX as u64
        {
            return Err(Error::Changed);
        }
        self.finish("confirmed", Some(spent as i64), income as i64)
    }

    pub fn cancel_unsent(&mut self) -> Result<(), Error> {
        if self.attempted || self.finished {
            return Err(Error::Changed);
        }
        self.finish("cancelled", None, 0)
    }

    fn finish(&mut self, state: &str, spent: Option<i64>, income: i64) -> Result<(), Error> {
        self.gate.database(|db| {
            let count = db.execute("UPDATE entries SET state=?,spent=?,income=?,updated=? WHERE id=? AND identity=? AND state='pending'",
                params![state,spent,income,chrono::Utc::now().timestamp(),self.id,self.gate.identity]).map_err(|_| Error::Storage)?;
            if count != 1 { return Err(Error::Changed); } Ok(())
        })?;
        self.finished = true;
        Ok(())
    }

    /// An unknown small debit is charged at its maximum with a permanent resolution audit.
    pub fn account_small_unknown(&mut self) -> Result<(), Error> {
        if !self.attempted || self.finished || self.amount > 50 {
            return Err(Error::Changed);
        }
        self.gate.database(|db| {
            db.execute_batch("CREATE TABLE IF NOT EXISTS resolution_audit (entry_id TEXT PRIMARY KEY, identity TEXT NOT NULL,
                original_state TEXT NOT NULL,resolution TEXT NOT NULL,reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);").map_err(|_| Error::Storage)?;
            let row:(String,i64,String,i64,Option<i64>,i64,String) = db.query_row("SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",[&self.id],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_| Error::Storage)?;
            if row != (self.gate.identity.clone(),self.day,self.category.clone(),self.amount,None,0,"pending".into()) { return Err(Error::Changed); }
            db.execute("INSERT INTO resolution_audit VALUES (?,?,?,?,?,?,?)",params![self.id,self.gate.identity,"pending","accounted",self.amount,
                "用户授权小额待核实扣款按上限自动记账",chrono::Utc::now().timestamp()]).map_err(|_| Error::Storage)?;
            let count = db.execute("UPDATE entries SET state='accounted',spent=?,updated=? WHERE id=? AND identity=? AND state='pending'",
                params![self.amount,chrono::Utc::now().timestamp(),self.id,self.gate.identity]).map_err(|_| Error::Storage)?;
            if count != 1 { return Err(Error::Changed); } Ok(())
        })?;
        self.finished = true;
        Ok(())
    }
}

// No Drop cleanup: process loss or abandoned ownership conservatively retains the reservation.

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1793620000;
    fn gate(path: &Path) -> Gate {
        Gate::new(
            path,
            "fixture-account",
            "gjx",
            7,
            "ns_300",
            Policy::default(),
        )
        .unwrap()
    }

    #[test]
    fn native_daily_archives_require_same_owner_audit_and_earlier_day() {
        let folder = tempfile::tempdir().unwrap();
        let gate = gate(&folder.path().join("ledger.sqlite3"));
        gate.database(|db| {
            db.execute_batch("CREATE TABLE resolution_audit(entry_id,identity,original_state,resolution,reserved,evidence,created);
                CREATE TABLE historical_debit_archives(id,identity,day,category,reserved,original_updated,archived_at,authority);").unwrap();
            db.execute("INSERT INTO entries VALUES ('old',?1,1,'pass',150,150,0,'accounted',86400,86500)",[&gate.identity]).unwrap();
            db.execute("INSERT INTO historical_debit_archives VALUES ('old',?1,1,'pass',150,86500,86501,'archive')",[&gate.identity]).unwrap();
            let check = |day| gate.check_financial_rules_in(db,"stargod",100,50000,day,Options::default());
            run_with_full_approval(true, || {
                assert_eq!(check(2),Err(Error::Pending));
                db.execute("INSERT INTO resolution_audit VALUES ('old',?1,'pending','accounted',150,'max',86500)",[&gate.identity]).unwrap();
                assert_eq!(check(1),Err(Error::Pending));
                assert_eq!(check(2),Ok(()));
                db.execute("UPDATE historical_debit_archives SET identity='different'",[]).unwrap();
                assert_eq!(check(2),Err(Error::Pending));
                db.execute("UPDATE historical_debit_archives SET identity=?1",[&gate.identity]).unwrap();
                db.execute("UPDATE entries SET state='pending',spent=NULL",[]).unwrap();
                assert_eq!(check(2),Err(Error::Pending));
                db.execute("UPDATE entries SET state='accounted',spent=150",[]).unwrap();
            });
            assert_eq!(check(2),Err(Error::Pending));
            Ok(())
        }).unwrap();
    }

    #[test]
    fn unknown_large_debit_survives_new_gate_and_new_day() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite3");
        let mut debit = gate(&path)
            .begin("dispatch", 100, 5000, NOW, Options::default())
            .unwrap();
        debit.mark_sent(NOW).unwrap();
        drop(debit);
        assert!(matches!(
            gate(&path).begin("tower", 20, 5000, NOW + 86400, Options::default()),
            Err(Error::Pending)
        ));
        assert_eq!(gate(&path).summary(NOW + 86400).unwrap().pending, 100);
    }

    #[test]
    fn permits_one_send_and_confirmation_and_counts_real_income() {
        let folder = tempfile::tempdir().unwrap();
        let gate = gate(&folder.path().join("ledger.sqlite3"));
        let mut debit = gate
            .begin("dispatch", 50, 5000, NOW, Options::default())
            .unwrap();
        assert_eq!(debit.confirm(50, 100), Err(Error::Changed));
        debit.mark_sent(NOW).unwrap();
        assert_eq!(debit.mark_sent(NOW), Err(Error::Changed));
        assert_eq!(debit.cancel_unsent(), Err(Error::Changed));
        debit.confirm(45, 100).unwrap();
        assert_eq!(debit.confirm(45, 100), Err(Error::Changed));
        let summary = gate.summary(NOW).unwrap();
        assert_eq!(
            (summary.spent, summary.income, summary.pending),
            (45, 100, 0)
        );
    }

    #[test]
    fn small_accounting_is_audited_and_same_category_stays_blocked() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite3");
        let gate = gate(&path);
        let mut debit = gate
            .begin("quickbattle", 50, 5000, NOW, Options::default())
            .unwrap();
        debit.mark_sent(NOW).unwrap();
        debit.account_small_unknown().unwrap();
        assert!(matches!(
            gate.begin("quickbattle", 50, 5000, NOW, Options::default()),
            Err(Error::Pending)
        ));
        let mut tower = gate
            .begin("tower", 20, 5000, NOW, Options::default())
            .unwrap();
        tower.cancel_unsent().unwrap();
        assert_eq!(gate.summary(NOW).unwrap().accounted, 50);
        let connection = Connection::open(path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM resolution_audit", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn cancellation_cross_day_limits_and_dispatch_reserve() {
        let folder = tempfile::tempdir().unwrap();
        let gate = gate(&folder.path().join("ledger.sqlite3"));
        assert!(matches!(
            gate.begin("tower", 21, 5000, NOW, Options::default()),
            Err(Error::Limit)
        ));
        assert!(matches!(
            gate.begin(
                "dispatch",
                50,
                1049,
                NOW,
                Options {
                    unlimited: true,
                    ..Options::default()
                }
            ),
            Err(Error::Reserve)
        ));
        let mut debit = gate
            .begin("dispatch", 50, 5000, NOW, Options::default())
            .unwrap();
        assert_eq!(debit.mark_sent(NOW + 86400), Err(Error::Changed));
        debit.cancel_unsent().unwrap();
        assert_eq!(gate.summary(NOW).unwrap().pending, 0);
        assert!(server_day(0).is_err());
    }

    #[test]
    fn concurrent_gates_cannot_reserve_twice() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite3");
        let gate = gate(&path);
        let other = gate.clone();
        let first = std::thread::spawn(move || {
            gate.begin("dispatch", 50, 5000, NOW, Options::default())
                .is_ok()
        });
        let second = std::thread::spawn(move || {
            other
                .begin("dispatch", 50, 5000, NOW, Options::default())
                .is_ok()
        });
        assert_eq!(
            usize::from(first.join().unwrap()) + usize::from(second.join().unwrap()),
            1
        );
    }

    #[cfg(windows)]
    #[test]
    fn redirected_ledger_parent_cannot_read_reserve_or_create_in_another_directory() {
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("original");
        let redirected = folder.path().join("redirected");
        std::fs::create_dir(&original).unwrap();
        let path = original.join("ledger.sqlite3");
        let mut pending = gate(&path)
            .begin("dispatch", 30, 5000, NOW, Options::default())
            .unwrap();
        pending.mark_sent(NOW).unwrap();
        drop(pending);
        let before = std::fs::read(&path).unwrap();
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&redirected)
            .arg(&original)
            .output()
            .unwrap();
        assert!(output.status.success(), "temporary junction setup failed");
        let via = gate(&redirected.join("ledger.sqlite3"));
        assert!(matches!(via.summary(NOW), Err(Error::Storage)));
        assert!(matches!(
            via.begin("dispatch", 30, 5000, NOW, Options::default()),
            Err(Error::Storage)
        ));
        let missing = gate(&redirected.join("never-created").join("ledger.sqlite3"));
        assert!(matches!(missing.summary(NOW), Err(Error::Storage)));
        assert!(!original.join("never-created").exists());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn imports_python_identity_and_ledger_rows_without_resetting_pending() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../data/ledger-fixtures.json")).unwrap();
        for row in fixture["identities"].as_array().unwrap() {
            assert_eq!(
                identity(row["account"].as_str().unwrap(), "gjx", 7, "ns_300").unwrap(),
                row["identity"]
            );
        }
        for case in fixture["cases"].as_array().unwrap() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("ledger.sqlite3");
            let gate = gate(&path);
            gate.database(|db| {
                for row in case["rows"].as_array().unwrap() {
                    db.execute(
                        "INSERT INTO entries VALUES (?,?,?,?,?,?,?,?,?,?)",
                        params![
                            row[0].as_str().unwrap(),
                            row[1].as_str().unwrap(),
                            row[2].as_i64().unwrap(),
                            row[3].as_str().unwrap(),
                            row[4].as_i64().unwrap(),
                            row[5].as_i64(),
                            row[6].as_i64().unwrap(),
                            row[7].as_str().unwrap(),
                            row[8].as_i64().unwrap(),
                            row[9].as_i64().unwrap()
                        ],
                    )
                    .map_err(|_| Error::Storage)?;
                }
                Ok(())
            })
            .unwrap();
            let summary = serde_json::to_value(gate.summary(NOW).unwrap()).unwrap();
            assert_eq!(summary, case["summary"]);
            let result = gate.begin("dispatch", 50, 5000, NOW, Options::default());
            if case["state"] == "confirmed" {
                assert!(result.is_ok());
            } else {
                assert!(matches!(result, Err(Error::Pending)));
            }
        }
    }

    #[test]
    fn twelve_thread_concurrent_gate_lifecycle_has_zero_busy_and_preserves_invariants() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("concurrent_ledger.sqlite3");
        let mut policy = Policy::default();
        policy.day_limit = 10_000_000;
        policy.reserve = 0;
        for limit in policy.categories.values_mut() {
            *limit = 10_000_000;
        }
        let base_gate = Gate::new(&path, "account-0", "gjx", 7, "ns_300", policy.clone()).unwrap();
        let mut init_debit = base_gate
            .begin("dispatch", 10, 100_000, NOW, Options::default())
            .unwrap();
        init_debit.cancel_unsent().unwrap();

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(12));
        let workers = (0..12)
            .map(|idx| {
                let g = Gate::new(
                    &path,
                    &format!("account-{idx}"),
                    "gjx",
                    (idx as u32) + 10,
                    "ns_300",
                    policy.clone(),
                )
                .unwrap();
                let sync = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || -> Result<(), Error> {
                    sync.wait();
                    for step in 0..8 {
                        let mut debit = g.begin("dispatch", 10, 100_000, NOW, Options::default())?;
                        if step % 2 == 0 {
                            debit.mark_sent(NOW)?;
                            debit.confirm(10, 5)?;
                        } else {
                            debit.cancel_unsent()?;
                        }
                        let _ = g.summary(NOW)?;
                    }
                    let summary = g.summary(NOW)?;
                    assert_eq!(summary.pending, 0);
                    assert_eq!(summary.spent, 4 * 10);
                    assert_eq!(summary.income, 4 * 5);
                    Ok(())
                })
            })
            .collect::<Vec<_>>();

        for worker in workers {
            worker.join().unwrap().unwrap();
        }

        let summary = base_gate.summary(NOW).unwrap();
        assert_eq!(summary.pending, 0);
        assert_eq!(summary.spent, 0);
        assert_eq!(summary.income, 0);
    }
}

#[path = "spending_quickbattle.rs"]
pub(crate) mod quickbattle;

#[path = "spending_pass.rs"]
pub(crate) mod battlepass;

#[path = "spending_dispatch.rs"]
pub(crate) mod dispatch;

#[path = "spending_stonedun.rs"]
mod stonedun;
#[path="spending_guildboss.rs"]
mod guildboss;
#[path="spending_heaven.rs"]
mod heaven;
#[path="spending_endless2.rs"]
mod endless2;
#[path="spending_guildbox.rs"]
mod guildbox;
#[path="spending_helper.rs"]
mod helper;
#[path="spending_element.rs"]
mod element;

// Only the retained original arena control owner can reserve this typed budget.
impl Gate {
    pub(crate) fn reserve_arena_control_in(&self,db:&Transaction<'_>,owner:&crate::transport::arena235::ControlOwner)->Result<(),Error> {
        owner.original().map_err(|_|Error::Changed)?;
        if owner.kind()!=crate::arena235_domain::completion::ControlKind::Buy
            ||owner.identity().map_err(|_|Error::Changed)?!=self.identity||owner.path()!=self.path
            ||owner.policy().is_none_or(|policy|serde_json::to_value(policy).ok()!=serde_json::to_value(&self.policy).ok()) {
            return Err(Error::Changed);
        }
        self.reserve_in(db,&owner.attempt().simple().to_string(),"other",20,
            i64::try_from(owner.balance().map_err(|_|Error::InvalidAmount)?).map_err(|_|Error::InvalidAmount)?,
            owner.day().map_err(|_|Error::InvalidDay)?,self.options())
    }
}

#[path="spending_blackshop.rs"]
mod blackshop;

#[path="spending_labyrinth.rs"]mod labyrinth;
#[path="spending_shop_purchase.rs"]mod shop_purchase;
#[path="spending_practise_primus.rs"]mod practise_primus;

#[path="spending_entry_roles.rs"]pub(crate) mod entry_roles;

#[path="spending_gemrealm.rs"]mod gemrealm;
#[path="spending_additional_play.rs"]mod additional_play;

#[path="spending_guild_modes.rs"]mod guild_modes;
