//! Reconcile an interrupted room from a new, authenticated read.
//! Keep the original wire state and any actual acknowledgement intact.
use super::*;

#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Readback {
    packets: Vec<Fact>,
    reads: Vec<domain::Read>,
    pub(super) income: u64,
}

impl Record {
    fn can_reconcile(&self) -> bool {
        let plan=&self.before.plan;
        let wager=plan.phase==domain::Phase::Guess && plan.costs_diamonds()>0 && plan.costs.len()==1;
        let dialogue=plan.phase==domain::Phase::DialogueChoice
            && self.ack.as_ref().is_some_and(|a|a.data["code"]==1)
            && plan.body["ext_list"].as_array().is_some_and(|v|v.len()==1 && v[0]["type"]==1 && v[0]["val"].is_u64());
        let answer=plan.phase==domain::Phase::QuestionAnswer && plan.command()==20620
            && plan.body["room_id"]==plan.room && plan.body["action"]==1
            && self.state=="ack" && self.controls.is_empty()
            && self.ack.as_ref().is_some_and(|a|a.data["code"]==1)
            && plan.detail.as_ref().is_some_and(|detail|{
                let Some(bid)=detail.raw["bid"].as_u64().and_then(|id|u32::try_from(id).ok()) else{return false};
                domain::Rules::bundled().and_then(|rules|rules.answer_choice(bid)).is_ok_and(|choice|
                    plan.body["ext_list"]==serde_json::json!([{"type":1,"val":choice}]))
            });
        let free=(answer || dialogue || matches!(plan.phase,domain::Phase::Fight|domain::Phase::FreeEvent))
            && plan.costs.is_empty() && self.ack.as_ref().is_some_and(|a|
            a.command==20620 && a.data["action"]==plan.body["action"] && a.data["room_id"]==plan.room
            && matches!(a.data["code"].as_u64(),Some(1|2)));
        let unanswered_fight=plan.phase==domain::Phase::Fight && plan.costs.is_empty()
            && self.state=="wire_entered" && self.ack.is_none()
            && plan.command()==20620 && plan.body["room_id"]==plan.room;
        let preview=matches!(plan.phase,domain::Phase::QuestionDetail|domain::Phase::DialogueDetail) && plan.costs.is_empty()
            && plan.detail.is_none() && match (self.state.as_str(),self.ack.as_ref()) {
                ("wire_entered",None)=>true, // Only cost-free action 0 previews with no choice below.
                ("ack",Some(a)) if a.command==20623=>{
                    let q=&a.data;
                    plan.result_push(a.command) && q["ret"]==0 && q["sel_val"]==0
                        && q["ret_items"].as_array().is_some_and(|items|items.is_empty())
                        && matches!((q["num"].as_u64(),q["max"].as_u64()),(Some(n),Some(m)) if n>0 && n<=m && m<=20)
                        && q["bid"].as_u64().and_then(|id|u32::try_from(id).ok()).is_some_and(|id|
                            id!=0 && domain::Rules::bundled().and_then(|rules|rules.answer_choice(id)).is_ok())
                },
                ("ack",Some(a))=>a.command==20620 && a.data["code"]==1
                    && a.data["action"]==0 && a.data["room_id"]==plan.room,
                _=>false,
            }
            && plan.command()==20620 && plan.body==serde_json::json!({"action":0,"room_id":plan.room,"ext_list":[]});
        (wager || free || unanswered_fight || preview)
            && self.before.plan.start > 0 && self.before.plan.end > self.before.plan.start
            && matches!(self.state.as_str(),"wire_entered"|"ack") && self.wire.is_some()
    }

    fn income_from(&self, after: &domain::Snapshot) -> Result<u64,Error> {
        let before=&self.before.snapshot;
        let plan=&self.before.plan;
        let day=crate::spending::server_day(i64::from(after.time)).map_err(|_|Error::Proof)?;
        // A free fight can finish across midnight within the same two-day map.
        // The battle branch below still requires the original room to be completed.
        let next_day_room=self.before.day.checked_add(1)==Some(day)
            && ((plan.phase==domain::Phase::Fight && plan.is_battle()) || plan.phase==domain::Phase::QuestionAnswer)
            && plan.costs.is_empty() && self.state=="ack" && self.ack.is_some()
            && before.base.open(i64::from(before.time));
        if !self.can_reconcile() || after.time <= before.time
            || (day!=self.before.day && !next_day_room)
            || before.base.same_floor(&after.base,i64::from(after.time)).is_err()
            || after.role["rid"]!=self.before.role.rid || after.role["srv_id"]!=self.before.role.server
            || after.role["name"]!=self.before.role.name || after.idle["is_in_combat"]!=0
            || after.base.pass!=before.base.pass
            || before.rooms.values.len()!=after.rooms.values.len() {
            return Err(Error::Pending);
        }
        // A lost event preview proves neither an answer nor a reward. Require
        // unchanged state and obtain fresh details before submitting a choice.
        if matches!(plan.phase,domain::Phase::QuestionDetail|domain::Phase::DialogueDetail) {
            let room=before.rooms.find(plan.room).map_err(|_|Error::Proof)?;
            if room.status!=2 || room.event!=plan.event || before.base!=after.base
                || after.rooms.find(plan.room).map_err(|_|Error::Pending)?!=room
                || before.team.same_members(&after.team,true).is_err()
                || before.money(3).map_err(|_|Error::Proof)?!=after.money(3).map_err(|_|Error::Proof)? {
                return Err(Error::Pending);
            }
            return Ok(0);
        }
        if matches!(plan.phase,domain::Phase::FreeEvent|domain::Phase::DialogueChoice|domain::Phase::QuestionAnswer) {
            let room=before.rooms.find(plan.room).map_err(|_|Error::Proof)?;
            if plan.phase==domain::Phase::QuestionAnswer {
                // Completion settles the outstanding room only, not answer correctness.
                plan.detail.as_ref().ok_or(Error::Proof)?.current(&before.base,room).map_err(|_|Error::Proof)?;
            }
            if plan.phase==domain::Phase::DialogueChoice {
                let detail=plan.detail.as_ref().ok_or(Error::Proof)?;
                detail.current(&before.base,room).map_err(|_|Error::Proof)?;
                let id=detail.raw["id"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or(Error::Proof)?;
                let choice=domain::Rules::bundled().and_then(|rules|rules.npc_free(plan.event,id))
                    .map_err(|_|Error::Proof)?.ok_or(Error::Proof)?;
                if plan.body["ext_list"]!=serde_json::json!([{"type":1,"val":choice}]) {
                    return Err(Error::Proof);
                }
            }
            let current=after.rooms.find(plan.room).map_err(|_|Error::Pending)?;
            if room.status!=2 || room.event!=plan.event || current.event!=room.event || current.status!=3
                || before.base.boss!=after.base.boss || before.team.same_members(&after.team,true).is_err()
                || before.money(3).map_err(|_|Error::Proof)?>after.money(3).map_err(|_|Error::Proof)? {
                return Err(Error::Pending);
            }
            return Ok(0);
        }
        if plan.is_battle() {
            let room=before.rooms.find(plan.room).map_err(|_|Error::Proof)?;
            let current=after.rooms.find(plan.room).map_err(|_|Error::Pending)?;
            // Room::completed below also verifies the boss-to-portal transition.
            if self.ack.is_none() && (current.status!=3
                || before.money(3).map_err(|_|Error::Proof)?>after.money(3).map_err(|_|Error::Pending)?) {
                return Err(Error::Pending);
            }
            if room.status!=2 || room.event!=plan.event
                || before.team.same_members(&after.team,true).is_err() {return Err(Error::Pending);}
            // The server can report idle before applying a delayed victory.
            // Even matching HP and a new attempt count never permit a retry.
            room.completed(current,&before.base,&after.base).map_err(|_|Error::Pending)?;
            return Ok(0);
        }
        if before.base.boss!=after.base.boss{return Err(Error::Pending);}
        for old in &before.rooms.values {
            let new=after.rooms.find(old.id).map_err(|_|Error::Pending)?;
            if old.id==plan.room {
                if old.status!=2 || new.status!=3 || new.event!=plan.event || old.event!=plan.event {
                    return Err(Error::Pending);
                }
            } else if old!=new {return Err(Error::Pending);}
        }
        let stake=plan.costs_diamonds();
        let balance=before.money(3).map_err(|_|Error::Proof)?;
        let income=after.money(3).map_err(|_|Error::Proof)?
            .checked_sub(balance.checked_sub(stake).ok_or(Error::Proof)?).ok_or(Error::Pending)?;
        let event=domain::Rules::bundled().and_then(|r|r.event(plan.event)).map_err(|_|Error::Proof)?;
        let effects=domain::rows(event,"effect").map_err(|_|Error::Proof)?;
        let scaled=income.checked_mul(1000).ok_or(Error::Pending)?;
        if !effects.iter().any(|pair|pair[1].as_u64().and_then(|n|n.checked_mul(stake))==Some(scaled)) {
            return Err(Error::Pending);
        }
        if let Some(ack)=&self.ack {
            let data=&ack.data;
            let valid=match ack.command {
                20620=>data["room_id"]==plan.room && data["action"]==plan.body["action"]
                    && matches!(data["code"].as_u64(),Some(1|2)),
                20621=>data["sel_val"]==plan.body["ext_list"][0]["val"]
                    && matches!(data["ret_val"].as_u64(),Some(1..=3))
                    && domain::reward_items(&data["items"]).ok()==Some(BTreeMap::from([(3,income)]))
                    && effects.iter().any(|pair|pair[0]==data["ret"] &&
                        pair[1].as_u64().and_then(|n|n.checked_mul(stake))==Some(scaled)),
                _=>false,
            };
            if !valid{return Err(Error::Pending);}
        }
        Ok(income)
    }
}

impl Readback {
    pub(super) fn validate(&self,record:&Record)->Result<(),Error>{
        let packets=self.packets.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let after=record.before.snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&packets,&self.reads)?;
        if record.income_from(&after).ok()!=Some(self.income){return Err(Error::Storage);}
        Ok(())
    }
}

impl Journal {
    fn interrupted_room(&self,db:&Connection)->Result<Option<Record>,Error>{
        let role=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let mut found=None;
        for record in scoped_rows(db,"main",role)? {
            if !record.blocks_action(){continue;}
            if !record.can_reconcile() || found.is_some() || record.before.identity!=self.identity
                || !role.matches_role(record.before.role.rid,&record.before.role.server) {
                return Err(Error::Pending);
            }
            found=Some((*record).clone());
        }
        Ok(found)
    }

    pub(crate) fn labyrinth_preflight(&self)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)?{return Ok(false);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let tx=db.transaction().map_err(|_|Error::Storage)?;
        let needs_read=self.interrupted_room(&tx)?.is_some();
        tx.rollback().map_err(|_|Error::Storage)?;
        self.checked_paths()?;
        Ok(needs_read)
    }

    pub(crate) fn reconcile_room(&self,after:&domain::Snapshot,packets:&[Packet],reads:&[domain::Read],
        check:impl FnMut()->Result<(),Error>)->Result<(u8,u8,domain::Phase),Error>{
        self.recruit_database(TransactionBehavior::Immediate,check,|db|{
            let mut record=self.interrupted_room(db)?.ok_or(Error::Changed)?;
            let old=encode(&record)?;
            let income=record.income_from(after)?;
            let proof=Readback{packets:packets.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),income};
            proof.validate(&record)?;
            record.readback=Some(proof);
            let b=&record.before;
            if b.plan.costs_diamonds()>0 {
            let changed=db.execute("UPDATE entries SET state='confirmed',spent=reserved,income=?,updated=max(updated,?)
                WHERE id=? AND identity=? AND day=? AND category='labyrinth' AND reserved=? AND state='pending' AND spent IS NULL AND income=0",
                params![income,after.time,b.attempt,b.identity,b.day,b.plan.costs_diamonds()]).map_err(|_|Error::Storage)?;
            if changed!=1{return Err(Error::Changed);}
            }
            let changed=db.execute("UPDATE labyrinth_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,b.attempt,b.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 || self.interrupted_room(db)?.is_some(){return Err(Error::Changed);}
            Ok((b.plan.floor,b.plan.room,b.plan.phase))
        })
    }
}
