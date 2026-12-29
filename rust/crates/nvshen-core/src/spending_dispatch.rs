//! Original entries ledger, with an immutable link to the original dispatch receipt.
use super::*;
use crate::{
    assets::diamond_history::dispatch_execute_diamonds::DispatchDiamonds,
    dispatch_execute::{ActionKind, Draft, ListTransition},
};

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Row {
    id: String,
    identity: String,
    day: i64,
    category: String,
    reserved: i64,
    spent: Option<i64>,
    income: i64,
    state: String,
    created: i64,
    updated: i64,
}

fn row(db: &Connection, id: &str) -> Result<Row, Error> {
    db.query_row(
        "SELECT id,identity,day,category,reserved,spent,income,state,created,updated
         FROM entries WHERE id=?",
        [id],
        |r| {
            Ok(Row {
                id: r.get(0)?,
                identity: r.get(1)?,
                day: r.get(2)?,
                category: r.get(3)?,
                reserved: r.get(4)?,
                spent: r.get(5)?,
                income: r.get(6)?,
                state: r.get(7)?,
                created: r.get(8)?,
                updated: r.get(9)?,
            })
        },
    )
    .map_err(|_| Error::Storage)
}

fn path(path: &Path) -> Result<(), Error> {
    if !path.is_absolute()
        || path.file_name().and_then(|name| name.to_str()) != Some("diamond_spending.sqlite3")
        || !path.is_file()
    {
        return Err(Error::Storage);
    }
    crate::accounts::no_redirect(path).map_err(|_| Error::Storage)?;
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        crate::accounts::no_redirect(Path::new(&sidecar)).map_err(|_| Error::Storage)?;
    }
    Ok(())
}

fn schema(db: &Connection) -> Result<(), Error> {
    let mut query = db
        .prepare("PRAGMA table_xinfo(entries)")
        .map_err(|_| Error::Storage)?;
    let columns = query
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    let expected = [
        ("id", "TEXT", 0, 1, 0),
        ("identity", "TEXT", 1, 0, 0),
        ("day", "INTEGER", 1, 0, 0),
        ("category", "TEXT", 1, 0, 0),
        ("reserved", "INTEGER", 1, 0, 0),
        ("spent", "INTEGER", 0, 0, 0),
        ("income", "INTEGER", 1, 0, 0),
        ("state", "TEXT", 1, 0, 0),
        ("created", "INTEGER", 1, 0, 0),
        ("updated", "INTEGER", 1, 0, 0),
    ]
    .map(|(name, kind, nn, pk, hidden)| (name.to_owned(), kind.to_owned(), nn, pk, hidden));
    let triggers: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger'
         AND tbl_name IN ('entries','dispatch_debit_proofs_v1')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| Error::Storage)?;
    if columns != expected || triggers != 0 {
        return Err(Error::Storage);
    }
    let kind: Option<String> = db
        .query_row(
            "SELECT type FROM sqlite_master WHERE name='dispatch_debit_proofs_v1'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| Error::Storage)?;
    if let Some(kind) = kind {
        if kind != "table" {
            return Err(Error::Storage);
        }
        let mut query = db
            .prepare("PRAGMA table_xinfo(dispatch_debit_proofs_v1)")
            .map_err(|_| Error::Storage)?;
        let actual = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })
            .map_err(|_| Error::Storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| Error::Storage)?;
        let expected = [
            ("entry_id", "TEXT", 0, 1, 0),
            ("binding", "TEXT", 1, 0, 0),
            ("evidence", "TEXT", 0, 0, 0),
        ]
        .map(|(name, kind, nn, pk, hidden)| (name.into(), kind.into(), nn, pk, hidden));
        if actual != expected {
            return Err(Error::Storage);
        }
    }
    Ok(())
}

pub(crate) fn public_preflight(
    pathname: &Path,
    owner: &crate::economic::role_owner::RoleOwner,
) -> Result<(), Error> {
    let identity = owner.identity();
    crate::accounts::no_redirect(pathname).map_err(|_| Error::Storage)?;
    if !pathname.exists() {
        return Ok(());
    }
    path(pathname)?;
    let mut connection =
        Connection::open_with_flags(pathname, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| Error::Storage)?;
    let db = connection.transaction().map_err(|_| Error::Storage)?;
    schema(&db)?;
    if !crate::spending::is_full_approval_active() {
        crate::economic::stonedun::check_role_reservation(&db, owner).map_err(|cause| {
            if matches!(cause, crate::economic::Error::Pending) {
                Error::Pending
            } else {
                Error::Storage
            }
        })?;
        crate::economic::tower::sweep::check_spending_reservation(&db, identity).map_err(|cause| {
            if matches!(cause, crate::economic::Error::Pending) {
                Error::Pending
            } else {
                Error::Storage
            }
        })?;
    }
    let mut query = db
        .prepare("SELECT id FROM entries WHERE identity=?")
        .map_err(|_| Error::Storage)?;
    let ids = query
        .query_map([identity], |row| row.get::<_, String>(0))
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if ids.len() > 100_000 {
        return Err(Error::Storage);
    }
    for id in ids {
        let stored = row(&db, &id)?;
        if stored.id.is_empty()
            || stored.identity != identity
            || stored.reserved < 0
            || stored
                .spent
                .is_some_and(|spent| spent < 0 || spent > stored.reserved)
            || stored.income < 0
            || !CATEGORIES.contains(&stored.category.as_str())
            || !(18518..=47482).contains(&stored.day)
            || stored.created <= 0
            || stored.updated < stored.created
            || !["pending", "confirmed", "accounted", "cancelled"].contains(&stored.state.as_str())
            || matches!(stored.state.as_str(), "confirmed" | "accounted") && stored.spent.is_none()
        {
            return Err(Error::Storage);
        }
        if !crate::spending::is_full_approval_active()
            && (stored.state == "pending"
                || stored.state == "accounted"
                    && (stored.reserved > 50 || stored.category == "dispatch"))
        {
            return Err(Error::Pending);
        }
    }
    Ok(())
}

fn existing<T>(
    gate: &Gate,
    work: impl FnOnce(&Transaction<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    path(&gate.path)?;
    let mut db =
        Connection::open_with_flags(&gate.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| Error::Storage)?;
    db.busy_timeout(Duration::from_secs(5))
        .map_err(|_| Error::Storage)?;
    db.pragma_update(None, "synchronous", "FULL")
        .map_err(|_| Error::Storage)?;
    #[cfg(all(test, windows))]
    crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe::install_pending(&db)
        .map_err(|_| Error::Storage)?;
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| Error::Storage)?;
    path(&gate.path)?;
    schema(&transaction)?;
    let result = work(&transaction)?;
    transaction.commit().map_err(|_| Error::Storage)?;
    path(&gate.path)?;
    Ok(result)
}

/// The auxiliary row holds provenance/proof only, never another money balance.
pub(crate) struct LinkedDebit {
    debit: Debit,
    original: Row,
    binding: String,
    draft: Draft,
    terminal: Option<(Row, String)>,
}

// Reconciliation has no send authority. If a crash split the two database
// commits, only the exact original link and proof can finish the receipt.
impl Gate {
    pub(crate) fn settle_checked_refresh(&self, id:&str, day:i64, binding:&str, proof:&str) -> Result<(),Error> {
        existing(self, |db| {
            let original = row(db,id)?;
            let (link,saved):(String,Option<String>) = db.query_row(
                "SELECT binding,evidence FROM dispatch_debit_proofs_v1 WHERE entry_id=?",[id],
                |r| Ok((r.get(0)?,r.get(1)?))).map_err(|_|Error::Storage)?;
            if original.identity!=self.identity || original.day!=day || original.category!="dispatch"
                || original.reserved!=30 || original.income!=0 || link!=binding || proof.is_empty() {
                return Err(Error::Changed);
            }
            if original.state=="confirmed" && original.spent==Some(30) && saved.as_deref()==Some(proof) {
                return Ok(());
            }
            if original.state!="pending" || original.spent.is_some() || saved.is_some()
                || db.execute("UPDATE entries SET state='confirmed',spent=30,updated=max(updated,?) WHERE id=? AND state='pending' AND spent IS NULL",
                    params![chrono::Utc::now().timestamp(),id]).map_err(|_|Error::Storage)?!=1
                || db.execute("UPDATE dispatch_debit_proofs_v1 SET evidence=? WHERE entry_id=? AND binding=? AND evidence IS NULL",
                    params![proof,id,binding]).map_err(|_|Error::Storage)?!=1 {
                return Err(Error::Changed);
            }
            Ok(())
        })
    }
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfirmedDispatchDebit {
    row: Row,
    binding: String,
    evidence: String,
}
impl ConfirmedDispatchDebit {
    pub(crate) fn validate_action(&self, action: &serde_json::Value) -> Result<(), String> {
        let proof: serde_json::Value = serde_json::from_str(&self.evidence)
            .map_err(|_| "Original dispatch debit evidence is invalid")?;
        let native = &proof["native"];
        let diamonds = &native["diamonds"];
        if native["kind"] != "dispatch-original-actor-independent-resources"
            || &native["action"] != action
            || native["originalActorCustody"] != true
            || native["independentListCustody"] != true
            || diamonds["kind"] != "dispatch-original-diamond-history"
            || diamonds["observedDiamonds"] != 30
            || diamonds["goldBefore"]
                .as_u64()
                .zip(diamonds["goldAfter"].as_u64())
                .is_none_or(|(before, after)| before.checked_sub(30) != Some(after))
            || diamonds["redGoldUnchanged"] != true
            || native["energy"]["amount"] != 0
        {
            return Err("Original dispatch debit native action or amount changed".into());
        }
        Ok(())
    }
    pub(crate) fn validate(
        &self,
        id: &str,
        identity: &str,
        day: i64,
        binding: &str,
    ) -> Result<(), String> {
        if self.row.id != id
            || self.row.identity != identity
            || self.row.day != day
            || self.binding != binding
            || self.row.category != "dispatch"
            || self.row.reserved != 30
            || self.row.spent != Some(30)
            || self.row.income != 0
            || self.row.state != "confirmed"
            || self.row.created <= 0
            || self.row.updated < self.row.created
            || self.evidence.is_empty()
            || self.evidence.len() > 1024 * 1024
        {
            return Err("The exact original confirmed dispatch debit changed".into());
        }
        let proof: serde_json::Value = serde_json::from_str(&self.evidence)
            .map_err(|_| "Original dispatch debit evidence is invalid")?;
        if proof["kind"] != "dispatch-original-native-debit-v1"
            || proof["binding"] != binding
            || proof["receiptId"] != id
            || proof["receiptConfirmed"] != false
            || proof["grantsReplay"] != false
        {
            return Err("Original dispatch debit proof lost its receipt binding".into());
        }
        Ok(())
    }
}

impl Gate {
    pub(crate) fn reserve_original_dispatch(
        &self,
        id: &str,
        identity: &str,
        draft: &Draft,
        balance: u32,
        unlimited: bool,
        binding: String,
    ) -> Result<LinkedDebit, Error> {
        if self.identity != identity
            || draft.kind() != ActionKind::DiamondRefresh30
            || draft.configured_diamonds() != 30
            || draft.context().evidence()["identity"] != identity
            || draft
                .context()
                .assets()
                .data
                .as_ref()
                .and_then(|row| row["gold"].as_u64())
                != Some(u64::from(balance))
            || id.len() != 32
            || !id
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || binding.len() != 64
            || !binding.bytes().all(|c| c.is_ascii_hexdigit())
            || !self.path.is_absolute()
            || self.path.file_name().and_then(|name| name.to_str())
                != Some("diamond_spending.sqlite3")
        {
            return Err(Error::Changed);
        }
        let day = server_day(draft.context().native_time())?;
        let original = self.database(|db| {
            schema(db)?;
            self.reserve_in(
                db,
                id,
                "dispatch",
                30,
                i64::from(balance),
                day,
                Options {
                    unlimited,
                    full_approval: self.full_approval,
                    ..Options::default()
                },
            )?;
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS dispatch_debit_proofs_v1 (
                entry_id TEXT PRIMARY KEY, binding TEXT NOT NULL, evidence TEXT);",
            )
            .map_err(|_| Error::Storage)?;
            db.execute(
                "INSERT INTO dispatch_debit_proofs_v1 VALUES (?,?,NULL)",
                params![id, binding],
            )
            .map_err(|_| Error::Storage)?;
            schema(db)?;
            row(db, id)
        })?;
        let linked = LinkedDebit {
            debit: Debit {
                gate: self.clone(),
                id: id.into(),
                category: "dispatch".into(),
                amount: 30,
                day,
                attempted: false,
                finished: false,
            },
            original,
            binding,
            draft: draft.clone(),
            terminal: None,
        };
        linked.require_pending()?;
        Ok(linked)
    }
}

use rusqlite::OptionalExtension;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_execute::tests::Fixture;

    #[test]
    fn dispatch_unlimited_uses_the_original_ledger_but_skips_day_and_category_limits() {
        for unlimited in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let mut policy = Policy {
                day_limit: 0,
                ..Policy::default()
            };
            policy.categories.insert("dispatch".into(), 0);
            let gate = Gate::new(
                &folder.path().join("diamond_spending.sqlite3"),
                "account",
                "gjx",
                7,
                "ns_300",
                policy,
            )
            .unwrap();
            let fixture = Fixture::refresh(2);
            let draft = fixture.draft(0);
            let balance = draft.context().assets().data.as_ref().unwrap()["gold"]
                .as_u64()
                .unwrap() as u32;
            let result = gate.reserve_original_dispatch(
                &uuid::Uuid::new_v4().simple().to_string(),
                &gate.identity,
                &draft,
                balance,
                unlimited,
                "a".repeat(64),
            );
            if unlimited {
                result.unwrap().require_pending().unwrap();
            } else {
                assert!(matches!(result, Err(Error::Limit)));
            }
        }
    }

    #[test]
    fn dispatch_unlimited_still_preserves_the_saved_minimum_diamond_balance() {
        let folder = tempfile::tempdir().unwrap();
        let fixture = Fixture::refresh(2);
        let draft = fixture.draft(0);
        let balance = draft.context().assets().data.as_ref().unwrap()["gold"]
            .as_u64()
            .unwrap() as u32;
        let policy = Policy {
            reserve: u64::from(balance),
            ..Policy::default()
        };
        let gate = Gate::new(
            &folder.path().join("diamond_spending.sqlite3"),
            "account",
            "gjx",
            7,
            "ns_300",
            policy,
        )
        .unwrap();
        assert!(matches!(
            gate.reserve_original_dispatch(
                &uuid::Uuid::new_v4().simple().to_string(),
                &gate.identity,
                &draft,
                balance,
                true,
                "b".repeat(64),
            ),
            Err(Error::Reserve)
        ));
    }

    #[test]
    fn dispatch_pending_blocks_reopened_gate_next_day_and_dropping_does_not_cancel() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("diamond_spending.sqlite3");
        let gate = Gate::new(&path, "account", "gjx", 7, "ns_300", Policy::default()).unwrap();
        let fixture = Fixture::refresh(2);
        let draft = fixture.draft(0);
        let balance = draft.context().assets().data.as_ref().unwrap()["gold"]
            .as_u64()
            .unwrap() as u32;
        let linked = gate
            .reserve_original_dispatch(
                &uuid::Uuid::new_v4().simple().to_string(),
                &gate.identity,
                &draft,
                balance,
                true,
                "c".repeat(64),
            )
            .unwrap();
        drop(linked);
        let next = Gate::new(&path, "account", "gjx", 7, "ns_300", Policy::default()).unwrap();
        assert!(matches!(
            next.begin(
                "tower",
                20,
                5000,
                draft.context().native_time() + 86400,
                Options::default()
            ),
            Err(Error::Pending)
        ));
    }

    #[test]
    fn dispatch_balance_substitution_is_rejected_before_creating_the_ledger() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("diamond_spending.sqlite3");
        let gate = Gate::new(&path, "account", "gjx", 7, "ns_300", Policy::default()).unwrap();
        let draft = Fixture::refresh(2).draft(0);
        assert!(matches!(
            gate.reserve_original_dispatch(
                &uuid::Uuid::new_v4().simple().to_string(),
                &gate.identity,
                &draft,
                99999,
                true,
                "d".repeat(64),
            ),
            Err(Error::Changed)
        ));
        assert!(!path.exists());
    }
}

impl LinkedDebit {
    pub(crate) fn confirmed_original(&self) -> Result<ConfirmedDispatchDebit, Error> {
        let (row, evidence) = self.terminal.as_ref().ok_or(Error::Changed)?;
        if !self.debit.finished || row.state != "confirmed" || row.spent != Some(30) {
            return Err(Error::Changed);
        }
        existing(&self.debit.gate, |db| {
            self.require_in(db, row, Some(evidence))
        })?;
        Ok(ConfirmedDispatchDebit {
            row: row.clone(),
            binding: self.binding.clone(),
            evidence: evidence.clone(),
        })
    }
    fn require_in(
        &self,
        db: &Transaction<'_>,
        expected: &Row,
        evidence: Option<&str>,
    ) -> Result<(), Error> {
        if row(db, &self.debit.id)? != *expected {
            return Err(Error::Changed);
        }
        let link: (String, Option<String>) = db
            .query_row(
                "SELECT binding,evidence FROM dispatch_debit_proofs_v1 WHERE entry_id=?",
                [&self.debit.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| Error::Storage)?;
        if link != (self.binding.clone(), evidence.map(str::to_owned)) {
            return Err(Error::Changed);
        }
        Ok(())
    }
    pub(crate) fn require_pending(&self) -> Result<(), Error> {
        if self.debit.finished {
            return Err(Error::Changed);
        }
        existing(&self.debit.gate, |db| {
            self.require_in(db, &self.original, None)
        })
    }
    pub(crate) fn confirm_native(
        &mut self,
        transition: &ListTransition,
        diamonds: &DispatchDiamonds,
        receipt_binding: &str,
        proof: &serde_json::Value,
    ) -> Result<(), Error> {
        if self.debit.finished
            || !transition.belongs_to(&self.draft)
            || !diamonds.belongs_to(transition)
            || diamonds.amount() != 30
            || receipt_binding != self.binding
        {
            return Err(Error::Changed);
        }
        let evidence = serde_json::to_string(proof).map_err(|_| Error::Storage)?;
        self.finish("confirmed", Some(30), &evidence)
    }
    pub(crate) fn cancel_original_unsent(
        &mut self,
        receipt_binding: &str,
        evidence: &str,
    ) -> Result<(), Error> {
        if self.debit.finished || self.debit.attempted || receipt_binding != self.binding {
            return Err(Error::Changed);
        }
        self.finish("cancelled", None, evidence)
    }
    fn finish(&mut self, state: &str, spent: Option<i64>, evidence: &str) -> Result<(), Error> {
        if evidence.is_empty() || evidence.len() > 1024 * 1024 {
            return Err(Error::Changed);
        }
        let confirmed = existing(&self.debit.gate, |db| {
            self.require_in(db, &self.original, None)?;
            let mut expected = self.original.clone();
            expected.state = state.into();
            expected.spent = spent;
            expected.updated = expected.updated.max(chrono::Utc::now().timestamp());
            if db
                .execute(
                    "UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=?
                 AND day=? AND category='dispatch' AND reserved=30
                 AND spent IS NULL AND income=0 AND state='pending' AND created=? AND updated=?",
                    params![
                        state,
                        spent,
                        expected.updated,
                        self.debit.id,
                        self.debit.gate.identity,
                        self.debit.day,
                        self.original.created,
                        self.original.updated
                    ],
                )
                .map_err(|_| Error::Storage)?
                != 1
            {
                return Err(Error::Changed);
            }
            if db
                .execute(
                    "UPDATE dispatch_debit_proofs_v1 SET evidence=?
                 WHERE entry_id=? AND binding=? AND evidence IS NULL",
                    params![evidence, self.debit.id, self.binding],
                )
                .map_err(|_| Error::Storage)?
                != 1
            {
                return Err(Error::Changed);
            }
            self.require_in(db, &expected, Some(evidence))?;
            Ok(expected)
        })?;
        self.terminal = Some((confirmed, evidence.into()));
        self.debit.finished = true;
        Ok(())
    }
}
