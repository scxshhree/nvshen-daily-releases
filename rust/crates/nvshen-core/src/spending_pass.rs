//! Same-transaction category-pass operations. Attach as spending::battlepass.
use super::*;
use crate::pass_receipt_model::{Progress, StoredTarget};

impl Gate {
    pub(crate) fn pass_policy_value(&self) -> Result<serde_json::Value, Error> {
        serde_json::to_value(&self.policy).map_err(|_| Error::Storage)
    }

    fn pass_binding(&self, path: &Path, target: &StoredTarget) -> Result<(), Error> {
        if self.path != path
            || self.identity != target.identity
            || target.recipe.cost == 0
            || target.policy.as_ref() != Some(&self.pass_policy_value()?)
        {
            return Err(Error::Changed);
        }
        target.validate().map_err(|_| Error::Changed)
    }

    pub(crate) fn reserve_pass_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        id: &str,
        target: &StoredTarget,
    ) -> Result<(), Error> {
        self.pass_binding(path, target)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
            id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,
            category TEXT NOT NULL,reserved INTEGER NOT NULL,
            spent INTEGER,income INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL);",
        )
        .map_err(|_| Error::Storage)?;
        let balance = i64::try_from(target.before.total().map_err(|_| Error::InvalidAmount)?)
            .map_err(|_| Error::InvalidAmount)?;
        // Called before insertion of this NEW pass owner; no pending-owner exemption is needed.
        self.reserve_in(
            db,
            id,
            "pass",
            i64::from(target.recipe.cost),
            balance,
            target.day,
            self.options(),
        )
    }

    pub(crate) fn check_pass_entry_in(
        &self,
        db: &Connection,
        path: &Path,
        id: &str,
        target: &StoredTarget,
        state: &str,
        income: u64,
    ) -> Result<(), Error> {
        self.pass_binding(path, target)?;
        let income = i64::try_from(income).map_err(|_| Error::InvalidAmount)?;
        let row: (String, i64, String, i64, Option<i64>, i64, String) = db
            .query_row(
                "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",
                [id],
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
            .map_err(|_| Error::Storage)?;
        let spent = match state {
            "pending" | "cancelled" => None,
            "confirmed" | "accounted" => Some(i64::from(target.recipe.cost)),
            _ => return Err(Error::Changed),
        };
        if row
            != (
                target.identity.clone(),
                target.day,
                "pass".into(),
                i64::from(target.recipe.cost),
                spent,
                income,
                state.into(),
            )
        {
            return Err(Error::Changed);
        }
        Ok(())
    }

    pub(crate) fn confirm_pass_debit_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        id: &str,
        target: &StoredTarget,
        progress: &Progress,
    ) -> Result<(), Error> {
        progress.validate(target).map_err(|_| Error::Changed)?;
        if progress.debit().is_none() || !progress.pending() || progress.terminal.is_some() {
            return Err(Error::Changed);
        }
        self.check_pass_entry_in(db, path, id, target, "pending", 0)?;
        if db
            .execute(
                "UPDATE entries SET state='confirmed',spent=?,updated=?
             WHERE id=? AND identity=? AND day=? AND category='pass'
             AND reserved=? AND state='pending' AND spent IS NULL AND income=0",
                params![
                    target.recipe.cost,
                    chrono::Utc::now().timestamp(),
                    id,
                    target.identity,
                    target.day,
                    target.recipe.cost
                ],
            )
            .map_err(|_| Error::Storage)?
            != 1
        {
            return Err(Error::Changed);
        }
        self.check_pass_entry_in(db, path, id, target, "confirmed", 0)
    }

    pub(crate) fn record_pass_refund_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        id: &str,
        target: &StoredTarget,
        progress: &Progress,
    ) -> Result<(), Error> {
        progress.validate(target).map_err(|_| Error::Changed)?;
        if progress.state() != "confirmed" || progress.debit().is_none() {
            return Err(Error::Changed);
        }
        self.check_pass_entry_in(db, path, id, target, "confirmed", 0)?;
        let income = i64::try_from(progress.income(target)).map_err(|_| Error::InvalidAmount)?;
        if db
            .execute(
                "UPDATE entries SET income=?,updated=? WHERE id=? AND identity=? AND day=?
             AND category='pass' AND reserved=? AND spent=? AND state='confirmed' AND income=0",
                params![
                    income,
                    chrono::Utc::now().timestamp(),
                    id,
                    target.identity,
                    target.day,
                    target.recipe.cost,
                    target.recipe.cost
                ],
            )
            .map_err(|_| Error::Storage)?
            != 1
        {
            return Err(Error::Changed);
        }
        self.check_pass_entry_in(db, path, id, target, "confirmed", income as u64)
    }

    pub(crate) fn cancel_pass_unsent_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        id: &str,
        target: &StoredTarget,
        progress: &Progress,
    ) -> Result<(), Error> {
        progress.validate(target).map_err(|_| Error::Changed)?;
        if progress.state() != "not_sent" {
            return Err(Error::Changed);
        }
        self.check_pass_entry_in(db, path, id, target, "pending", 0)?;
        if db
            .execute(
                "UPDATE entries SET state='cancelled',updated=? WHERE id=? AND identity=?
             AND day=? AND category='pass' AND reserved=? AND spent IS NULL AND income=0
             AND state='pending'",
                params![
                    chrono::Utc::now().timestamp(),
                    id,
                    target.identity,
                    target.day,
                    target.recipe.cost
                ],
            )
            .map_err(|_| Error::Storage)?
            != 1
        {
            return Err(Error::Changed);
        }
        self.check_pass_entry_in(db, path, id, target, "cancelled", 0)
    }
}
