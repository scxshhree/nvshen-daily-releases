use super::*;

#[derive(Clone, Copy)]
pub(crate) enum QuickFinish {
    Confirmed,
    NotSent,
    AccountedUnknown,
}

impl Gate {
    pub(crate) fn reserve_quickbattle_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        identity: &str,
        id: &str,
        balance: u32,
        timestamp: i64,
    ) -> Result<(), Error> {
        if self.path != path || self.identity != identity {
            return Err(Error::Changed);
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
            id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
            category TEXT NOT NULL, reserved INTEGER NOT NULL,
            spent INTEGER, income INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL, created INTEGER NOT NULL, updated INTEGER NOT NULL);",
        )
        .map_err(|_| Error::Storage)?;
        self.reserve_in(
            db,
            id,
            "quickbattle",
            50,
            i64::from(balance),
            server_day(timestamp)?,
            self.options(),
        )
    }

    pub(crate) fn check_quickbattle_in(
        &self,
        db: &Connection,
        path: &Path,
        identity: &str,
        id: &str,
        day: i64,
        state: &str,
    ) -> Result<(), Error> {
        if self.path != path || self.identity != identity {
            return Err(Error::Changed);
        }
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
        let spent = if ["confirmed", "accounted"].contains(&state) {
            Some(50)
        } else {
            None
        };
        if row
            != (
                identity.into(),
                day,
                "quickbattle".into(),
                50,
                spent,
                0,
                state.into(),
            )
        {
            return Err(Error::Changed);
        }
        Ok(())
    }

    pub(crate) fn finish_quickbattle_in(
        &self,
        db: &Transaction<'_>,
        path: &Path,
        identity: &str,
        id: &str,
        day: i64,
        finish: QuickFinish,
    ) -> Result<(), Error> {
        self.check_quickbattle_in(db, path, identity, id, day, "pending")?;
        let (state, spent) = match finish {
            QuickFinish::Confirmed => ("confirmed", Some(50i64)),
            QuickFinish::NotSent => ("cancelled", None),
            QuickFinish::AccountedUnknown => ("accounted", Some(50)),
        };
        if matches!(finish, QuickFinish::AccountedUnknown) {
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS resolution_audit (
                entry_id TEXT PRIMARY KEY, identity TEXT NOT NULL,
                original_state TEXT NOT NULL,resolution TEXT NOT NULL,
                reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);",
            )
            .map_err(|_| Error::Storage)?;
            db.execute("INSERT INTO resolution_audit VALUES (?,?,?,?,?,?,?)",
                params![id,identity,"pending","accounted",50,
                    "Quick-battle unknown debit accounted at authorized maximum; task receipt remains unresolved",
                    chrono::Utc::now().timestamp()]).map_err(|_| Error::Storage)?;
        }
        if db
            .execute(
                "UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=?
             AND state='pending' AND category='quickbattle' AND reserved=50
             AND spent IS NULL AND income=0",
                params![state, spent, chrono::Utc::now().timestamp(), id, identity],
            )
            .map_err(|_| Error::Storage)?
            != 1
        {
            return Err(Error::Changed);
        }
        self.check_quickbattle_in(db, path, identity, id, day, state)
    }
}
