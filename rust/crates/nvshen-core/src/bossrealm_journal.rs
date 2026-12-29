//! Free inventory attempts in the original economic DB; no fabricated diamond entry.
use super::*;
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,bossrealm_native::BossrealmOwner},bossrealm as domain};
use serde::{Serialize,Deserialize};
use std::collections::BTreeSet;
use rusqlite::OptionalExtension;
const TABLE:&str="bossrealm_attempts_v1";
const SQL:&str="CREATE TABLE bossrealm_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
const LIMIT:usize=32*1024*1024;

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
    fn capture(owner:&BossrealmOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let schema=if owner.reads().last().is_some_and(|read|read.push.is_some()){3}else{2};
        let value=Self {schema,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),
            role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,options:admission.options().saved().clone(),derived:admission.options().derived().cloned(),policy:owner.policy().map(serde_json::to_value).transpose().map_err(|_|Error::Proof)?,
            native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Error::Proof)?};
        value.validate()?;Ok(value)
    }
    fn validate_reads(&self,reads:&[domain::Read])->Result<(),Error> {
        match self.schema {
            1|2 if reads.iter().all(|read|read.push.is_none())=>Ok(()),
            3=> {
                let (last,earlier)=reads.split_last().ok_or(Error::Storage)?;
                let witness=last.push.as_ref().ok_or(Error::Storage)?;
                if earlier.iter().any(|read|read.push.is_some())
                    ||self.source["sessionNonce"].as_str()!=Some(witness.nonce_text()) {return Err(Error::Storage);}
                Ok(())
            }
            _=>Err(Error::Storage),
        }
    }
    fn validate(&self)->Result<(),Error> {
        self.validate_reads(&self.reads)?;
        if self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (before,time)=domain::native_snapshot(codec,&self.role.role(),&packets,&self.reads).map_err(|_|Error::Storage)?;
        let options=domain::Options::replay(&self.options,self.derived.as_ref()).map_err(|_|Error::Storage)?;
        if before!=self.snapshot||before.plan(&options,&self.plan.progress).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=codec.encode(self.plan.command(),&self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server
            ||self.source["source"]["bossrealm"]!=self.options {return Err(Error::Storage);}
        match &self.derived{Some(derived)=>{let daily=&self.source["daily"];if daily["key"]!="bossrealm"||daily["identity"]!=self.identity||daily["rid"]!=self.role.rid||daily["server"]!=self.role.server||daily["day"]!=self.day||daily["derived"]!=*derived||daily["nonce"]!=self.source["sessionNonce"]{return Err(Error::Storage);}},None=>if !self.source["daily"].is_null(){return Err(Error::Storage);}}
        if self.source["sessionNonce"].as_str().is_none_or(|n|!n.starts_with("SessionNonce(")||!n.ends_with(')')){return Err(Error::Storage);}
        if self.policy.is_some()||self.plan.cost!=0{return Err(Error::Storage);}
        Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Wire {floor:u64,body:Vec<u8>,wire:Vec<u8>}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Known {history:Vec<Fact>,after:Vec<Fact>,reads:Vec<domain::Read>,controls:Vec<domain::Control>,facts:Value}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {before:Before,state:String,version:u32,wire:Option<Wire>,ack:Option<Fact>,#[serde(default,skip_serializing_if="Vec::is_empty")]controls:Vec<DurableControl>,known:Option<Known>,
    #[serde(default,skip_serializing_if="Option::is_none")]recheck:Option<Box<[Fact;4]>>}
impl Record {
    fn check_daily_fight(&self,codec:&Codec,proof:&[Fact;4])->Result<u32,Error>{
        let [panel,idle,repeat,clock]=proof;
        let before=&self.before;
        let original=&before.snapshot;
        let rules=domain::Rules::bundled().map_err(|_|Error::Proof)?;
        let now=clock.data["time"].as_u64().ok_or(Error::Proof)?;
        // The countdown was sampled by 31000, not by the closing clock
        // several seconds later. Use its preceding server clock as the bound.
        let panel_pos=before.native.iter().rposition(|f|f.command==31000).ok_or(Error::Proof)?;
        let sampled=before.native[..panel_pos].iter().rev().find(|f|f.command==1199)
            .and_then(|f|f.data["time"].as_u64()).ok_or(Error::Proof)?;
        let elapsed=now.checked_sub(sampled).ok_or(Error::Proof)?;
        if now<u64::from(original.time) || sampled>u64::from(original.time){return Err(Error::Proof);}
        if before.derived.is_none() || before.plan.phase!=domain::Phase::Fight || before.plan.cost!=0
            || self.ack.as_ref().is_none_or(|a|a.command!=31001||a.data["code"]!=1)
            || proof.windows(2).any(|w|w[0].sequence>=w[1].sequence)
            || idle.packet()?.command!=20030 || idle.data["is_in_combat"]!=0 || clock.packet()?.command!=1199
            || crate::spending::server_day(now as i64).ok()!=Some(before.day)||now>=u64::from(before.plan.expires){return Err(Error::Proof);}
        let first=domain::State::parse(codec,&panel.packet()?,&rules).map_err(|_|Error::Proof)?;
        let last=domain::State::parse(codec,&repeat.packet()?,&rules).map_err(|_|Error::Proof)?;
        if !first.same_state(&last,6){return Err(Error::Proof);}
        let mut expected=original.state.clone();
        expected.num=expected.num.checked_sub(1).ok_or(Error::Proof)?;
        let row=expected.list.iter_mut().find(|r|u32::from(r.id)==before.plan.temple).ok_or(Error::Proof)?;
        let new=last.list.iter().find(|r|r.id==row.id).ok_or(Error::Proof)?;
        let damage=row.hp.checked_sub(new.hp).filter(|d|*d>0).ok_or(Error::Proof)?;
        row.hp=new.hp;
        row.status=if row.hp==0{2}else{1};
        if !expected.same_state(&last,elapsed){return Err(Error::Proof);}
        Ok(damage)
    }
    fn check_daily_claim(&self,codec:&Codec,proof:&[Fact;4])->Result<(),Error>{
        let [panel,wallet,repeat,clock]=proof;
        let before=&self.before;
        let old=&before.snapshot;
        let rules=domain::Rules::bundled().map_err(|_|Error::Proof)?;
        let now=clock.data["time"].as_u64().ok_or(Error::Proof)?;
        let first=domain::State::parse(codec,&panel.packet()?,&rules).map_err(|_|Error::Proof)?;
        let last=domain::State::parse(codec,&repeat.packet()?,&rules).map_err(|_|Error::Proof)?;
        if before.derived.is_none() || before.plan.phase!=domain::Phase::Claim || before.plan.cost!=0
            || self.ack.as_ref().is_some_and(|a|a.command!=31004||a.data["code"]!=1)
            || proof.windows(2).any(|w|w[0].sequence>=w[1].sequence) || !first.same_state(&last,6)
            || clock.packet()?.command!=1199 || now<u64::from(old.time)
            || crate::spending::server_day(now as i64).ok()!=Some(before.day)||now>=u64::from(before.plan.expires){return Err(Error::Proof);}
        let prev=domain::Money{level:old.assets["lev"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Proof)?,
            coin:old.assets["coin"].as_u64().ok_or(Error::Proof)?,gold:old.assets["gold"].as_u64().ok_or(Error::Proof)?,
            red_gold:old.assets["red_gold"].as_u64().ok_or(Error::Proof)?};
        let next=domain::Money::parse(codec,&wallet.packet()?).map_err(|_|Error::Proof)?;
        let pos=before.native.iter().rposition(|f|f.command==31000).ok_or(Error::Proof)?;
        let sampled=before.native[..pos].iter().rev().find(|f|f.command==1199)
            .and_then(|f|f.data["time"].as_u64()).ok_or(Error::Proof)?;
        domain::verify_claim(&old.state,&last,before.plan.action,&prev,&next,&rules,now.checked_sub(sampled).ok_or(Error::Proof)?).map_err(|_|Error::Proof)
    }
    fn pending(&self)->bool {!matches!(self.state.as_str(),"complete"|"not_sent"|"checked_fight"|"checked_claim")}
    fn validate_record(&self,db:&Connection)->Result<(),Error> {
        #[cfg(all(test,windows))]
        let mut failure_r4=crate::bossrealm::cost_r3::failure_phase_r4("journal.validate_record",self.before.plan.command());

        
        #[cfg(all(test,windows))]
        failure_r4.phase("stored-before");
self.before.validate()?;
        #[cfg(all(test,windows))]
        failure_r4.phase("durable-controls");
self.validate_controls()?;
        
        #[cfg(all(test,windows))]
        failure_r4.phase("record-state-shape");
let expected=match self.state.as_str() {"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),
            "checked_fight"=>(4,true,true,false),
            "checked_claim"=>(4,true,self.ack.is_some(),false),
            "wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"complete"|"partial"=>(5,true,true,true),
            "not_sent" if matches!(self.version,1|2|3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        if matches!(self.state.as_str(),"checked_fight"|"checked_claim")!=self.recheck.is_some(){return Err(Error::Storage);}
        if let Some(proof)=&self.recheck{
            if self.state=="checked_claim"{self.check_daily_claim(codec,proof)?;}else{self.check_daily_fight(codec,proof)?;}
        }
        
        #[cfg(all(test,windows))]
        failure_r4.phase("canonical-wire-index-time");
if let Some(wire)=&self.wire {
            let floor=self.before.native.last().ok_or(Error::Storage)?.sequence;
            let (index,time)=domain::outbound(codec,self.before.plan.command(),&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let previous=self.before.reads.iter().rev().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let (old,_)=domain::outbound(codec,previous.command,&previous.wire,&previous.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if wire.floor!=floor||wire.body!=self.before.body||old.checked_add(1)!=Some(index)||u64::from(time)<now||u64::from(time)>=now+9 {return Err(Error::Storage);}
        }
        
        #[cfg(all(test,windows))]
        failure_r4.phase("canonical-ack");
if let Some(ack)=&self.ack {
            ack.packet()?;
            if ack.command!=self.before.plan.command()||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor {return Err(Error::Storage);}
        }
        
        #[cfg(all(test,windows))]
        failure_r4.phase("known-native-result");
if let Some(known)=&self.known {
            self.before.validate_reads(&known.reads)?;
            let ack=self.ack.as_ref().ok_or(Error::Storage)?;
            if known.history.iter().filter(|fact|fact.command==self.before.plan.command()).count()!=1
                ||!known.history.iter().any(|fact|fact==ack) {return Err(Error::Storage);}
            let history=known.history.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let mut cursor=self.wire.as_ref().ok_or(Error::Storage)?.floor;
            for packet in &history {if cursor.checked_add(1)!=Some(packet.sequence) {return Err(Error::Storage);}cursor=packet.sequence;}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if packets.last().map(|packet|packet.sequence)!=Some(cursor)||known.after.iter().any(|fact|!known.history.contains(fact)) {return Err(Error::Storage);}
            let (after,time)=domain::native_snapshot(codec,&self.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
            let before_now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if u64::from(time)<before_now||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.before.day
                ||domain::delivered(codec,&self.before.snapshot,&after,&self.before.plan,&ack.packet()?,&history,self.wire.as_ref().ok_or(Error::Storage)?.floor,&known.controls,domain::Options::replay(&self.before.options,self.before.derived.as_ref()).map_err(|_|Error::Storage)?.skip,&known.reads,&self.before.reads).map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
            let partial=known.facts.get("partial").and_then(Value::as_bool).ok_or(Error::Storage)?;
            if (self.state=="partial")!=partial||partial {return Err(Error::Storage);}
            if matches!(self.before.schema,2|3){let native=known.controls.iter().filter(|control|control.trigger>0).collect::<Vec<_>>();if native.len()!=self.controls.len(){return Err(Error::Storage);}for(control,durable)in native.iter().zip(&self.controls){if !durable.written||*control!=&durable.control||!known.history.iter().any(|packet|packet==&durable.trigger){return Err(Error::Storage);}}}
        }

        
        #[cfg(all(test,windows))]
        failure_r4.success();
Ok(())
    }
}
fn encode<T:Serialize>(value:&T)->Result<String,Error> {
    let raw=serde_json::to_string(value).map_err(|_|Error::Storage)?;if raw.len()>LIMIT {return Err(Error::Storage);}Ok(raw)
}
pub(super) fn validate_schema(db:&Connection)->Result<bool,Error> {
    let found:Option<(String,String,String)>=db.query_row("SELECT name,type,sql FROM sqlite_master WHERE name=? COLLATE NOCASE",[TABLE],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((name,kind,sql))=found else{return Ok(false);};if name!=TABLE||kind!="table"||sql!=SQL {return Err(Error::Storage);}
    let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?",[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare("PRAGMA index_list(bossrealm_attempts_v1)").map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_bossrealm_attempts_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}Ok(true)
}
pub(super) fn check_story_sweep_replacement_clear(db:&Connection)->Result<(),Error> {super::story_sweep::check_replacement_clear(db)}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    if rows(db)?.iter().any(Record::pending) {return Err(Error::Pending);}Ok(())
}
fn rows(db:&Connection)->Result<Vec<Record>,Error> {
    scoped_records(db,None)
}
fn scoped_records(db:&Connection,scope:Option<&super::role_owner::RoleOwner>)->Result<Vec<Record>,Error>{
        #[cfg(all(test,windows))]
        let mut failure_r4=crate::bossrealm::cost_r3::failure_phase_r4("journal.rows",0);

    
        #[cfg(all(test,windows))]
        failure_r4.phase("exact-schema");
if !validate_schema(db)? {#[cfg(all(test,windows))]failure_r4.success();return Ok(Vec::new());}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("read-original-rows");
let mut statement=db.prepare("SELECT id,identity,role_key,record_json FROM bossrealm_attempts_v1 WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid").map_err(|_|Error::Storage)?;
    let mut query=statement.query(rusqlite::params![scope.map(|o|o.identity()),scope.map(|o|o.role_key())]).map_err(|_|Error::Storage)?;let mut result=Vec::<Record>::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();let mut chains=std::collections::BTreeMap::<(String,String),(domain::Progress,Option<usize>)>::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)? {
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT {return Err(Error::Storage);}
        
        #[cfg(all(test,windows))]
        failure_r4.phase("decode-canonical-record");
let record:Record=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]
        failure_r4.phase("validate-original-record");
record.validate_record(db)?;
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        
        #[cfg(all(test,windows))]
        failure_r4.phase("canonical-identity-and-raw");
if encode(&record)?!=raw||row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role
            ||!ids.insert(record.before.attempt.clone())||record.pending()&&!pending.insert(role) {return Err(Error::Storage);}
        
        #[cfg(all(test,windows))]
        failure_r4.phase("original-run-chain");
let chain=chains.entry((record.before.identity.clone(),record.before.run.clone())).or_insert_with(||(domain::Progress::default(),None));
        if record.before.plan.progress!=chain.0 {return Err(Error::Storage);}
        if let Some(index)=chain.1 {
            let previous=result[index].known.as_ref().ok_or(Error::Storage)?;
            if previous.after!=record.before.native
                ||previous.reads.last().and_then(|r|r.push.as_ref())!=record.before.reads.last().and_then(|r|r.push.as_ref()) {return Err(Error::Storage);}
        }
        
        #[cfg(all(test,windows))]
        failure_r4.phase("advance-original-confirmed-prefix");
if record.state=="complete"{let known=record.known.as_ref().ok_or(Error::Storage)?;let facts=&known.facts;
            chain.0.fights=chain.0.fights.checked_add(facts["fights"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.claims=chain.0.claims.checked_add(facts["claims"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            
            if record.before.plan.phase!=domain::Phase::Claim&&facts["done"]==1{chain.0.visited.insert(record.before.plan.temple);}chain.1=Some(result.len());}
        result.push(record);
    }
        #[cfg(all(test,windows))]
        failure_r4.success();
Ok(result)
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in scoped_records(db,Some(owner))? {let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
        if row.pending()&&owner.includes(&row.before.identity,&role) {return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    if rows(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
/// Only the sealed typed owner may exclude this exact original native before.
/// All rows are decoded and replayed before any role/identity filter is applied.
pub(crate) fn check_owned_pending(db:&Connection,journal:&Journal,owner:&BossrealmOwner)->Result<(),Error> {
    let expected=Before::capture(owner)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if journal.path!=owner.path()||journal.identity!=expected.identity||!role.matches_role(expected.role.rid,&expected.role.server){return Err(Error::Proof);}
    let mut found=false;
    for row in rows(db)? {
        if row.before.attempt==expected.attempt {
            if row.before!=expected||found{return Err(Error::Changed);}found=true;
        }else if row.pending()&&role.includes(&row.before.identity,&crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?) {
            return Err(Error::Pending);
        }
    }
    if !found{return Err(Error::Changed);}Ok(())
}
pub(crate) struct BossrealmPermit {journal:Journal,owner:BossrealmOwner,record:Record}
impl Journal {
    pub(crate) fn daily_boss_claim_pending(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        Ok(rows(&db)?.iter().any(|r|r.before.identity==self.identity && r.before.day==day
            && matches!(r.state.as_str(),"wire_entered"|"ack") && r.before.plan.phase==domain::Phase::Claim && r.before.plan.cost==0))
    }
    pub(crate) fn settle_daily_boss(&self,day:i64,packets:&[Packet;4],mut current:impl FnMut()->Result<(),String>)->Result<u32,Error>{
        let proof=Box::new([Fact::capture(&packets[0])?,Fact::capture(&packets[1])?,Fact::capture(&packets[2])?,Fact::capture(&packets[3])?]);
        self.recruit_database(TransactionBehavior::Immediate,||current().map_err(|_|Error::Changed),|db|{
            let mut record=rows(db)?.into_iter().find(|r|r.before.identity==self.identity && r.before.day==day
                && r.before.plan.cost==0 && ((r.state=="ack" && r.before.plan.phase==domain::Phase::Fight)
                    ||(matches!(r.state.as_str(),"wire_entered"|"ack") && r.before.plan.phase==domain::Phase::Claim))).ok_or(Error::Pending)?;
            self.check_bound_role(record.before.role.rid,&record.before.role.server)?;
            let raw=encode(&record)?;
            let damage=if record.before.plan.phase==domain::Phase::Fight{
                record.state="checked_fight".into();
                record.check_daily_fight(Codec::bundled().map_err(|_|Error::Proof)?,&proof)?
            }else{
                record.state="checked_claim".into();
                0
            };
            record.version=4;
            record.recheck=Some(proof);
            record.validate_record(db)?;
            if db.execute("UPDATE bossrealm_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,self.identity,raw]).map_err(|_|Error::Storage)?!=1{return Err(Error::Changed);}
            rows(db)?;
            Ok(damage)
        })
    }
    pub(crate) fn bossrealm_pending(&self)->Result<bool,Error> {
        self.bossrealm_read_obstruction(false)
    }
    pub(crate) fn bossrealm_start_blocked_with_approval(&self, full_approval: bool) -> Result<bool, Error> {
        if full_approval {
            self.checked_paths()?;
            if self.path.try_exists().map_err(|_| Error::Storage)? {
                let mut db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| Error::Storage)?;
                db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
                let tx = db.transaction().map_err(|_| Error::Storage)?;
                let _ = rows(&tx)?;
                self.checked_paths()?;
                tx.rollback().map_err(|_| Error::Storage)?;
                self.checked_paths()?;
            }
            return Ok(false);
        }
        self.bossrealm_start_blocked()
    }
    pub(crate) fn bossrealm_start_blocked(&self)->Result<bool,Error> {
        if crate::spending::is_full_approval_active() {
            return self.bossrealm_start_blocked_with_approval(true);
        }
        self.bossrealm_read_obstruction(true)
    }
    fn bossrealm_read_obstruction(&self,include_foreign:bool)->Result<bool,Error> {
        self.checked_paths()?;if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;let tx=db.transaction().map_err(|_|Error::Storage)?;
        // This provisional date only admits reading the server. No write uses the local clock.
        let result=if include_foreign {let day=crate::spending::server_day(chrono::Utc::now().timestamp()).map_err(|_|Error::Proof)?;super::recruit::foreign_bossrealm(&tx,self,None,day)}
        else if let Some(owner)=&self.role_owner {check_role_pending(&tx,owner)}else{
            #[cfg(test)]
            {check_identity_pending(&tx,&self.identity)}
            #[cfg(not(test))]
            {Err(Error::Proof)}
        };
        self.checked_paths()?;tx.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;
        result.map(|()|false).or_else(|e|if e==Error::Pending {Ok(true)}else{Err(e)})
    }
    pub(crate) fn reserve_bossrealm(&self,owner:&BossrealmOwner,mut check:impl FnMut()->Result<(),String>)->Result<BossrealmPermit,Error> {
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record {before,state:"reserved".into(),version:0,wire:None,ack:None,controls:Vec::new(),known:None,recheck:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            if owner.plan().cost!=0{return Err(Error::Proof)}
            super::recruit::foreign_bossrealm(db,self,None,owner.admission().day().map_err(|_|Error::Proof)?)?;
            if !validate_schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO bossrealm_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            rows(db)?;Ok(())
        })?;Ok(BossrealmPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl BossrealmPermit {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error> {
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;rows(db)?;
            if record.state!="not_sent" {
                super::recruit::foreign_bossrealm(db,&journal,Some(&owner),owner.admission().day().map_err(|_|Error::Proof)?)?;
            }
            record.validate_record(db)?;
            let changed=db.execute("UPDATE bossrealm_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}rows(db)?;Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="reserved" {return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::bossrealm_native::test_point("wire-sql",&self.owner);
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="handed" {return Err(Error::Changed);}
            record.wire=Some(Wire {floor,body:body.into(),wire:wire.into()});record.state="wire_entered".into();record.version=2;Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="wire_entered" {return Err(Error::Changed);}
            record.ack=Some(Fact::capture(packet)?);record.state="ack".into();record.version=3;Ok(())})
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[domain::Read],controls:&[domain::Control],facts:Value,
        check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="ack" {return Err(Error::Changed);}
            record.known=Some(Known {history:history.iter().map(Fact::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),controls:controls.to_vec(),facts});
            record.state=if record.known.as_ref().is_some_and(|known|known.facts["partial"]==true) {"partial"}else{"complete"}.into();record.version=5;Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|record| {if !matches!(record.state.as_str(),"reserved"|"handed"|"wire_entered") {return Err(Error::Changed);}
            record.wire=None;record.state="not_sent".into();record.version+=1;Ok(())})
    }
}

/// Test-only observations of the actual existing journal entry fences. A real
/// native donor must already own any pending row; this returns no authority.
#[cfg(all(test,windows))]
pub(crate) fn existing_foreign_fences_fixture(path:&std::path::Path,identity:&str,rid:u32,server:&str)->Result<std::collections::BTreeMap<&'static str,bool>,Error> {
    let journal=Journal::for_role(path,identity,rid,server)?;
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
    let mut result=std::collections::BTreeMap::new();
    result.insert("arena",super::arena235::check_role_pending(&db,owner)==Err(Error::Pending));
    result.insert("recruit",super::recruit::check_role_reservation(&db,owner)==Err(Error::Pending));
    result.insert("stonedun",super::stonedun::check_journal_reservation(&db,&journal)==Err(Error::Pending));
    result.insert("replacement",check_replacement_clear(&db)==Err(Error::Pending));
    Ok(result)
}


impl Journal {
    // This is a read-only observation of the exact original owner after a
    // transaction may have committed before its final CURRENT returned an error.
    pub(crate) fn recover_bossrealm(&self,owner:&BossrealmOwner)->Result<Option<BossrealmPermit>,Error> {
        owner.journal_current().map_err(|_|Error::Storage)?;
        let expected=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=expected.identity {return Err(Error::Proof);}
        self.check_bound_role(expected.role.rid,&expected.role.server)?;
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(None);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let read=db.transaction().map_err(|_|Error::Storage)?;
        let original=rows(&read)?.into_iter().find(|record|record.before.attempt==expected.attempt);
        if original.as_ref().is_some_and(|record|record.before!=expected) {return Err(Error::Proof);}
        self.checked_paths()?;read.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;
        owner.journal_current().map_err(|_|Error::Storage)?;
        Ok(original.map(|record|BossrealmPermit {journal:self.clone(),owner:owner.clone(),record}))
    }
}
impl BossrealmPermit {
    pub(crate) fn confirmed_original(&self)->Result<Option<(Value,Value)>,Error> {
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        self.record.validate_record(&db)?;let actual:Option<String>=db.query_row("SELECT record_json FROM bossrealm_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()) {return Err(Error::Changed);}
        rows(&db)?;drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if !matches!(self.record.state.as_str(),"complete"|"partial") {return Ok(None);}
        let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

impl BossrealmPermit {pub(crate) fn terminal_original(&self)->Result<bool,Error>{Ok(self.confirmed_original()?.is_some())}
 pub(crate) fn not_sent_original(&self)->Result<bool,Error>{let terminal=self.confirmed_original()?;Ok(terminal.is_none()&&self.record.state=="not_sent")}
 pub(crate) fn confirmed_parts_original(&self)->Result<Option<(Vec<Packet>,Vec<Packet>,Vec<domain::Read>,Vec<domain::Control>)>,Error>{if self.confirmed_original()?.is_none(){return Ok(None);}let known=self.record.known.as_ref().ok_or(Error::Storage)?;Ok(Some((known.history.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.after.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.reads.clone(),known.controls.clone())))}}


#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct DurableControl{control:domain::Control,trigger:Fact,written:bool}
impl Record{
 fn validate_controls(&self)->Result<(),Error>{if self.before.schema==1&&!self.controls.is_empty()||self.controls.len()>8192||!self.controls.is_empty()&&(!matches!(self.state.as_str(),"ack"|"complete"|"checked_fight")||self.before.plan.phase!=domain::Phase::Fight){return Err(Error::Storage);}let codec=Codec::bundled().map_err(|_|Error::Storage)?;let mut seen=BTreeSet::new();let mut floor=self.before.native.last().ok_or(Error::Storage)?.sequence;
  if !self.controls.is_empty()&&self.ack.as_ref().is_none_or(|ack|ack.data["code"]!=1){return Err(Error::Storage);}for(index,proof)in self.controls.iter().enumerate(){domain::validate_owned_control(codec,&self.before.snapshot,&proof.control,&proof.trigger.packet()?).map_err(|_|Error::Storage)?;if proof.control.trigger<=self.before.native.last().ok_or(Error::Storage)?.sequence||proof.control.floor<floor||!seen.insert((proof.control.trigger,proof.control.command))||!proof.written&&index+1!=self.controls.len(){return Err(Error::Storage);}floor=proof.control.floor;}
  Ok(())
 }
}
impl BossrealmPermit{
 pub(crate) fn control_wire(&mut self,control:&domain::Control,packet:&Packet,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
  #[cfg(all(test,windows))]crate::transport::bossrealm_native::test_point("control-wire-sql",&self.owner);
  let trigger=Fact::capture(packet)?;let control=control.clone();self.change(check,|record|{if !matches!(record.before.schema,2|3)||record.state!="ack"||record.before.plan.phase!=domain::Phase::Fight||record.controls.last().is_some_and(|proof|!proof.written){return Err(Error::Changed);}record.controls.push(DurableControl{control,trigger,written:false});Ok(())})
 }
 pub(crate) fn control_written(&mut self,control:&domain::Control,check:impl FnMut()->Result<(),String>)->Result<(),Error>{let control=control.clone();self.change(check,|record|{let proof=record.controls.last_mut().ok_or(Error::Changed)?;if proof.control!=control||proof.written{return Err(Error::Changed);}proof.written=true;Ok(())})}
}
/// Test-only canonical legacy serialization of already validated real native
/// evidence. It returns bytes, never an owner, permit, fact or sender.
#[cfg(all(test,windows))]
pub(crate) fn legacy_schema1_fixture(raw:&str,db:&Connection)->Result<String,Error>{let mut record:Record=serde_json::from_str(raw).map_err(|_|Error::Storage)?;record.validate_record(db)?;record.before.schema=1;record.controls.clear();record.validate_record(db)?;encode(&record)}

/// One unchanged original SQLite connection excludes other writers through
/// the actual socket write. It changes no row and always rolls back on drop.
pub(crate) struct BossrealmSocketGuard {db:Connection}
impl Drop for BossrealmSocketGuard {fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
impl BossrealmSocketGuard {pub(crate) fn connection(&self)->&Connection {&self.db}}
impl Journal {
    /// Foreign typed producers keep their own owner/row checks. This lease adds
    /// the Boss table on the same original connection without scanning their
    /// own pending row as foreign or creating any mutation authority.
    pub(crate) fn bossrealm_foreign_socket_current_in(&self,db:&Connection,mut check:impl FnMut()->Result<(),String>,original:impl FnOnce(&Connection)->Result<(),Error>)->Result<(),Error>{
        check().map_err(|_|Error::Proof)?;self.checked_paths()?;
        let role=self.role_owner.as_ref().ok_or(Error::Proof)?;
        check_role_pending(db,role)?;
        super::endless2::check_role_pending(db,role)?;
        super::blackshop::check_role_pending(db,role)?;
        super::guildsecret::check_role_pending(db,role)?;
        super::interstellar::check_role_pending(db,role)?;
        original(db)?;
        check().map_err(|_|Error::Proof)?;self.checked_paths()
    }
    pub(crate) fn bossrealm_foreign_socket_guard(&self,mut check:impl FnMut()->Result<(),String>,original:impl FnOnce(&Connection)->Result<(),Error>)->Result<BossrealmSocketGuard,Error>{
        check().map_err(|_|Error::Proof)?;self.checked_paths()?;
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        let guard=BossrealmSocketGuard{db};
        #[cfg(all(test,windows))]{crate::transport::endless2_native::count_reverse_lease();crate::transport::economic_socket_combination::record_lease("reverse");}
        self.bossrealm_foreign_socket_current_in(&guard.db,check,original)?;Ok(guard)
    }
}
impl BossrealmPermit {
    pub(crate) fn socket_guard(&self,command:u16,floor:u64,body:&[u8],control:Option<&domain::Control>,mut check:impl FnMut()->Result<(),String>)->Result<BossrealmSocketGuard,Error> {
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        let guard=BossrealmSocketGuard{db};
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("blackshop-after-lock",&self.journal.path);
        #[cfg(all(test,windows))]crate::transport::economic_socket_combination::record_lease("bossrealm");
        // BEGIN may wait; scan foreign modules and the exact same original row
        // only after the database writer lock has actually been acquired.
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        super::recruit::foreign_bossrealm(&guard.db,&self.journal,Some(&self.owner),self.owner.admission().day().map_err(|_|Error::Proof)?)?;
        let values=rows(&guard.db)?;
        let actual=values.iter().find(|row|row.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if actual.before!=Before::capture(&self.owner)?||encode(actual)?!=encode(&self.record)? {return Err(Error::Changed);}
        if let Some(control)=control {
            let proof=actual.controls.last().ok_or(Error::Changed)?;
            if !matches!(actual.before.schema,2|3)||actual.state!="ack"||actual.before.plan.phase!=domain::Phase::Fight||proof.control!=*control||proof.written
                ||control.command!=command||control.floor!=floor||control.through!=floor||control.body!=body {return Err(Error::Changed);}
        }else {
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||actual.before.plan.command()!=command||wire.floor!=floor||wire.body!=body {return Err(Error::Changed);}
        }
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        Ok(guard)
    }
}

#[cfg(all(test,windows))]
impl BossrealmPermit{pub(crate) fn diagnostic_state_r4(&self)->&str{&self.record.state}}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
