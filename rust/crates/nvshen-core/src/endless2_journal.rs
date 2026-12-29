//! Free inventory attempts in the original economic DB; no fabricated diamond entry.
use super::*;
use crate::{codec::Codec,login::{gateway::Role,service::endless2::LOBBY_ORIGIN},transport::{Packet,endless2_native::EndlessOwner},endless2 as domain};
use serde::{Serialize,Deserialize};
use std::collections::BTreeSet;
use rusqlite::OptionalExtension;
const TABLE:&str="endless2_attempts_v1";
const SQL:&str="CREATE TABLE endless2_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
const LIMIT:usize=32*1024*1024;
const LOBBY_SAVED_OPTIONS:&str="savedEndless2";

#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Fact {sequence:u64,command:u16,body:Vec<u8>,data:Value}
impl Fact {
    fn capture(packet:&Packet)->Result<Self,Error> {
        crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|Error::Proof)?,packet).map_err(|_|Error::Proof)?;
        Ok(Self {sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or(Error::Proof)?})
    }
    fn packet(&self)->Result<Packet,Error> {
        let packet=Packet {sequence:self.sequence,command:self.command,body:self.body.clone().into(),tail:Vec::new().into(),data:Some(self.data.clone())};
        crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|Error::Storage)?,&packet).map_err(|_|Error::Storage)?;Ok(packet)
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct StoredRole {rid:u32,server:String,name:String,level:u16}
impl StoredRole {
    fn capture(role:&Role)->Self {Self {rid:role.rid,server:role.server_id.clone(),name:role.name.clone(),level:role.level}}
    fn role(&self)->Role {Role {rid:self.rid,server_id:self.server.clone(),name:self.name.clone(),level:self.level}}
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Before {schema:u8,attempt:String,run:String,identity:String,account:String,channel:String,role:StoredRole,
    day:i64,source:Value,options:Value,derived:Option<Value>,policy:Option<Value>,native:Vec<Fact>,reads:Vec<domain::Read>,snapshot:domain::Snapshot,plan:domain::Plan,body:Vec<u8>}
impl Before {
    fn capture(owner:&EndlessOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let mut source=admission.evidence().map_err(|_|Error::Proof)?;
        let mut options=admission.options().saved().clone();
        let mut derived=admission.options().derived().cloned();
        let schema=if source.get("origin").is_some() {
            // Schema 1 readers replay the effective options directly. Keep the
            // original saved options alongside them without inventing a DailyStep.
            let applied=derived.take().ok_or(Error::Proof)?;
            let evidence=source.get_mut("source").and_then(Value::as_object_mut).ok_or(Error::Proof)?;
            if evidence.get("endless2")!=Some(&options)||evidence.contains_key(LOBBY_SAVED_OPTIONS){return Err(Error::Proof);}
            evidence.insert(LOBBY_SAVED_OPTIONS.into(),options);
            evidence.insert("endless2".into(),applied.clone());
            options=applied;
            1
        }else if source.get("scheduler").is_some(){2}else{1};
        let value=Self {schema,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),
            role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source,options,derived,policy:owner.policy().map(serde_json::to_value).transpose().map_err(|_|Error::Proof)?,
            native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:if owner.plan().phase==domain::Mode::Resume{Vec::new()}else{Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Error::Proof)?}};
        value.validate()?;Ok(value)
    }
    fn validate(&self)->Result<(),Error> {
        if !matches!(self.schema,1|2|3)||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline49.reject1");return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (before,time)=domain::native_snapshot(codec,&self.role.role(),&packets,&self.reads).map_err(|_|Error::Storage)?;
        let options=domain::Options::replay(&self.options,self.derived.as_ref()).map_err(|_|Error::Storage)?;
        if before!=self.snapshot||before.plan(&options,&self.plan.progress).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=if self.plan.phase==domain::Mode::Resume{Vec::new()}else{codec.encode(self.plan.command(),&self.plan.values()).map_err(|_|Error::Storage)?}
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server
            ||self.source["source"]["endless2"]!=self.options {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline57.reject2");return Err(Error::Storage);}
        if self.plan.cost!=0||self.policy.is_some(){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline58.reject3");return Err(Error::Storage);}
        let lobby_saved=self.source["source"].get(LOBBY_SAVED_OPTIONS);
        match (self.schema,self.source.get("origin"),self.source.get("scheduler"),lobby_saved) {
            (1,None,None,None)=>{
                match &self.derived{Some(derived)=>{let daily=&self.source["daily"];if daily["key"]!="endless2"||daily["identity"]!=self.identity||daily["rid"]!=self.role.rid||daily["server"]!=self.role.server||daily["day"]!=self.day||daily["derived"]!=*derived||daily["nonce"]!=self.source["sessionNonce"]{return Err(Error::Storage);}},None=>if !self.source["daily"].is_null(){return Err(Error::Storage);}}
            }
            (1,Some(origin),None,Some(saved)) if origin.as_str()==Some(LOBBY_ORIGIN)&&self.derived.is_none()
                &&self.source["daily"].is_null()&&self.plan.phase==domain::Mode::Daily=>{
                let expected=domain::Options::complete_daily(saved).map_err(|_|Error::Storage)?;
                if expected.derived()!=Some(&self.options){return Err(Error::Storage);}
            }
            (2,None,Some(job),None)=>{
                if self.derived.is_none()||!self.source["daily"].is_null()||self.plan.phase!=domain::Mode::Daily
                    ||job["rid"]!=self.role.rid||job["server"]!=self.role.server
                    ||job["accountId"].as_str().is_none_or(|id|id.is_empty()||id.len()>512)
                    ||job["scheduleId"].as_str().is_none_or(|id|id.is_empty()||id.len()>128)
                    ||job["attempt"].as_str().and_then(|id|uuid::Uuid::parse_str(id).ok()).is_none_or(|id|id.is_nil()){
                    return Err(Error::Storage);
                }
            }
            (3,Some(origin),None,None) if origin.as_str()==Some(LOBBY_ORIGIN)&&self.derived.is_some()
                &&self.source["daily"].is_null()&&self.plan.phase==domain::Mode::Daily=>{},
            _=>return Err(Error::Storage),
        }
        if self.source["sessionNonce"].as_str().is_none_or(|n|!n.starts_with("SessionNonce(")||!n.ends_with(')')){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline60.reject6");return Err(Error::Storage);}
        match (&self.policy,self.plan.cost) {(Some(value),cost) if cost>0=>{let policy:crate::spending::Policy=serde_json::from_value(value.clone()).map_err(|_|Error::Storage)?;
            policy.validate().map_err(|_|Error::Storage)?;if policy.categories[self.plan.category()]<u64::from(cost) {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline62.reject7");return Err(Error::Storage);}},(None,0)=>{},_=>return Err(Error::Storage)}
        Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Wire {floor:u64,body:Vec<u8>,wire:Vec<u8>}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Known {history:Vec<Fact>,after:Vec<Fact>,reads:Vec<domain::Read>,during:Vec<domain::Read>,facts:Value}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {before:Before,state:String,version:u32,wire:Option<Wire>,ack:Option<Fact>,controls:Vec<domain::ControlWire>,known:Option<Known>,
    #[serde(default,skip_serializing_if="Option::is_none")] daily_reset:Option<super::daily_reset::Reset>}
impl Record {
    fn pending(&self)->bool {self.daily_reset.is_none() && !matches!(self.state.as_str(),"complete"|"checked_daily"|"checked_uncredited"|"not_sent")}
    fn daily_ack(&self)->bool {
        self.before.derived.is_some() && self.before.source["daily"]["key"]=="endless2"
            && self.before.plan.phase==domain::Mode::Daily && self.before.plan.cost==0
            && self.ack.as_ref().is_some_and(|ack|ack.command==23901 && ack.data["code"]==1)
            && self.controls.len()<=1 && self.controls.iter().all(|c|c.command==23911 && c.written
                && c.read.as_ref().is_some_and(|r|r.command==23910 && r.floor>=self.ack.as_ref().unwrap().sequence
                    && r.floor<c.trigger && r.through==c.floor))
    }
    fn checked_daily_facts(&self,packets:&[Packet],reads:&[domain::Read])->Result<Value,String>{
        let commands=reads.iter().map(|r|r.command).collect::<Vec<_>>();
        let uncredited=commands==[1199,10400,20060,23900,1199,10500,10501,1199,10502,10503,10300,1199];
        if uncredited && (!self.controls.is_empty() || packets.iter().any(|p|matches!(p.command,20000..=20028|23902|23910))){
            return Err("无尽试炼仍有战斗或增益记录，保留原操作".into());
        }
        if !self.daily_ack() || packets.iter().any(|p|matches!(p.command,23901|23911))
            || !uncredited && commands!=[1199,10400,23900,1199,10500,10501,1199,10502,10503,10300,1199] {
            return Err("无尽原应答或独立查询不完整".into());
        }
        let codec=Codec::bundled().map_err(|_|"无尽查询数据不可用")?;
        let (after,_)=domain::native_snapshot(codec,&self.before.role.role(),packets,reads)?;
        if uncredited {domain::recheck_daily_result(&self.before.snapshot,&after,true)}
        else {domain::recheck_participation(&self.before.snapshot,&after)}
    }
    fn validate_record(&self,_db:&Connection)->Result<(),Error>{self.before.validate()?;let resume=self.before.plan.phase==domain::Mode::Resume;
        if let Some(reset)=&self.daily_reset {
            if self.state!="ack" || !self.daily_ack() {return Err(Error::Proof);}
            reset.check(self.before.role.rid,&self.before.role.server,self.before.day,90018)?;
        }
        let expected=match self.state.as_str(){"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),"wire_entered" if !resume=>(2,true,false,false),"ack" if !resume=>(3,true,true,false),"checked_daily"|"checked_uncredited" if !resume=>(4,true,true,true),"complete"=>(5,!resume,!resume,true),"not_sent" if matches!(self.version,1|2|3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if(self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected||self.controls.len()>16384||matches!(self.state.as_str(),"reserved"|"not_sent")&&!self.controls.is_empty(){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline79.reject8");return Err(Error::Storage);}let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        if !resume&&!self.controls.is_empty()&&!matches!(self.state.as_str(),"ack"|"complete"|"checked_daily"){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline80.reject9");return Err(Error::Storage);}let mut control_keys=BTreeSet::new();for(index,control)in self.controls.iter().enumerate(){domain::validate_control(codec,&self.before.plan,control).map_err(|_|Error::Storage)?;if control.clock_sequence<self.before.native.iter().rev().find(|f|f.command==1199).ok_or(Error::Storage)?.sequence||crate::spending::server_day(i64::from(domain::n(&control.clock_data,"time").map_err(|_|Error::Storage)?)).map_err(|_|Error::Storage)?!=self.before.day||!control_keys.insert((control.trigger,control.command))||!control.written&&index+1!=self.controls.len(){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline80.reject10");return Err(Error::Storage);}}
        if let Some(wire)=&self.wire{let(index,time)=domain::outbound(codec,23901,&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;let previous=self.before.reads.iter().rev().find(|r|crate::transport::needs_signature(r.command)).ok_or(Error::Storage)?;let(old,_)=domain::outbound(codec,previous.command,&previous.wire,&previous.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            if wire.floor!=self.before.native.last().ok_or(Error::Storage)?.sequence||wire.body!=self.before.body||old.checked_add(1)!=Some(index)||time<self.before.snapshot.now||time>=self.before.snapshot.now.checked_add(9).ok_or(Error::Storage)?{#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline82.reject11");return Err(Error::Storage);}}
        if let Some(ack)=&self.ack{ack.packet()?;if ack.command!=23901||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor{#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline83.reject12");return Err(Error::Storage);}}
        if matches!(self.state.as_str(),"checked_daily"|"checked_uncredited") {
            let known=self.known.as_ref().ok_or(Error::Storage)?;
            if (known.facts["participations"]==0)!=(self.state=="checked_uncredited"){return Err(Error::Storage);}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if !known.history.is_empty() || !known.during.is_empty() || self.checked_daily_facts(&packets,&known.reads).map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
        } else if let Some(known)=&self.known{let before=self.before.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;let history=known.history.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;let floor=self.before.native.last().ok_or(Error::Storage)?.sequence;let mut cursor=floor;for p in &history{if cursor.checked_add(1)!=Some(p.sequence){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline84.reject13");return Err(Error::Storage);}cursor=p.sequence;}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;if packets.last().map(|p|p.sequence)!=Some(cursor)||known.after.iter().any(|f|!known.history.contains(f)){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline85.reject14");return Err(Error::Storage);}let(after,time)=domain::native_snapshot(codec,&self.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
            if time<self.before.snapshot.now||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.before.day{#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline86.reject15");return Err(Error::Storage);}let ack=self.ack.as_ref().map(Fact::packet).transpose()?;
            if domain::delivered(codec,&self.before.snapshot,&after,&self.before.plan,ack.as_ref(),&history,floor,&self.controls,&before,&self.before.reads).map_err(|_|Error::Storage)?!=known.facts||known.facts["partial"]!=false{#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline87.reject16");return Err(Error::Storage);}self.validate_wire_chain(codec,known,&history).map_err(|_error|{
                #[cfg(all(test,windows))]
                eprintln!("ENDLESS_CU_JOURNAL phase=validate-original-wire-chain state={}; during={:?}; controls={:?}; reason={_error:?}",self.state,
                    known.during.iter().map(|r|(r.command,r.floor,r.through)).collect::<Vec<_>>(),self.controls.iter().map(|c|(c.command,c.trigger,c.floor,c.written)).collect::<Vec<_>>());
                _error
            })?;
        }Ok(())
    }

}
fn encode<T:Serialize>(value:&T)->Result<String,Error> {
    let raw=serde_json::to_string(value).map_err(|_|Error::Storage)?;if raw.len()>LIMIT {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline93.reject17");return Err(Error::Storage);}Ok(raw)
}
pub(super) fn validate_schema(db:&Connection)->Result<bool,Error> {
    let found:Option<(String,String,String)>=db.query_row("SELECT name,type,sql FROM sqlite_master WHERE name=? COLLATE NOCASE",[TABLE],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((name,kind,sql))=found else{return Ok(false);};if name!=TABLE||kind!="table"||sql!=SQL {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline98.reject18");return Err(Error::Storage);}
    let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?",[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare("PRAGMA index_list(endless2_attempts_v1)").map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_endless2_attempts_v1_1".into(),true,"pk".into(),false)] {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline103.reject19");return Err(Error::Storage);}Ok(true)
}
pub(super) fn check_story_sweep_replacement_clear(db:&Connection)->Result<(),Error> {super::story_sweep::check_replacement_clear(db)}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    if rows(db)?.iter().any(Record::pending) {return Err(Error::Pending);}Ok(())
}
fn rows(db:&Connection)->Result<Vec<Record>,Error> {
    scoped_records(db,None)
}
fn scoped_records(db:&Connection,scope:Option<&super::role_owner::RoleOwner>)->Result<Vec<Record>,Error>{
    if !validate_schema(db)? {return Ok(Vec::new());}
    let mut statement=db.prepare("SELECT id,identity,role_key,record_json FROM endless2_attempts_v1 WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid").map_err(|_|Error::Storage)?;
    let mut query=statement.query(rusqlite::params![scope.map(|o|o.identity()),scope.map(|o|o.role_key())]).map_err(|_|Error::Storage)?;let mut result=Vec::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();let mut runs=BTreeSet::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)? {
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline114.reject20");return Err(Error::Storage);}
        let record:Record=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;
        if record.before.plan.cost==0 {
            super::pure_proof_cache::validate(super::pure_proof_cache::Family::EndlessBattle,&raw,
                ||record.validate_record(db))?;
        }else{record.validate_record(db)?;}
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if encode(&record)?!=raw||row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role
            ||!ids.insert(record.before.attempt.clone())||record.pending()&&!pending.insert(role) {#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline119.reject21");return Err(Error::Storage);}
        if !runs.insert((record.before.identity.clone(),record.before.run.clone())){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline120.reject22");return Err(Error::Storage);}
        result.push(record);
    }Ok(result)
}
pub(super) fn record_daily_reset(db:&Connection,journal:&Journal,day:i64,reset:&super::daily_reset::Reset)->Result<usize,Error>{
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let mut changed=0;
    for mut row in scoped_records(db,Some(owner))? {
        let b=&row.before;
        if !row.pending() || row.state!="ack" || !row.daily_ack() || b.day>=day
            || b.identity!=journal.identity || !owner.matches_role(b.role.rid,&b.role.server)
            || reset.check(b.role.rid,&b.role.server,b.day,90018).is_err() {continue;}
        let original=encode(&row)?;
        row.daily_reset=Some(reset.clone());
        row.validate_record(db)?;
        changed+=db.execute("UPDATE endless2_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
            params![encode(&row)?,row.before.attempt,journal.identity,original]).map_err(|_|Error::Storage)?;
    }
    Ok(changed)
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in scoped_records(db,Some(owner))? {let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
        if row.state=="ack" && row.before.plan.cost==0 && owner.prior_independent_attempt(
            &row.before.identity,row.before.role.rid,&row.before.role.server,row.before.day) {continue;}
        if row.pending()&&owner.includes(&row.before.identity,&role) {return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    if rows(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
/// A typed owner may exclude only its own exact retained Before, never a table.
pub(crate) fn check_other_owned(db:&Connection,journal:&Journal,owner:&EndlessOwner)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let expected=Before::capture(owner)?;
    if owner.path()!=journal.path||expected.identity!=journal.identity||!role.matches_role(expected.role.rid,&expected.role.server){return Err(Error::Proof);}
    for row in scoped_records(db,Some(role))?{
        if row.before.attempt==expected.attempt{if row.before!=expected{return Err(Error::Changed);}}
        else if row.pending()&&role.includes(&row.before.identity,&crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?){return Err(Error::Pending);}
    }Ok(())
}

/// Owns the original same-DB write lock through the actual socket write.
/// It changes no row; all failed/partial socket outcomes retain the wire record.
pub(crate) struct EndlessSocketGuard{db:Connection}
impl Drop for EndlessSocketGuard{fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
/// Other real producers lock and scan this same table at their final socket.
/// No new permission or record is produced by this read/lock boundary.
impl EndlessSocketGuard{pub(crate) fn connection(&self)->&Connection{&self.db}}
impl Journal{
    /// Borrow an existing socket lock when composing another private producer.
    /// All row/foreign validation is executed on that SAME locked connection.
    pub(crate) fn endless2_foreign_socket_current_in(&self,db:&Connection,check:impl FnMut()->Result<(),String>,original:impl FnOnce(&Connection)->Result<(),Error>)->Result<(),Error>{
        self.bossrealm_foreign_socket_current_in(db,check,original)
    }
    pub(crate) fn endless2_foreign_socket_guard(&self,mut check:impl FnMut()->Result<(),String>,original:impl FnOnce(&Connection)->Result<(),Error>)->Result<EndlessSocketGuard,Error>{
        check().map_err(|_|Error::Proof)?;self.checked_paths()?;
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;let held=EndlessSocketGuard{db};

        #[cfg(all(test,windows))]crate::transport::endless2_native::count_reverse_lease();
        self.endless2_foreign_socket_current_in(&held.db,check,original)?;Ok(held)
    }
}

pub(crate) struct EndlessPermit {journal:Journal,owner:EndlessOwner,record:Record}
impl Journal {
    fn daily_endless_record(&self,db:&Connection,day:i64)->Result<Option<Record>,Error> {
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let mut matches=scoped_records(db,Some(owner))?.into_iter().filter(|r| r.before.identity==self.identity && r.before.day==day
            && owner.matches_role(r.before.role.rid,&r.before.role.server) && r.before.plan.phase==domain::Mode::Daily
            && !matches!(r.state.as_str(),"not_sent"|"checked_uncredited"));
        let Some(row)=matches.next() else {return Ok(None)};
        if matches.next().is_some() {return Ok(None);}
        Ok((row.state=="ack" && row.daily_ack()).then_some(row))
    }
    pub(crate) fn daily_endless_ack(&self,day:i64)->Result<Option<String>,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(None);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let row=self.daily_endless_record(&db,day)?;
        self.checked_paths()?;
        Ok(row.map(|r|r.before.attempt))
    }
    pub(crate) fn recheck_daily_endless(&self,day:i64,attempt:&str,packets:&[Packet],reads:&[domain::Read],
        mut check:impl FnMut()->Result<(),String>)->Result<bool,String>{
        let mut reason=None;
        let result=self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db|{
            let mut row=self.daily_endless_record(db,day)?.filter(|r|r.before.attempt==attempt).ok_or(Error::Changed)?;
            let old=encode(&row)?;
            let facts=row.checked_daily_facts(packets,reads).map_err(|why|{reason=Some(why);Error::Proof})?;
            let credited=facts["participations"]==1;
            row.known=Some(Known{history:vec![],after:packets.iter().map(Fact::capture).collect::<Result<_,_>>()?,
                reads:reads.to_vec(),during:vec![],facts});
            row.state=if credited {"checked_daily"}else{"checked_uncredited"}.into();row.version+=1;
            row.validate_record(db)?;
            if db.execute("UPDATE endless2_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&row)?,attempt,self.identity,old]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            if !scoped_records(db,self.role_owner.as_ref())?.iter().any(|r|r.before.attempt==attempt && r.state==row.state){return Err(Error::Changed);}
            Ok(credited)
        });
        result.map_err(|e|reason.unwrap_or_else(||format!("无尽参与账本复核失败：{e}")))
    }
    pub(crate) fn preflight_daily_endless(&self, day:i64)->Result<(),Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(());}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let tx=db.transaction().map_err(|_|Error::Storage)?;
        super::recruit::foreign_endless2(&tx,self,None,day,true)
    }
    pub(crate) fn endless2_pending(&self)->Result<bool,Error> {
        self.checked_paths()?;if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;let tx=db.transaction().map_err(|_|Error::Storage)?;
        let result=if let Some(owner)=&self.role_owner {check_role_pending(&tx,owner)}else{
            #[cfg(test)]
            {check_identity_pending(&tx,&self.identity)}
            #[cfg(not(test))]
            {Err(Error::Proof)}
        };
        self.checked_paths()?;tx.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;
        result.map(|()|false).or_else(|e|if e==Error::Pending {Ok(true)}else{Err(e)})
    }
    pub(crate) fn reserve_endless2(&self,owner:&EndlessOwner,mut check:impl FnMut()->Result<(),String>)->Result<EndlessPermit,Error> {
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record {before,state:"reserved".into(),version:0,wire:None,ack:None,controls:Vec::new(),known:None,daily_reset:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            super::recruit::foreign_endless2(db,self,None,record.before.day,owner.plan().cost==0)?;
            if owner.plan().cost>0 {let admission=owner.admission();let gate=crate::spending::Gate::new(owner.path(),admission.account(),admission.channel(),admission.role().rid,&admission.role().server_id,owner.policy().ok_or(Error::Proof)?.clone()).map_err(|_|Error::Proof)?.with_full_approval(admission.full_approval());
                gate.reserve_endless2_in(db,owner).map_err(|e|if e==crate::spending::Error::Pending {Error::Pending}else{Error::Invalid})?;}
            if !validate_schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO endless2_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            scoped_records(db,self.role_owner.as_ref())?;Ok(())
        })?;Ok(EndlessPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl EndlessPermit {
    pub(crate) fn socket_guard(&self,command:u16,floor:u64,body:&[u8],mut check:impl FnMut()->Result<(),String>)->Result<EndlessSocketGuard,Error>{
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;let held=EndlessSocketGuard{db};
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("blackshop-after-lock",&self.journal.path);
        #[cfg(all(test,windows))]crate::transport::economic_socket_combination::record_lease("endless2");
        // Recheck AFTER acquiring the original DB lock, then scan every domain.
        check().map_err(|_|Error::Proof)?;
        super::recruit::foreign_endless2(&held.db,&self.journal,Some(&self.owner),self.owner.admission().day().map_err(|_|Error::Proof)?,true)?;
        let all=scoped_records(&held.db,self.journal.role_owner.as_ref())?;let row=all.iter().find(|r|r.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if encode(row)?!=encode(&self.record)?{return Err(Error::Changed);}
        if command==23901{
            if row.state!="wire_entered"||row.wire.as_ref().is_none_or(|wire|wire.floor!=floor||wire.body!=body){return Err(Error::Changed);}
        }else{
            let control=row.controls.last().ok_or(Error::Changed)?;
            if control.command!=command||control.floor!=floor||control.body!=body||control.written{return Err(Error::Changed);}
        }
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;check().map_err(|_|Error::Proof)?;
        Ok(held)
    }
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error> {
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        #[cfg(all(test,windows))]
        let cu_change_began=std::time::Instant::now();
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;
            // foreign_endless2 checks the same role rows through check_other_owned.
            if record.state=="not_sent" {
                scoped_records(db,journal.role_owner.as_ref())?;
            } else {
                super::recruit::foreign_endless2(db,&journal,Some(&owner),owner.admission().day().map_err(|_|Error::Proof)?,true)?;
            }
            if record.before.plan.cost>0&&matches!(record.state.as_str(),"complete"|"not_sent") {
                let (state,spent)=if record.state=="complete" {("confirmed",Some(record.known.as_ref().ok_or(Error::Proof)?.facts["diamondSpent"].as_i64().ok_or(Error::Proof)?))}else{("cancelled",None)};
                let changed=db.execute("UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=? AND state='pending' AND reserved=? AND category=?",
                    params![state,spent,chrono::Utc::now().timestamp(),record.before.attempt,journal.identity,record.before.plan.cost,record.before.plan.category()]).map_err(|_|Error::Storage)?;
                if changed!=1 {return Err(Error::Changed);}
            }
            record.validate_record(db).map_err(|_error|{
                #[cfg(all(test,windows))]
                eprintln!("ENDLESS_CU_JOURNAL phase=validate-next-record state={}; version={}; reason={_error:?}",record.state,record.version);
                _error
            })?;
            let changed=db.execute("UPDATE endless2_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}scoped_records(db,journal.role_owner.as_ref())?;Ok(())
        }).map_err(|_error|{
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CU_JOURNAL phase=change-transaction from={} to={}; reason={_error:?}; elapsed_us={}",self.record.state,record.state,cu_change_began.elapsed().as_micros());
            _error
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="reserved" {return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::endless2_native::test_point("wire-sql",&self.owner);
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="handed" {return Err(Error::Changed);}
            record.wire=Some(Wire {floor,body:body.into(),wire:wire.into()});record.state="wire_entered".into();record.version=2;Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="wire_entered" {return Err(Error::Changed);}
            record.ack=Some(Fact::capture(packet)?);record.state="ack".into();record.version=3;Ok(())})
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[domain::Read],during:&[domain::Read],facts:Value,
        check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="ack"&&!(record.before.plan.phase==domain::Mode::Resume&&record.state=="handed") {return Err(Error::Changed);}
            record.known=Some(Known {history:history.iter().map(Fact::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),during:during.to_vec(),facts});
            record.state=if record.known.as_ref().is_some_and(|known|known.facts["partial"]==true) {"partial"}else{"complete"}.into();record.version=5;Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|record| {if !matches!(record.state.as_str(),"reserved"|"handed"|"wire_entered") {return Err(Error::Changed);}
            record.wire=None;record.controls.clear();record.state="not_sent".into();record.version+=1;Ok(())})
    }
}


impl Journal {
    // This is a read-only observation of the exact original owner after a
    // transaction may have committed before its final CURRENT returned an error.
    pub(crate) fn recover_endless2(&self,owner:&EndlessOwner)->Result<Option<EndlessPermit>,Error> {
        owner.journal_current().map_err(|_|Error::Storage)?;
        let expected=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=expected.identity {return Err(Error::Proof);}
        self.check_bound_role(expected.role.rid,&expected.role.server)?;
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(None);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let read=db.transaction().map_err(|_|Error::Storage)?;
        let original=scoped_records(&read,self.role_owner.as_ref())?.into_iter().find(|record|record.before.attempt==expected.attempt);
        if original.as_ref().is_some_and(|record|record.before!=expected) {return Err(Error::Proof);}
        self.checked_paths()?;read.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;
        owner.journal_current().map_err(|_|Error::Storage)?;
        Ok(original.map(|record|EndlessPermit {journal:self.clone(),owner:owner.clone(),record}))
    }
}
impl EndlessPermit {
    pub(crate) fn confirmed_original(&self)->Result<Option<(Value,Value)>,Error> {
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        self.record.validate_record(&db)?;let actual:Option<String>=db.query_row("SELECT record_json FROM endless2_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()) {return Err(Error::Changed);}
        scoped_records(&db,self.journal.role_owner.as_ref())?;drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if !matches!(self.record.state.as_str(),"complete"|"partial") {return Ok(None);}
        let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

impl EndlessPermit{
 pub(crate) fn terminal_original(&self)->Result<bool,Error>{Ok(self.confirmed_original()?.is_some())}
 pub(crate) fn not_sent_original(&self)->Result<bool,Error>{let terminal=self.confirmed_original()?;Ok(terminal.is_none()&&self.record.state=="not_sent")}
 pub(crate) fn confirmed_parts_original(&self)->Result<Option<(Vec<Packet>,Vec<Packet>,Vec<domain::Read>)>,Error>{if self.confirmed_original()?.is_none(){return Ok(None);}let known=self.record.known.as_ref().ok_or(Error::Storage)?;
  Ok(Some((known.history.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.after.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.reads.clone())))}
}

impl EndlessPermit{
    pub(crate) fn controls(&self)->Result<Vec<domain::ControlWire>,Error>{self.owner.original().map_err(|_|Error::Proof)?;Ok(self.record.controls.clone())}
    pub(crate) fn control_wire(&mut self,proof:domain::ControlWire,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
        #[cfg(all(test,windows))]crate::transport::endless2_native::test_point("control-wire-sql",&self.owner);
        self.change(check,|record|{if proof.written||record.before.plan.phase!=domain::Mode::Resume&&record.state!="ack"||record.before.plan.phase==domain::Mode::Resume&&record.state!="handed"||record.controls.last().is_some_and(|c|!c.written){return Err(Error::Changed);}domain::validate_control(Codec::bundled().map_err(|_|Error::Proof)?,&record.before.plan,&proof).map_err(|_|Error::Proof)?;record.controls.push(proof);Ok(())})}
    pub(crate) fn control_written(&mut self,trigger:u64,command:u16,check:impl FnMut()->Result<(),String>)->Result<(),Error>{self.change(check,|record|{let last=record.controls.last_mut().ok_or(Error::Changed)?;if last.trigger!=trigger||last.command!=command||last.written{return Err(Error::Changed);}last.written=true;Ok(())})}
}
impl Record{
    fn validate_wire_chain(&self,codec:&Codec,known:&Known,history:&[Packet])->Result<(),Error>{let previous=self.before.reads.iter().rev().find(|r|crate::transport::needs_signature(r.command)).ok_or(Error::Storage)?;let(old,_)=domain::outbound(codec,previous.command,&previous.wire,&previous.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;let mut signed=std::collections::BTreeMap::<u32,(u64,u32)>::new();
        let mut take=|command:u16,floor:u64,wire:&[u8],body:&[u8]|->Result<(),Error>{if let Some((index,time))=domain::outbound(codec,command,wire,body).map_err(|_|Error::Storage)?{if index<=old||signed.insert(index,(floor,time)).is_some(){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline316.reject23");return Err(Error::Storage);}}Ok(())};
        if let Some(wire)=&self.wire{take(23901,wire.floor,&wire.wire,&wire.body)?;}let mut query_floors=BTreeSet::new();for read in &known.during{if !matches!(read.command,1199|23910)||read.command==23910&&self.before.plan.phase!=domain::Mode::Daily||read.floor>=read.through||!query_floors.insert(read.floor)||read.body!=codec.encode(read.command,&serde_json::json!({})).map_err(|_|Error::Storage)?{#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline317.reject24");return Err(Error::Storage);}let replies=history.iter().filter(|p|p.command==read.command&&p.sequence>read.floor&&p.sequence<=read.through).collect::<Vec<_>>();if replies.len()!=1||!history.iter().any(|p|p.sequence==read.through){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline317.reject25");return Err(Error::Storage);}take(read.command,read.floor,&read.wire,&read.body)?;}
        for read in known.during.iter().filter(|r|r.command==23910){let reply=history.iter().find(|p|p.command==23910&&p.sequence>read.floor&&p.sequence<=read.through).ok_or(Error::Storage)?;let required=domain::first_buff(domain::native(codec,reply).map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?.is_some();let owned=self.controls.iter().filter(|c|c.read.as_ref()==Some(read)&&c.trigger==reply.sequence&&c.command==23911).count();if owned!=usize::from(required){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline318.reject26");return Err(Error::Storage);}}
        for read in &known.reads{take(read.command,read.floor,&read.wire,&read.body)?;}for control in &self.controls{take(control.command,control.floor,&control.wire,&control.body)?;}drop(take);let mut index=old;let mut floor=self.before.native.last().ok_or(Error::Storage)?.sequence;let mut time=self.before.snapshot.now;for(next,(at,stamp))in signed{if index.checked_add(1)!=Some(next)||at<floor||stamp<time{
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CY_CHAIN_REFUSAL branch=journal.CUline319.reject27 previous_index={} next_index={} previous_floor={} next_floor={} previous_stamp={} next_stamp={} index_gap={} floor_regressed={} stamp_regressed={} mode={:?} state={} before_cursor={} before_stamp={}",
                index,next,floor,at,time,stamp,index.checked_add(1)!=Some(next),at<floor,stamp<time,self.before.plan.phase,self.state,self.before.native.last().map_or(0,|fact|fact.sequence),self.before.snapshot.now);
            #[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline319.reject27");return Err(Error::Storage);}index=next;floor=at;time=stamp;}
        // Every owned in-battle clock/Buff query is retained, including reads
        // between the initial source observation and the terminal snapshot.
        let terminal_floor=known.reads.first().ok_or(Error::Storage)?.floor;for packet in history.iter().filter(|p|p.sequence<=terminal_floor&&matches!(p.command,1199|23910)){if packet.command==1199&&!known.during.iter().any(|r|r.command==1199&&packet.sequence>r.floor&&packet.sequence<=r.through){#[cfg(all(test,windows))]eprintln!("ENDLESS_CU_REJECT branch=journal.CUline322.reject28");return Err(Error::Storage);}}
        Ok(())
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}

#[cfg(all(test,windows))]
pub(crate) fn assert_lobby_receipt_readers(db:&Connection) {
    let all=rows(db).unwrap();
    assert_eq!(all.len(),2);
    for mut row in all {
        let before=&mut row.before;
        let mut wrong=before.clone();
        wrong.source["source"][LOBBY_SAVED_OPTIONS]=serde_json::json!({"want":1});
        assert_eq!(wrong.validate(),Err(Error::Storage));

        // Reconstruct the previous lobby writer's exact field layout without
        // changing either persisted row.
        let evidence=before.source["source"].as_object_mut().unwrap();
        let saved=evidence.remove(LOBBY_SAVED_OPTIONS).unwrap();
        evidence.insert("endless2".into(),saved.clone());
        before.schema=3;
        before.derived=Some(std::mem::replace(&mut before.options,saved));
        let decoded:Record=serde_json::from_str(&encode(&row).unwrap()).unwrap();
        decoded.validate_record(db).unwrap();
        assert_eq!(decoded.pending(),row.pending());
    }
}
