use super::*;
use crate::free_rewards::hotel_date::native::{Confirmation, Settlement, Step, Target};
use rusqlite::OptionalExtension;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepState {
    Reserved,
    Prepared,
    Handed,
}
#[derive(Clone)]
struct DateScope {
    identities: BTreeSet<String>,
    role: Option<(u32, String)>,
}
struct OriginalDate {
    identity: String,
    scope: DateScope,
    id: String,
    run: (String, i64, String, String, String, Option<String>),
    index: i64,
    step: Option<(String, String, Option<String>)>,
}
impl OriginalDate {
    fn check(&self, db: &Transaction<'_>) -> Result<(), String> {
        self.scope.check(db, Some(&self.id), false, None)?;
        let row:(String,i64,String,String,String,Option<String>)=db.query_row(
            "SELECT cycle,day,state,target_json,prefix_json,after_json FROM hotel_date_runs WHERE id=? AND identity=?",
            params![self.id,self.identity],
            |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?))).map_err(|_|error())?;
        if row != self.run {
            return Err("Original date run/prefix changed".into());
        }
        let step:Option<(String,String,Option<String>)>=db.query_row(
            "SELECT state,before_json,after_json FROM hotel_date_steps WHERE run_id=? AND idx=?",
            params![self.id,self.index],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))
            .optional().map_err(|_|error())?;
        if step != self.step {
            return Err("Original date step receipt changed".into());
        }
        Ok(())
    }
}
#[cfg(test)]
type FinalDateDurableBoundary = Box<dyn FnMut(&Target) -> Result<(), String>>;
#[cfg(test)]
std::thread_local! {
    static FINAL_DATE_DURABLE_BOUNDARY:std::cell::RefCell<Option<FinalDateDurableBoundary>>=
        const{std::cell::RefCell::new(None)};
}
#[cfg(test)]
pub(crate) fn set_final_date_durable_boundary(boundary: Option<FinalDateDurableBoundary>) {
    FINAL_DATE_DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
}
#[cfg(test)]
fn final_date_durable_boundary(target: &Target) -> Result<(), String> {
    FINAL_DATE_DURABLE_BOUNDARY.with(|slot| {
        slot.borrow_mut()
            .as_mut()
            .map_or(Ok(()), |boundary| boundary(target))
    })
}
pub(crate) struct DatePermit {
    journal: Journal,
    scope: DateScope,
    id: String,
    target: Target,
    day: i64,
    state: &'static str,
    prefix: Vec<Value>,
    step: Option<StepState>,
    retry: Option<(String, String)>,
    ended: bool,
    waits: Vec<Value>,
}
pub(crate) struct DateReserveFailure {
    pub(crate) reason: String,
    pub(crate) wait_evidence: Option<Value>,
}
impl From<String> for DateReserveFailure {
    fn from(reason: String) -> Self {
        Self {
            reason,
            wait_evidence: None,
        }
    }
}
fn shape(
    db: &Transaction<'_>,
    table: &str,
    expected: &[(&str, &str, i64, i64)],
) -> Result<(), String> {
    let sql = match table {
        "hotel_date_runs" => "PRAGMA table_info(hotel_date_runs)",
        "hotel_date_steps" => "PRAGMA table_info(hotel_date_steps)",
        _ => return Err(error()),
    };
    let mut statement = db.prepare(sql).map_err(|_| error())?;
    let actual = statement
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
    let expected = expected
        .iter()
        .map(|(name, kind, nullable, key)| (name.to_string(), kind.to_string(), *nullable, *key))
        .collect::<Vec<_>>();
    if actual != expected {
        return Err("Original hotel-date receipt schema changed".into());
    }
    Ok(())
}
fn schema(db: &Transaction<'_>) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS hotel_date_runs (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,cycle TEXT NOT NULL,day INTEGER NOT NULL,
        state TEXT NOT NULL,target_json TEXT NOT NULL,prefix_json TEXT NOT NULL,after_json TEXT,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS hotel_date_steps (
        run_id TEXT NOT NULL,idx INTEGER NOT NULL,state TEXT NOT NULL,before_json TEXT NOT NULL,
        after_json TEXT,created INTEGER NOT NULL,updated INTEGER NOT NULL,PRIMARY KEY(run_id,idx));")
        .map_err(|_|error())?;
    shape(
        db,
        "hotel_date_runs",
        &[
            ("id", "TEXT", 0, 1),
            ("identity", "TEXT", 1, 0),
            ("cycle", "TEXT", 1, 0),
            ("day", "INTEGER", 1, 0),
            ("state", "TEXT", 1, 0),
            ("target_json", "TEXT", 1, 0),
            ("prefix_json", "TEXT", 1, 0),
            ("after_json", "TEXT", 0, 0),
            ("created", "INTEGER", 1, 0),
            ("updated", "INTEGER", 1, 0),
        ],
    )?;
    shape(
        db,
        "hotel_date_steps",
        &[
            ("run_id", "TEXT", 1, 1),
            ("idx", "INTEGER", 1, 2),
            ("state", "TEXT", 1, 0),
            ("before_json", "TEXT", 1, 0),
            ("after_json", "TEXT", 0, 0),
            ("created", "INTEGER", 1, 0),
            ("updated", "INTEGER", 1, 0),
        ],
    )
}
impl DateScope {
    fn check(
        &self,
        db: &Transaction<'_>,
        live: Option<&str>,
        allow_pending: bool,
        reserve_cycle: Option<&str>,
    ) -> Result<(), String> {
        if !allow_pending {
            for identity in &self.identities {
                Journal::check(db, identity, "date")?;
            }
        }
        schema(db)?;
        let orphan: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM hotel_date_steps s
        LEFT JOIN hotel_date_runs r ON r.id=s.run_id WHERE r.id IS NULL",
                [],
                |row| row.get(0),
            )
            .map_err(|_| error())?;
        if orphan != 0 {
            return Err(error());
        }
        let mut statement = db
            .prepare(
                "SELECT id,cycle,day,state,target_json,prefix_json,after_json
        FROM hotel_date_runs
        WHERE identity IN (SELECT value FROM json_each(?1))
           OR CASE WHEN json_valid(target_json) THEN
                  json_extract(target_json, '$.role.rid') = ?2
              AND json_extract(target_json, '$.role.server') = ?3
              ELSE 0 END",
            )
            .map_err(|_| error())?;
        let identities = serde_json::to_string(&self.identities).map_err(|_| error())?;
        let role = self
            .role
            .as_ref()
            .map(|(rid, server)| (*rid, server.as_str()));
        let mut rows = statement
            .query(params![
                identities,
                role.map(|(rid, _)| rid),
                role.map(|(_, server)| server)
            ])
            .map_err(|_| error())?;
        while let Some(row) = rows.next().map_err(|_| error())? {
            let id: String = row.get(0).map_err(|_| error())?;
            let cycle: String = row.get(1).map_err(|_| error())?;
            let day: i64 = row.get(2).map_err(|_| error())?;
            let state: String = row.get(3).map_err(|_| error())?;
            let target: String = row.get(4).map_err(|_| error())?;
            let prefix: String = row.get(5).map_err(|_| error())?;
            let after: Option<String> = row.get(6).map_err(|_| error())?;
            let before: Value = serde_json::from_str(&target).map_err(|_| error())?;
            proof(&before)?;
            // Older receipts have no role field and remain scoped to retained aliases.
            if let Some(recorded) = before.get("role") {
                let rid = recorded["rid"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .filter(|rid| *rid != 0)
                    .ok_or_else(error)?;
                let server = recorded["server"]
                    .as_str()
                    .filter(|value| crate::login::directory::valid_server_id(value))
                    .ok_or_else(error)?;
                if role.is_some_and(|expected| expected != (rid, server)) {
                    return Err("Original date receipt belongs to another role".into());
                }
            }
            let prefix: Vec<Value> = serde_json::from_str(&prefix).map_err(|_| error())?;
            if id.is_empty()
                || cycle.is_empty()
                || before["cycle"].as_str() != Some(cycle.as_str())
                || !(18518..=47482).contains(&day)
                || prefix.len() > 256
                || !["reserved", "attempted", "confirmed", "not_sent"].contains(&state.as_str())
                || ["reserved", "attempted"].contains(&state.as_str()) != after.is_none()
            {
                return Err(error());
            }
            for value in &prefix {
                proof(value)?;
            }
            if let Some(raw) = after {
                proof(&serde_json::from_str::<Value>(&raw).map_err(|_| error())?)?;
            }
            let mut steps=db.prepare("SELECT idx,state,before_json,after_json FROM hotel_date_steps WHERE run_id=? ORDER BY idx")
            .map_err(|_|error())?;
            let mut steps = steps.query([&id]).map_err(|_| error())?;
            let mut count = 0usize;
            while let Some(step) = steps.next().map_err(|_| error())? {
                let index: i64 = step.get(0).map_err(|_| error())?;
                let state: String = step.get(1).map_err(|_| error())?;
                let before: String = step.get(2).map_err(|_| error())?;
                let after: Option<String> = step.get(3).map_err(|_| error())?;
                if index != count as i64
                    || count > prefix.len()
                    || !["reserved", "attempted", "confirmed", "not_sent"].contains(&state.as_str())
                    || ["reserved", "attempted"].contains(&state.as_str()) != after.is_none()
                    || count < prefix.len() && state != "confirmed"
                    || count == prefix.len() && state == "confirmed"
                {
                    return Err(error());
                }
                proof(&serde_json::from_str::<Value>(&before).map_err(|_| error())?)?;
                if let Some(after) = after {
                    let parsed: Value = serde_json::from_str(&after).map_err(|_| error())?;
                    proof(&parsed)?;
                    if count < prefix.len() && parsed != prefix[count] {
                        return Err(error());
                    }
                }
                count += 1;
            }
            if count < prefix.len() {
                return Err(error());
            }
            if !allow_pending
                && ["reserved", "attempted"].contains(&state.as_str())
                && live != Some(id.as_str())
            {
                return Err(
                    "Original date run is unresolved; no replay across day/options/aliases".into(),
                );
            }
            if state == "confirmed" && reserve_cycle == Some(cycle.as_str()) {
                return Err("Original date quota cycle already settled".into());
            }
        }
        Ok(())
    }
}
fn target_proof(target: &Target) -> Result<String, String> {
    let mut value = target.evidence();
    let (rid, server) = target.admission().role_key();
    value["role"] = json!({"rid":rid,"server":server});
    proof(&value)
}
impl Journal {
    fn hotel_date_scope(
        &self,
        identity: &str,
        role: Option<(u32, &str)>,
    ) -> Result<DateScope, String> {
        if !identity_valid(identity)
            || role.is_some_and(|(rid, server)| {
                rid == 0 || !crate::login::directory::valid_server_id(server)
            })
        {
            return Err(error());
        }
        let mut identities = BTreeSet::from([identity.to_owned()]);
        if let Some(aliases) = &self.role_aliases {
            aliases.current()?;
            if role.is_some_and(|expected| aliases.receipt_role().ok() != Some(expected))
                || !aliases.identities()?.contains(identity)
            {
                return Err("Hotel date does not belong to the original receipt role".into());
            }
            identities.extend(aliases.identities()?.iter().cloned());
        }
        Ok(DateScope {
            identities,
            role: role.map(|(rid, server)| (rid, server.to_owned())),
        })
    }
    pub(crate) fn hotel_date_public_preflight(
        &self,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<(), String> {
        let scope = self.hotel_date_scope(identity, Some((rid, server)))?;
        crate::accounts::no_redirect(&self.path).map_err(|_| error())?;
        if !self.path.exists() {
            return Ok(());
        }
        self.database(|db| {
            scope.check(
                db,
                None,
                crate::spending::is_full_approval_active(),
                None,
            )
        })
    }
    pub(crate) fn hotel_date_path(
        &self,
        admission: &crate::economic_callers::hotel_date::DateAdmission,
    ) -> Result<(), String> {
        if self.path != admission.journal_path() {
            return Err("Hotel dating must use the SAME original Journal".into());
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn hotel_date_clear(&self, identity: &str) -> Result<(), String> {
        let scope = self.hotel_date_scope(identity, None)?;
        self.database(|db| scope.check(db, None, false, None))
    }
    pub(crate) fn hotel_date_admitted_clear(
        &self,
        admission: &crate::economic_callers::hotel_date::DateAdmission,
    ) -> Result<(), String> {
        self.hotel_date_path(admission)?;
        let scope = self.hotel_date_scope(admission.identity(), Some(admission.role_key()))?;
        self.database(|db| scope.check(db, None, false, None))
    }
    pub(crate) fn hotel_date_can_observe(&self,admission:&crate::economic_callers::hotel_date::DateAdmission)->Result<(),String>{
        let Some(step)=admission.daily_step() else {return self.hotel_date_admitted_clear(admission)};
        let scope=self.hotel_date_scope(admission.identity(),Some(admission.role_key()))?;
        let day=step.day()?;
        self.database(|db|{
            schema(db)?;
            let id:Option<String>=db.query_row("SELECT r.id FROM hotel_date_runs r
                WHERE r.identity=? AND r.day=? AND r.state='attempted' AND json_array_length(r.prefix_json)>0
                AND NOT EXISTS(SELECT 1 FROM hotel_date_steps s WHERE s.run_id=r.id
                AND s.idx>=json_array_length(r.prefix_json) AND s.state<>'not_sent')",
                params![admission.identity(),day],|r|r.get(0)).optional().map_err(|_|error())?;
            scope.check(db,id.as_deref(),false,None)
        })
    }
    pub(crate) fn resume_unsent_date(
        &self, live:&crate::free_rewards::hotel_date::native::Observation,
        admission:&crate::economic_callers::hotel_date::DateAdmission,
    )->Result<Option<DatePermit>,String>{
        use crate::free_rewards::hotel_date::native::Progress;
        self.hotel_date_path(admission)?;
        admission.recheck()?;
        let identity=admission.identity();
        let scope=self.hotel_date_scope(identity,Some(admission.role_key()))?;
        let day=crate::spending::server_day(live.now()).map_err(|e|e.to_string())?;
        self.database(|db|{
            schema(db)?;
            let record:Option<(String,String,String)>=db.query_row(
                "SELECT id,target_json,prefix_json FROM hotel_date_runs
                 WHERE identity=? AND day=? AND state='attempted' AND after_json IS NULL",
                params![identity,day],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
                .optional().map_err(|_|error())?;
            let Some((id,before,prefix))=record else {
                scope.check(db,None,false,None)?;
                return Ok(None);
            };
            scope.check(db,Some(&id),false,None)?;
            let stored:Value=serde_json::from_str(&before).map_err(|_|error())?;
            let prefix:Vec<Value>=serde_json::from_str(&prefix).map_err(|_|error())?;
            let idx=prefix.len() as i64;
            let unsent:Option<(String,String)>=db.query_row(
                "SELECT before_json,after_json FROM hotel_date_steps
                 WHERE run_id=? AND idx=? AND state='not_sent' AND after_json IS NOT NULL",
                params![id,idx],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|_|error())?;

            let target=Target::resume(live,&stored,&prefix)?;
            if !target.admission().same(admission) || target_proof(&target)?!=before {
                return Err("约会原始角色或计划已变化，未重发".into());
            }
            let mut recovered=Progress::new(target.clone());
            recovered.restore(&prefix)?;
            let mut permit=DatePermit{journal:self.clone(),scope:scope.clone(),id,target,day,
                state:"attempted",prefix,step:None,retry:None,ended:false,waits:Vec::new()};
            // The whole acknowledged prefix is durable, and no reservation for
            // the next node was recorded. original() checks the exact prefix,
            // absence of the next row and original identity in this transaction.
            let Some((old,proof_raw))=unsent else {
                permit.original(db)?;
                return Ok(Some(permit));
            };
            let mut request:Value=serde_json::from_str(&old).map_err(|_|error())?;
            request.as_object_mut().ok_or_else(error)?.remove("previousNotSent");
            if proof(&request)?!=permit.before()? || proof_raw!=proof(&json!({
                "notSent":true,"reason":"same-live-before-wire","prefix":permit.prefix
            }))? {return Err("约会未发送凭据不匹配".into());}
            permit.retry=Some((old,proof_raw));
            permit.original(db)?;
            Ok(Some(permit))
        })
    }
    pub(crate) fn reserve_hotel_date(
        &self,
        target: Target,
    ) -> Result<DatePermit, DateReserveFailure> {
        self.hotel_date_path(target.admission())?;
        target.admission().recheck()?;
        let identity = target.admission().identity();
        let scope = self.hotel_date_scope(identity, Some(target.admission().role_key()))?;
        let cycle = target.cycle()?;
        let day = crate::spending::server_day(target.now()).map_err(|error| error.to_string())?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let before = target_proof(&target)?;
        #[cfg(test)]
        let _fixture03 = super::hotel_date_fixture03::enter(&self.path, "run-reserve")?;
        let started = std::time::Instant::now();
        let result = self.database(|db| {
            scope.check(db, None, false, Some(&cycle))?;
            target.admission().recheck()?;
            let at = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO hotel_date_runs VALUES (?,?,?,?,'reserved',?,'[]',NULL,?,?)",
                params![id, identity, cycle, day, before, at, at],
            )
            .map_err(|_| error())?;
            Ok(())
        });
        let elapsed = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        let wait = json!({"stage":"run-reserve","elapsedMillis":elapsed});
        if let Err(reason) = result {
            return Err(DateReserveFailure {
                reason,
                wait_evidence: Some(json!({"receiptWaits":[wait]})),
            });
        }
        Ok(DatePermit {
            journal: self.clone(),
            scope,
            id,
            target,
            day,
            state: "reserved",
            prefix: Vec::new(),
            step: None,
            retry: None,
            ended: false,
            waits: vec![wait],
        })
    }
}
impl DatePermit {
    pub(crate) fn prefix(&self) -> &[Value] { &self.prefix }
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn may_unsent(&self) -> bool {
        !self.ended && self.step != Some(StepState::Handed)
    }
    pub(crate) fn receipt_waits(&self) -> Value {
        json!({"receiptWaits":self.waits})
    }
    fn original_snapshot(&self) -> Result<OriginalDate, String> {
        Ok(OriginalDate {
            identity: self.target.admission().identity().into(),
            scope: self.scope.clone(),
            id: self.id.clone(),
            run: (
                self.target.cycle()?,
                self.day,
                self.state.into(),
                target_proof(&self.target)?,
                serde_json::to_string(&self.prefix).map_err(|_| error())?,
                None,
            ),
            index: self.prefix.len() as i64,
            step: match self.step {
                None => self.retry.as_ref().map(|(before, after)|
                    ("not_sent".into(), before.clone(), Some(after.clone()))),
                Some(state) => Some((
                    (if state == StepState::Reserved {
                        "reserved"
                    } else {
                        "attempted"
                    })
                    .into(),
                    self.before()?,
                    None,
                )),
            },
        })
    }
    fn original(&self, db: &Transaction<'_>) -> Result<(), String> {
        self.original_snapshot()?.check(db)
    }
    fn now(&self, now: i64) -> Result<(), String> {
        if self.ended || crate::spending::server_day(now).ok() != Some(self.day) {
            return Err(error());
        }
        self.target.admission().recheck()
    }
    fn before(&self) -> Result<String, String> {
        let step = self
            .target
            .step(self.prefix.len())
            .ok_or("Date run has no further steps")?;
        let mut value=json!({"target":self.target.evidence(),"index":self.prefix.len(),"request":self.target.values(step)});
        if let Some((before,after))=&self.retry {
            value["previousNotSent"]=json!({
                "before":serde_json::from_str::<Value>(before).map_err(|_|error())?,
                "after":serde_json::from_str::<Value>(after).map_err(|_|error())?
            });
        }
        proof(&value)
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        if self.ended {
            return Err(error());
        }
        self.target.admission().recheck()?;
        self.journal.database(|db| self.original(db))
    }
    pub(crate) fn reserve_next(&mut self, now: i64) -> Result<Step, String> {
        self.now(now)?;
        if self.step.is_some() {
            return Err(error());
        }
        let step = self
            .target
            .step(self.prefix.len())
            .ok_or("Date run prefix is already complete")?;
        let before = self.before()?;
        #[cfg(test)]
        let _fixture03 = super::hotel_date_fixture03::enter(&self.journal.path, "step-reserve")?;
        let started = std::time::Instant::now();
        let result = self.journal.database(|db| {
            self.original(db)?;
            let at = chrono::Utc::now().timestamp();
            if let Some((old,unsent))=&self.retry {
                let changed=db.execute("UPDATE hotel_date_steps SET state='reserved',before_json=?,after_json=NULL,updated=?
                    WHERE run_id=? AND idx=? AND state='not_sent' AND before_json=? AND after_json=?",
                    params![before,at,self.id,self.prefix.len() as i64,old,unsent]).map_err(|_|error())?;
                if changed!=1 {return Err(error());}
            } else {
                db.execute(
                    "INSERT INTO hotel_date_steps VALUES (?,?,'reserved',?,NULL,?,?)",
                    params![self.id, self.prefix.len() as i64, before, at, at],
                ).map_err(|_| error())?;
            }
            Ok(())
        });
        self.waits.push(json!({"stage":"step-reserve","elapsedMillis":started.elapsed().as_millis().min(u128::from(u64::MAX))as u64}));
        result?;
        self.step = Some(StepState::Reserved);
        Ok(step)
    }
    pub(crate) fn prepare_next(&mut self, now: i64) -> Result<(), String> {
        self.now(now)?;
        if self.step != Some(StepState::Reserved) {
            return Err(error());
        }
        let before = self.before()?;
        #[cfg(test)]
        let _fixture03 = super::hotel_date_fixture03::enter(&self.journal.path, "step-prepare")?;
        let started = std::time::Instant::now();
        let result=self.journal.database(|db|{
            self.original(db)?;
            let count=db.execute("UPDATE hotel_date_steps SET state='attempted',updated=?
                WHERE run_id=? AND idx=? AND state='reserved' AND before_json=? AND after_json IS NULL",
                params![chrono::Utc::now().timestamp(),self.id,self.prefix.len()as i64,before]).map_err(|_|error())?;
            if count!=1{return Err(error());}
            let count=db.execute("UPDATE hotel_date_runs SET state='attempted',updated=? WHERE id=? AND state=?",
                params![chrono::Utc::now().timestamp(),self.id,self.state]).map_err(|_|error())?;
            if count!=1{return Err(error());}Ok(())
        });
        self.waits.push(json!({"stage":"step-prepare","elapsedMillis":started.elapsed().as_millis().min(u128::from(u64::MAX))as u64}));
        result?;
        self.state = "attempted";
        self.step = Some(StepState::Prepared);
        Ok(())
    }
    pub(crate) async fn handoff(
        &mut self,
        target: &Target,
        final_check: impl FnOnce() -> Result<i64, String>,
    ) -> Result<(), String> {
        if self.ended || self.step != Some(StepState::Prepared) || !self.target.same(target) {
            return Err(error());
        }
        self.target.admission().recheck()?;
        #[cfg(test)]
        final_date_durable_boundary(&self.target)?;
        let original = self.original_snapshot()?;
        let journal = self.journal.clone();
        let started = std::time::Instant::now();
        let durable =
            tokio::task::spawn_blocking(move || journal.database(|db| original.check(db))).await;
        self.waits.push(json!({"stage":"final-handoff","elapsedMillis":started.elapsed().as_millis().min(u128::from(u64::MAX))as u64}));
        durable.map_err(|_| error())??;
        let now = final_check()?;
        if crate::spending::server_day(now).ok() != Some(self.day) {
            return Err(error());
        }
        self.step = Some(StepState::Handed);
        Ok(())
    }
    pub(crate) fn confirm_step(&mut self, confirmed: &Confirmation) -> Result<(), String> {
        if self.step != Some(StepState::Handed)
            || !self.target.same(confirmed.target())
            || confirmed.index() != self.prefix.len()
        {
            return Err(error());
        }
        let after = proof(confirmed.evidence())?;
        let before = self.before()?;
        let mut prefix = self.prefix.clone();
        prefix.push(confirmed.evidence().clone());
        let serialized = serde_json::to_string(&prefix).map_err(|_| error())?;
        self.journal.database(|db|{
            self.original(db)?;
            let count=db.execute("UPDATE hotel_date_steps SET state='confirmed',after_json=?,updated=?
                WHERE run_id=? AND idx=? AND state='attempted' AND before_json=? AND after_json IS NULL",
                params![after,chrono::Utc::now().timestamp(),self.id,self.prefix.len()as i64,before]).map_err(|_|error())?;
            if count!=1{return Err(error());}
            let count=db.execute("UPDATE hotel_date_runs SET prefix_json=?,updated=? WHERE id=? AND state='attempted'",
                params![serialized,chrono::Utc::now().timestamp(),self.id]).map_err(|_|error())?;
            if count!=1{return Err(error());}Ok(())
        })?;
        self.prefix = prefix;
        self.step = None;
        self.retry = None;
        self.recheck()
    }
    pub(crate) fn settle(&mut self, settled: &Settlement) -> Result<(), String> {
        if self.step.is_some()
            || !self.target.same(settled.target())
            || self.target.step(self.prefix.len()).is_some()
        {
            return Err(error());
        }
        let after = proof(settled.evidence())?;
        self.journal.database(|db| {
            self.original(db)?;
            let count = db
                .execute(
                    "UPDATE hotel_date_runs SET state='confirmed',after_json=?,updated=?
                WHERE id=? AND identity=? AND state='attempted' AND after_json IS NULL",
                    params![
                        after,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.target.admission().identity()
                    ],
                )
                .map_err(|_| error())?;
            if count != 1 {
                return Err(error());
            }
            Ok(())
        })?;
        self.ended = true;
        self.journal.database(|db| {
            self.scope.check(db, None, false, None)?;
            let actual: (String, String) = db
                .query_row(
                    "SELECT state,after_json FROM hotel_date_runs WHERE id=?",
                    [&self.id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| error())?;
            if actual != ("confirmed".into(), after) {
                return Err(error());
            }
            Ok(())
        })
    }
    pub(crate) fn unsent(&mut self) -> Result<(), String> {
        if self.ended || self.step == Some(StepState::Handed) {
            return Err("Cannot clear a possibly sent date step".into());
        }
        let after =
            proof(&json!({"notSent":true,"reason":"same-live-before-wire","prefix":self.prefix}))?;
        self.journal.database(|db|{
            self.original(db)?;
            if let Some(state)=self.step{
                let from=if state==StepState::Reserved{"reserved"}else{"attempted"};
                let count=db.execute("UPDATE hotel_date_steps SET state='not_sent',after_json=?,updated=?
                    WHERE run_id=? AND idx=? AND state=? AND before_json=? AND after_json IS NULL",
                    params![after,chrono::Utc::now().timestamp(),self.id,self.prefix.len()as i64,from,self.before()?]).map_err(|_|error())?;
                if count!=1{return Err(error());}
            }
            // Once start is confirmed, an unsent node does not release the active story.
            if self.prefix.is_empty(){
                let count=db.execute("UPDATE hotel_date_runs SET state='not_sent',after_json=?,updated=? WHERE id=? AND state=?",
                    params![after,chrono::Utc::now().timestamp(),self.id,self.state]).map_err(|_|error())?;
                if count!=1{return Err(error());}
            }
            Ok(())
        })?;
        self.ended = true;
        Ok(())
    }
}
#[cfg(test)]
impl Journal {
    pub(crate) fn hotel_date_validate_live_fixture(
        &self,
        identity: &str,
        run_id: &str,
    ) -> Result<(), String> {
        if !identity_valid(identity) || run_id.is_empty() {
            return Err(error());
        }
        let scope = self.hotel_date_scope(identity, None)?;
        self.database(|db| scope.check(db, Some(run_id), false, None))
    }
}
#[cfg(test)]
#[path = "hotel_date_tests.rs"]
mod tests;
pub(crate) struct DailyDateTerminal {
    journal: Journal,
    scope: DateScope,
    id: String,
    target: Target,
    before: String,
    prefix: String,
    after: String,
}
impl DatePermit {
    pub(crate) fn daily_terminal(&self) -> Result<DailyDateTerminal, String> {
        if !self.ended || self.step.is_some() {
            return Err("Original date terminal not settled".into());
        }
        let before = target_proof(&self.target)?;
        let prefix = serde_json::to_string(&self.prefix).map_err(|_| error())?;
        let after = self.journal.database(|db| {
            self.scope.check(db, None, false, None)?;
            db.query_row(
                "SELECT after_json FROM hotel_date_runs WHERE id=? AND state='confirmed'",
                [&self.id],
                |row| row.get::<_, String>(0),
            )
            .map_err(|_| error())
        })?;
        let value = DailyDateTerminal {
            journal: self.journal.clone(),
            scope: self.scope.clone(),
            id: self.id.clone(),
            target: self.target.clone(),
            before,
            prefix,
            after,
        };
        value.require(self.target.admission())?;
        Ok(value)
    }
}
impl DailyDateTerminal {
    pub(crate) fn require(
        &self,
        admission: &crate::economic_callers::hotel_date::DateAdmission,
    ) -> Result<(), String> {
        if !self.target.admission().same(admission) {
            return Err("Foreign original date run terminal".into());
        }
        self.journal.database(|db|{self.scope.check(db,None,false,None)?;let row:(String,String,String,String)=db.query_row("SELECT state,target_json,prefix_json,after_json FROM hotel_date_runs WHERE id=? AND identity=?",params![self.id,admission.identity()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(|_|error())?;if row!=("confirmed".into(),self.before.clone(),self.prefix.clone(),self.after.clone()){return Err(error());}Ok(())})
    }
}

pub(super) fn validate_transfer(db: &Transaction<'_>) -> Result<(), String> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='hotel_date_runs')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| error())?;
    if !exists {
        return Ok(());
    }
    let mut s = db
        .prepare("SELECT DISTINCT identity FROM hotel_date_runs")
        .map_err(|_| error())?;
    let ids = s
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|_| error())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| error())?;
    if ids.len() > 100000 {
        return Err(error());
    }
    for id in ids {
        if !identity_valid(&id) {
            return Err(error());
        }
        DateScope {
            identities: BTreeSet::from([id]),
            role: None,
        }
        .check(db, None, true, None)?;
    }
    Ok(())
}
