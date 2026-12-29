//! Typed arena purchases/refreshes in the original durable journal and budget.
use super::*;
use crate::{arena235_domain::completion::ControlKind,transport::arena235::ControlOwner};
use rusqlite::OptionalExtension;

const CONTROL_TABLE:&str="arena_controls_v1";
const CONTROL_SQL:&str="CREATE TABLE arena_controls_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct ControlBefore {
    schema:u8,attempt:String,run:String,identity:String,account:String,channel:String,
    #[serde(with="control_role")]
    role:Role,day:i64,
    kind:ControlKind,bought:u32,seen:Vec<(u32,String)>,options:Value,source:Value,policy:Option<Value>,native:Vec<Fact235>,reads:Vec<Value>,body:Vec<u8>,
}
mod control_role {
    use super::*;
    #[derive(Serialize,Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Stored {rid:u32,server:String,name:String,level:u16}
    pub(super) fn serialize<S:serde::Serializer>(role:&Role,serializer:S)->Result<S::Ok,S::Error> {
        Stored {rid:role.rid,server:role.server_id.clone(),name:role.name.clone(),level:role.level}.serialize(serializer)
    }
    pub(super) fn deserialize<'de,D:serde::Deserializer<'de>>(deserializer:D)->Result<Role,D::Error> {
        let role=Stored::deserialize(deserializer)?;
        Ok(Role {rid:role.rid,server_id:role.server,name:role.name,level:role.level})
    }
}
impl ControlBefore {
    fn capture(owner:&ControlOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;
        let before=Self {schema:1,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:owner.identity().map_err(|_|Error::Proof)?,account:owner.account().into(),channel:owner.channel().into(),
            role:owner.role().clone(),day:owner.day().map_err(|_|Error::Proof)?,kind:owner.kind(),bought:owner.bought(),
            seen:owner.seen().iter().cloned().collect(),options:owner.options().clone(),source:owner.source().map_err(|_|Error::Proof)?,
            policy:owner.policy().map(|policy|serde_json::to_value(policy).map_err(|_|Error::Proof)).transpose()?,
            native:owner.packets().iter().map(Fact235::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),
            body:Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.kind().command(),&owner.kind().values()).map_err(|_|Error::Proof)?};
        before.validate()?;Ok(before)
    }
    fn observe(&self)->Result<domain::Before,Error> {
        let packets=self.native.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
        validate_reads235(&packets,&self.reads)?;
        domain::Before::observe(Codec::bundled().map_err(|_|Error::Storage)?,&self.role,&packets).map_err(|_|Error::Storage)
    }
    fn validate(&self)->Result<(),Error> {
        if self.schema!=1||self.role.rid==0||self.native.len()>4096
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server_id).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|id|uuid::Uuid::parse_str(id).map_or(true,|parsed|parsed.is_nil()||parsed.simple().to_string()!=id.as_str())) {
            return Err(Error::Storage);
        }
        let before=self.observe()?;
        let goals=domain::execution::ExecutionGoals235::replay(&self.options,self.source.get("executionProfile")).map_err(|_|Error::Storage)?;
        before.control_allowed(self.kind,goals.effective(),self.bought).map_err(|_|Error::Storage)?;
        if self.seen.len()>12||self.seen.windows(2).any(|pair|pair[0]>=pair[1])
            ||self.kind==ControlKind::Refresh&&!before.exhausted(&self.seen.iter().cloned().collect()) {return Err(Error::Storage);}
        if self.day!=crate::spending::server_day(i64::from(before.server_now())).map_err(|_|Error::Storage)?
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server_id
            ||self.source["source"]["arena"]!=self.options
            ||self.body!=Codec::bundled().map_err(|_|Error::Storage)?.encode(self.kind.command(),&self.kind.values()).map_err(|_|Error::Storage)? {
            return Err(Error::Storage);
        }
        match (self.kind,&self.policy) {
            (ControlKind::Buy,Some(value))=>{
                let policy:crate::spending::Policy=serde::Deserialize::deserialize(value).map_err(|_|Error::Storage)?;
                policy.validate().map_err(|_|Error::Storage)?;
                if policy.categories["other"]<20 {return Err(Error::Storage);}
            },
            (ControlKind::Refresh,None)=>{},
            _=>return Err(Error::Storage),
        }
        Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlRecord {before:ControlBefore,state:String,version:u32,wire:Option<Wire235>,ack:Option<Fact235>,known:Option<Known235>}
impl ControlRecord {
    fn pending(&self)->bool {!matches!(self.state.as_str(),"complete"|"not_sent"|"checked_refresh")}
    fn validate(&self,db:&Connection)->Result<(),Error> {
        self.before.validate()?;
        let expected=match self.state.as_str() {
            "checked_refresh" if self.before.kind==ControlKind::Refresh && self.before.kind.price()==0 =>(3,true,false,true),
            "reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),"wire_entered"=>(2,true,false,false),
            "ack"=>(3,true,true,false),"known"=>(4,true,true,true),"complete"=>(5,true,true,true),
            "not_sent" if matches!(self.version,1|2)=>(self.version,false,false,false),_=>return Err(Error::Storage),
        };
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        if let Some(wire)=&self.wire {
            if wire.body!=self.before.body||wire.floor!=self.before.native.last().ok_or(Error::Storage)?.sequence {return Err(Error::Storage);}
            let (index,time)=validate_outbound235(self.before.kind.command(),&wire.wire,&wire.body)?.ok_or(Error::Storage)?;
            let previous=self.before.reads.iter().rev().find(|row|row["command"].as_u64().is_some_and(|c|crate::transport::needs_signature(c as u16))).ok_or(Error::Storage)?;
            let command=previous["command"].as_u64().and_then(|c|u16::try_from(c).ok()).ok_or(Error::Storage)?;
            let raw:Vec<u8>=serde::Deserialize::deserialize(&previous["wire"]).map_err(|_|Error::Storage)?;
            let body=Codec::bundled().map_err(|_|Error::Storage)?.encode(command,&json!({})).map_err(|_|Error::Storage)?;
            let (prior,_)=validate_outbound235(command,&raw,&body)?.ok_or(Error::Storage)?;
            let now=self.before.native.iter().rev().find(|row|row.command==1199).and_then(|row|row.data["time"].as_u64()).ok_or(Error::Storage)?;
            if prior.checked_add(1)!=Some(index)||u64::from(time)<now||u64::from(time)>=now+9 {return Err(Error::Storage);}
        }
        if let Some(ack)=&self.ack {
            if ack.command!=self.before.kind.command()||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor
                ||!matches!(ack.data["code"].as_u64(),Some(0|1)) {return Err(Error::Storage);}
            ack.packet()?;
        }
        if let Some(known)=&self.known {
            let history=known.history.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
            let packets=known.after.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
            validate_reads235(&packets,&known.reads)?;
            let codec=Codec::bundled().map_err(|_|Error::Storage)?;
            let after=domain::Before::observe(codec,&self.before.role,&packets).map_err(|_|Error::Storage)?;
            if self.state=="checked_refresh" {
                if !history.is_empty() || domain::completion::recheck_refresh(&self.before.observe()?,&after)
                    .map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
                return Ok(());
            }
            let goals=domain::execution::ExecutionGoals235::replay(&self.before.options,self.before.source.get("executionProfile")).map_err(|_|Error::Storage)?;
            let facts=domain::completion::settle_control(codec,&self.before.observe()?,self.before.kind,goals.effective(),
                self.before.bought,&history,&after).map_err(|_|Error::Storage)?;
            if facts!=known.facts||!known.history.iter().any(|packet|Some(packet)==self.ack.as_ref()) {return Err(Error::Storage);}
        }
        if self.before.kind==ControlKind::Buy {
            let row:(String,i64,String,i64,Option<i64>,i64,String)=db.query_row(
                "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",[&self.before.attempt],
                |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?))).map_err(|_|Error::Storage)?;
            let (state,spent)=match self.state.as_str() {"complete"=>("confirmed",Some(20)),"not_sent"=>("cancelled",None),_=>("pending",None)};
            if row!=(self.before.identity.clone(),self.before.day,"other".into(),20,spent,0,state.into()) {return Err(Error::Storage);}
        }
        Ok(())
    }
}
pub(super) fn control_schema(db:&Connection)->Result<bool,Error> {
    let found:Option<(String,String,String)>=db.query_row("SELECT name,type,sql FROM sqlite_master WHERE name=? COLLATE NOCASE",
        [CONTROL_TABLE],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((name,kind,sql))=found else{return Ok(false);};
    if name!=CONTROL_TABLE||kind!="table"||sql!=CONTROL_SQL {return Err(Error::Storage);}
    let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?",[CONTROL_TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare("PRAGMA index_list(arena_controls_v1)").map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_arena_controls_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}Ok(true)
}
pub(super) fn recheck_refresh(db:&Connection,journal:&Journal,day:i64,packets:&[Packet],reads:&[Value],reason:&mut Option<String>)->Result<bool,Error>{
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let Some(mut row)=control_rows(db)?.into_iter().find(|r|r.pending() && r.before.identity==journal.identity) else{return Ok(false)};
    if row.state!="wire_entered" || row.before.kind!=ControlKind::Refresh || row.before.day!=day
        || !owner.matches_role(row.before.role.rid,&row.before.role.server_id) {return Ok(false);}
    let old=encode(&row)?;
    validate_reads235(packets,reads)?;
    let after=domain::Before::observe(Codec::bundled().map_err(|_|Error::Proof)?,&row.before.role,packets).map_err(|_|Error::Proof)?;
    let facts=domain::completion::recheck_refresh(&row.before.observe()?,&after).map_err(|why|{*reason=Some(why);Error::Proof})?;
    row.known=Some(Known235{history:vec![],after:packets.iter().map(Fact235::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts});
    row.state="checked_refresh".into();
    row.version+=1;
    row.validate(db)?;
    if db.execute("UPDATE arena_controls_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
        params![encode(&row)?,row.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?!=1{return Err(Error::Changed);}
    control_rows(db)?;
    Ok(true)
}
fn control_rows(db:&Connection)->Result<Vec<ControlRecord>,Error> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("journal.control-rows");
    if !control_schema(db)? {return Ok(Vec::new());}
    let mut statement=db.prepare("SELECT id,identity,role_key,record_json FROM arena_controls_v1 ORDER BY rowid").map_err(|_|Error::Storage)?;
    let mut query=statement.query([]).map_err(|_|Error::Storage)?;let mut output=Vec::new();let mut ids=BTreeSet::new();
    let mut pending_roles=BTreeSet::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)? {
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;
        if raw.len()>LIMIT||output.len()>=100000 {return Err(Error::Storage);}
        let record:ControlRecord=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;record.validate(db)?;
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server_id).map_err(|_|Error::Storage)?;
        if encode(&record)?!=raw||row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity
            ||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role||!ids.insert(record.before.attempt.clone())
            ||record.pending()&&!pending_roles.insert(role) {return Err(Error::Storage);}
        output.push(record);
    }Ok(output)
}
pub(super) fn control_replacement_clear(db:&Connection)->Result<(),Error> {
    if control_rows(db)?.iter().any(ControlRecord::pending) {return Err(Error::Pending);}Ok(())
}
pub(super) fn check_free_endless_controls(db:&Connection,owner:&super::super::role_owner::RoleOwner)->Result<(),Error> {
    for row in control_rows(db)? {
        if !row.pending() {continue;}
        let b=&row.before;
        let key=crate::legacy_giftcode::role_digest(b.role.rid,&b.role.server_id).map_err(|_|Error::Storage)?;
        if owner.includes(&b.identity,&key)
            && !(row.state=="wire_entered" && b.kind==ControlKind::Refresh && b.kind.price()==0) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(super) fn control_pending(db:&Connection,owner:&super::super::role_owner::RoleOwner)->Result<(),Error> {
    for row in control_rows(db)? {
        if !row.pending() {continue;}
        let b=&row.before;
        let key=crate::legacy_giftcode::role_digest(b.role.rid,&b.role.server_id).map_err(|_|Error::Storage)?;
        if !owner.includes(&b.identity,&key) {continue;}
        // Dungeon sweeps, ticket draws and daily guild fights do not use arena opponents.
        // Keep the refresh unresolved for arena and all other callers.
        if row.state=="wire_entered" && b.kind==ControlKind::Refresh && b.kind.price()==0
            && (owner.same_day_free_sweep(&b.identity,b.role.rid,&b.role.server_id,b.day)
                || owner.same_day_arena_independent(&b.identity,b.role.rid,&b.role.server_id,b.day))
            && crate::spending::is_full_approval_active() {continue;}
        return Err(Error::Pending);
    }
    Ok(())
}
pub(super) fn control_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    if control_rows(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
pub(crate) struct ControlPermit {journal:Journal,owner:ControlOwner,record:ControlRecord}
impl Journal {
    pub(crate) fn reserve_arena_control(&self,owner:&ControlOwner,mut check:impl FnMut()->Result<(),String>)->Result<ControlPermit,Error> {
        let before=ControlBefore::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server_id)?;
        let record=ControlRecord {before,state:"reserved".into(),version:0,wire:None,ack:None,known:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            check_role_pending(db,self.role_owner.as_ref().ok_or(Error::Proof)?)?;
            super::super::recruit::foreign_arena_for_day(db,self,Some(record.before.day))?;
            if owner.kind()==ControlKind::Buy {
                let gate=crate::spending::Gate::new(owner.path(),owner.account(),owner.channel(),owner.role().rid,&owner.role().server_id,
                    owner.policy().ok_or(Error::Proof)?.clone()).map_err(|_|Error::Proof)?;
                gate.reserve_arena_control_in(db,owner).map_err(|error|match error {
                    crate::spending::Error::Pending=>Error::Pending,crate::spending::Error::Limit|crate::spending::Error::Reserve=>Error::Invalid,_=>Error::Storage})?;
            }
            if !control_schema(db)? {db.execute_batch(CONTROL_SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server_id).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO arena_controls_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            control_rows(db)?;Ok(())
        })?;
        Ok(ControlPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl ControlPermit {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut ControlRecord)->Result<(),Error>)->Result<(),Error> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("journal.control-transition");
        let previous=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;control_rows(db)?;
            if matches!(record.state.as_str(),"handed"|"wire_entered") {
                super::super::recruit::foreign_owned_arena_control(db,&journal,&owner)?;
            }
            if record.before.kind==ControlKind::Buy&&matches!(record.state.as_str(),"complete"|"not_sent") {
                let (state,spent)=if record.state=="complete" {("confirmed",Some(20i64))}else{("cancelled",None)};
                let changed=db.execute("UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=? AND state='pending' AND reserved=20 AND category='other'",
                    params![state,spent,chrono::Utc::now().timestamp(),record.before.attempt,journal.identity]).map_err(|_|Error::Storage)?;
                if changed!=1 {return Err(Error::Changed);}
            }
            record.validate(db)?;
            let changed=db.execute("UPDATE arena_controls_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,previous]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}control_rows(db)?;Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        #[cfg(all(test,windows))]crate::transport::arena235::late_pending_point("control-handed-sql");
        self.change(check,|row| {if row.state!="reserved" {return Err(Error::Changed);}row.state="handed".into();row.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]crate::transport::arena235::late_pending_point("control-wire-sql");
        let owner=self.owner.clone();self.change(move||owner.original(),|row| {
            if row.state!="handed" {return Err(Error::Changed);}row.state="wire_entered".into();row.version=2;
            row.wire=Some(Wire235 {floor,body:body.into(),wire:wire.into()});Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|row| {
            if row.state!="wire_entered" {return Err(Error::Changed);}row.state="ack".into();row.version=3;row.ack=Some(Fact235::capture(packet)?);Ok(())})
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[Value],facts:Value,
        check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|row| {if row.state!="ack" {return Err(Error::Changed);}row.state="complete".into();row.version=5;
            row.known=Some(Known235 {history:history.iter().map(Fact235::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact235::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts});Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|row| {
            if !matches!(row.state.as_str(),"reserved"|"handed") {return Err(Error::Changed);}row.state="not_sent".into();row.version+=1;Ok(())})
    }
}

pub(super) fn other_control_pending(db:&Connection,role:&super::super::role_owner::RoleOwner,owner:&ControlOwner)->Result<(),Error>{
    let expected=ControlBefore::capture(owner)?;
    for row in control_rows(db)?{if row.before.attempt==expected.attempt{if row.before!=expected{return Err(Error::Changed);}}
        else if row.pending()&&role.includes(&row.before.identity,&crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server_id).map_err(|_|Error::Storage)?){return Err(Error::Pending);}}
    Ok(())
}
impl ControlPermit{
    pub(crate) fn socket_current_in(&self,db:&Connection,floor:u64,body:&[u8])->Result<(),Error>{
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        super::super::recruit::foreign_owned_arena_control(db,&self.journal,&self.owner)?;
        let values=control_rows(db)?;let row=values.iter().find(|row|row.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if encode(row)?!=encode(&self.record)?||row.state!="wire_entered"||row.wire.as_ref().is_none_or(|wire|wire.floor!=floor||wire.body!=body){return Err(Error::Changed);}
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()
    }
}

 pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{control_rows(db).map(|_|())}
