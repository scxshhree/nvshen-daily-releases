//! Sealed box receipts in the original free Journal, not a second database.
use super::*;
#[cfg(test)]
use crate::free_rewards::guildwar_box::native::{Settlement, Target};

#[cfg(test)]
pub(crate) struct GuildBoxPermit {
    journal: Journal,
    id: String,
    identity: String,
    target: Target,
    day: i64,
    prepared: bool,
    handed: bool,
    finished: bool,
}

fn schema(db: &Transaction<'_>) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS guildwar_box_receipts (
        id TEXT PRIMARY KEY, identity TEXT NOT NULL, cycle TEXT NOT NULL,
        state TEXT NOT NULL, target_json TEXT NOT NULL, after_json TEXT,
        day INTEGER NOT NULL, created INTEGER NOT NULL, updated INTEGER NOT NULL);",
    )
    .map_err(|_| error())?;
    let mut stmt = db
        .prepare("PRAGMA table_info(guildwar_box_receipts)")
        .map_err(|_| error())?;
    let columns = stmt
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
    let expected = [
        ("id", "TEXT", 0, 1),
        ("identity", "TEXT", 1, 0),
        ("cycle", "TEXT", 1, 0),
        ("state", "TEXT", 1, 0),
        ("target_json", "TEXT", 1, 0),
        ("after_json", "TEXT", 0, 0),
        ("day", "INTEGER", 1, 0),
        ("created", "INTEGER", 1, 0),
        ("updated", "INTEGER", 1, 0),
    ]
    .into_iter()
    .map(|(name, kind, not_null, key)| (name.to_string(), kind.to_string(), not_null, key))
    .collect::<Vec<_>>();
    if columns != expected {
        return Err("Original guild box receipt schema changed".into());
    }
    Ok(())
}

fn check(db: &Transaction<'_>, identity: &str, live: Option<&str>) -> Result<(), String> {
    check_mode(db,identity,live,false)
}
fn check_mode(db: &Transaction<'_>, identity: &str, live: Option<&str>,allow_pending:bool) -> Result<(),String>{
    if !allow_pending{Journal::check(db, identity, "guildwar")?;}
    schema(db)?;
    let mut stmt = db.prepare("SELECT cycle,state,target_json,after_json,day,id FROM guildwar_box_receipts WHERE identity=?")
        .map_err(|_|error())?;
    let mut rows = stmt.query([identity]).map_err(|_| error())?;
    while let Some(row) = rows.next().map_err(|_| error())? {
        let cycle: String = row.get(0).map_err(|_| error())?;
        let state: String = row.get(1).map_err(|_| error())?;
        let target: String = row.get(2).map_err(|_| error())?;
        let after: Option<String> = row.get(3).map_err(|_| error())?;
        let day: i64 = row.get(4).map_err(|_| error())?;
        let id: String = row.get(5).map_err(|_| error())?;
        let before: Value = serde_json::from_str(&target).map_err(|_| error())?;
        proof(&before)?;
        if cycle.is_empty()
            || before["cycle"].as_str() != Some(cycle.as_str())
            || !(18518..=47482).contains(&day)
            || !["reserved", "attempted", "confirmed", "not_sent"].contains(&state.as_str())
            || ["reserved", "attempted"].contains(&state.as_str()) != after.is_none()
        {
            return Err(error());
        }
        if let Some(after) = after {
            proof(&serde_json::from_str::<Value>(&after).map_err(|_| error())?)?;
        }
        if !allow_pending && ["reserved", "attempted"].contains(&state.as_str()) && live != Some(id.as_str()) {
            return Err("A guild box claim remains unknown; no slot/alias/day retry".into());
        }
    }
    Ok(())
}

#[cfg(test)]
impl Journal {
    pub(crate) fn check_guildwar_box_journal(
        &self,
        admission: &crate::economic_callers::guildwar_box::GuildBoxAdmission,
    ) -> Result<(), String> {
        if self.path != admission.journal_path() {
            return Err("Guild box must retain the original free-reward Journal".into());
        }
        Ok(())
    }
    pub(crate) fn guildwar_box_clear(&self, identity: &str) -> Result<(), String> {
        if !identity_valid(identity) {
            return Err(error());
        }
        self.database(|db| check(db, identity, None))
    }
    pub(crate) fn reserve_guildwar_box(
        &self,
        target: Target,
        now: i64,
    ) -> Result<GuildBoxPermit, String> {
        self.check_guildwar_box_journal(target.admission())?;
        let identity = target.admission().identity().to_string();
        if !identity_valid(&identity) {
            return Err(error());
        }
        target.admission().recheck()?;
        let cycle = target.cycle();
        let before = proof(&target.evidence())?;
        let day = crate::spending::server_day(now).map_err(|error| error.to_string())?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.database(|db| {
            check(db,&identity,None)?;
            let confirmed:i64 = db.query_row(
                "SELECT COUNT(*) FROM guildwar_box_receipts WHERE identity=? AND cycle=? AND state='confirmed'",
                params![identity,cycle],|row|row.get(0)).map_err(|_|error())?;
            if confirmed != 0 { return Err("Original guild box window already settled".into()); }
            let at = chrono::Utc::now().timestamp();
            db.execute("INSERT INTO guildwar_box_receipts VALUES (?,?,?,'reserved',?,NULL,?,?,?)",
                params![id,identity,cycle,before,day,at,at]).map_err(|_|error())?;
            Ok(())
        })?;
        Ok(GuildBoxPermit {
            journal: self.clone(),
            id,
            identity,
            target,
            day,
            prepared: false,
            handed: false,
            finished: false,
        })
    }
}

#[cfg(test)]
impl GuildBoxPermit {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    fn transition(&mut self, from: &str, to: &str, after: Option<Value>) -> Result<(), String> {
        if self.finished {
            return Err(error());
        }
        let before = proof(&self.target.evidence())?;
        let evidence = after.as_ref().map(proof).transpose()?;
        self.journal.database(|db| {
            schema(db)?;
            let count = db
                .execute(
                    "UPDATE guildwar_box_receipts SET state=?,after_json=?,updated=?
                WHERE id=? AND identity=? AND cycle=? AND target_json=? AND day=? AND state=?",
                    params![
                        to,
                        evidence,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.identity,
                        self.target.cycle(),
                        before,
                        self.day,
                        from
                    ],
                )
                .map_err(|_| error())?;
            if count != 1 {
                return Err("Original guild box receipt changed".into());
            }
            Ok(())
        })?;
        self.finished = to != "attempted";
        Ok(())
    }
    pub(crate) fn prepare(&mut self, now: i64) -> Result<(), String> {
        if self.prepared || crate::spending::server_day(now).ok() != Some(self.day) {
            return Err(error());
        }
        self.transition("reserved", "attempted", None)?;
        self.prepared = true;
        Ok(())
    }
    pub(crate) fn recheck_attempted(&self) -> Result<(), String> {
        if !self.prepared || self.handed || self.finished {
            return Err(error());
        }
        let before = proof(&self.target.evidence())?;
        self.journal.database(|db|{
            check(db,&self.identity,Some(&self.id))?;
            let row:(String,String,String,Option<String>,i64)=db.query_row(
                "SELECT cycle,state,target_json,after_json,day FROM guildwar_box_receipts WHERE id=? AND identity=?",
                params![self.id,self.identity],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)))
                .map_err(|_|error())?;
            if row!=(self.target.cycle(),"attempted".into(),before,None,self.day){return Err(error());}
            Ok(())
        })
    }
    pub(crate) fn unsent(&mut self) -> Result<(), String> {
        if self.handed {
            return Err("Cannot erase a possibly sent guild box claim".into());
        }
        self.transition(
            if self.prepared {
                "attempted"
            } else {
                "reserved"
            },
            "not_sent",
            Some(json!({"notSent":true,"reason":"same-live-owner-before-wire"})),
        )
    }
    pub(crate) fn handoff(&mut self, target: &Target, now: i64) -> Result<(), String> {
        if !self.prepared
            || self.handed
            || self.finished
            || !self.target.same(target)
            || crate::spending::server_day(now).ok() != Some(self.day)
        {
            return Err("Original guild box permit cannot be handed off".into());
        }
        self.handed = true;
        Ok(())
    }
    pub(crate) fn settle(&mut self, settled: &Settlement) -> Result<(), String> {
        if !self.handed || !self.target.same(settled.target()) {
            return Err(error());
        }
        self.transition("attempted", "confirmed", Some(settled.evidence().clone()))?;
        self.journal.database(|db| {
            let actual: (String, String) = db
                .query_row(
                    "SELECT state,after_json FROM guildwar_box_receipts WHERE id=? AND identity=?",
                    params![self.id, self.identity],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| error())?;
            if actual != ("confirmed".into(), proof(settled.evidence())?) {
                return Err(error());
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "guildwar_box_tests.rs"]
mod tests;

pub(super) fn validate_transfer(db:&Transaction<'_>)->Result<(),String>{let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildwar_box_receipts')",[],|r|r.get(0)).map_err(|_|error())?;if !exists{return Ok(());}let mut s=db.prepare("SELECT DISTINCT identity FROM guildwar_box_receipts").map_err(|_|error())?;let ids=s.query_map([],|r|r.get::<_,String>(0)).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;if ids.len()>100000{return Err(error());}for id in ids{if !identity_valid(&id){return Err(error());}check_mode(db,&id,None,true)?;}Ok(())}
