//! Free inventory attempts in the original economic DB; no fabricated diamond entry.
use super::*;
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,guildsecret_native::GuildsecretOwner},guildsecret as domain};
use serde::{Serialize,Deserialize};
use std::collections::BTreeSet;
use rusqlite::OptionalExtension;
const TABLE:&str="guildsecret_attempts_v1";
const SQL:&str="CREATE TABLE guildsecret_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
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
    fn capture(owner:&GuildsecretOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let value=Self {schema:2,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),
            role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,options:admission.options().saved().clone(),derived:admission.options().derived().cloned(),policy:owner.policy().map(serde_json::to_value).transpose().map_err(|_|Error::Proof)?,
            native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Error::Proof)?};
        value.validate()?;Ok(value)
    }
    fn validate(&self)->Result<(),Error> {
        if self.schema!=2||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (before,time)=domain::native_snapshot(codec,&self.role.role(),&packets,&self.reads).map_err(|_|Error::Storage)?;
        let options=domain::Options::replay(&self.options,self.derived.as_ref()).map_err(|_|Error::Storage)?;
        if before!=self.snapshot||before.plan(&options,&self.plan.progress).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=codec.encode(self.plan.command(),&self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server
            ||self.source["source"]["guildsecret"]!=self.options {return Err(Error::Storage);}
        match &self.derived{Some(derived)=>{let daily=&self.source["daily"];if daily["key"]!="guildsecret"||daily["identity"]!=self.identity||daily["rid"]!=self.role.rid||daily["server"]!=self.role.server||daily["day"]!=self.day||daily["derived"]!=*derived||daily["nonce"]!=self.source["sessionNonce"]{return Err(Error::Storage);}},None=>if !self.source["daily"].is_null(){return Err(Error::Storage);}}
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
struct Record {before:Before,state:String,version:u32,wire:Option<Wire>,ack:Option<Fact>,#[serde(default,skip_serializing_if="Vec::is_empty")]controls:Vec<DurableControl>,known:Option<Known>}
impl Record {
    fn pending(&self)->bool {!matches!(self.state.as_str(),"complete"|"not_sent")}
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
            "wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"complete"|"partial"=>(5,true,true,true),
            "not_sent" if matches!(self.version,1|2|3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        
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
            if self.before.schema==2{let native=known.controls.iter().filter(|control|control.trigger>0).collect::<Vec<_>>();if native.len()!=self.controls.len(){return Err(Error::Storage);}for(control,durable)in native.iter().zip(&self.controls){if !durable.written||*control!=&durable.control||!known.history.iter().any(|packet|packet==&durable.trigger){return Err(Error::Storage);}}}
        }

        
        #[cfg(all(test,windows))]
        failure_r4.success();
Ok(())
    }
}
fn encode<T:Serialize>(value:&T)->Result<String,Error> {
    let raw=serde_json::to_string(value).map_err(|_|Error::Storage)?;if raw.len()>LIMIT {return Err(Error::Storage);}Ok(raw)
}
pub(super) fn validate_schema(db:&Connection)->Result<bool,Error> {validate_schema_at(db,"main")}
fn validate_schema_at(db:&Connection,schema:&str)->Result<bool,Error> {
    if !matches!(schema,"main"|"guildsecret_economic"){return Err(Error::Storage);}
    let found:Option<(String,String,String)>=db.query_row(&format!("SELECT name,type,sql FROM {schema}.sqlite_master WHERE name=? COLLATE NOCASE"),[TABLE],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((name,kind,sql))=found else{return Ok(false);};if name!=TABLE||kind!="table"||sql!=SQL {return Err(Error::Storage);}
    let triggers:u32=db.query_row(&format!("SELECT COUNT(*) FROM {schema}.sqlite_master WHERE type='trigger' AND tbl_name=?"),[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare(&format!("PRAGMA {schema}.index_list(guildsecret_attempts_v1)")).map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_guildsecret_attempts_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}Ok(true)
}
pub(super) fn check_story_sweep_replacement_clear(db:&Connection)->Result<(),Error> {super::story_sweep::check_replacement_clear(db)}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    if rows(db)?.iter().any(Record::pending) {return Err(Error::Pending);}Ok(())
}
fn rows(db:&Connection)->Result<Vec<Record>,Error> {rows_at(db,"main")}
fn rows_at(db:&Connection,schema:&str)->Result<Vec<Record>,Error> {
        #[cfg(all(test,windows))]
        let mut failure_r4=crate::bossrealm::cost_r3::failure_phase_r4("journal.rows",0);

    
        #[cfg(all(test,windows))]
        failure_r4.phase("exact-schema");
if !validate_schema_at(db,schema)? {#[cfg(all(test,windows))]failure_r4.success();return Ok(Vec::new());}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("read-original-rows");
let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {schema}.guildsecret_attempts_v1 ORDER BY rowid")).map_err(|_|Error::Storage)?;
    let mut query=statement.query([]).map_err(|_|Error::Storage)?;let mut result=Vec::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();let mut chains=std::collections::BTreeMap::<(String,String),(domain::Progress,Option<(Vec<Fact>,domain::Snapshot,Vec<domain::Read>)>,Value)>::new();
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
let mut initial=domain::Progress::default();initial.claim_pool=record.before.snapshot.state_start.awards(domain::Rules::bundled().map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?.iter().map(|award|award.number).collect();let chain=chains.entry((record.before.identity.clone(),record.before.run.clone())).or_insert((initial,None,record.before.source.clone()));
        if record.before.plan.progress!=chain.0||record.before.source!=chain.2{return Err(Error::Storage);}
        if let Some((previous,observed,previous_reads))=&chain.1{if previous!=&record.before.native{
            // A future fight may need a fresh full roster after the preceding
            // action has already committed. Require a genuine later closed
            // observation; never reinterpret an arbitrary snapshot as its edge.
            let first=record.before.native.first().ok_or(Error::Storage)?.sequence;
            if first<=previous.last().ok_or(Error::Storage)?.sequence||record.before.snapshot.time<observed.time{return Err(Error::Storage);}
            observed.state.same_cycle(&record.before.snapshot.state_start).map_err(|_|Error::Storage)?;
            let next=&record.before.snapshot.state_start;
            if next.count!=observed.state.count||next.dps!=observed.state.dps||next.last_buy_time!=observed.state.last_buy_time||next.progress_reward!=observed.state.progress_reward||next.hp>observed.state.hp
                ||observed.guild["gid"]!=record.before.snapshot.guild["gid"]||observed.guild["gsrv_id"]!=record.before.snapshot.guild["gsrv_id"]{return Err(Error::Storage);}
            let codec=Codec::bundled().map_err(|_|Error::Storage)?;
            let old=previous_reads.iter().rev().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let first=record.before.reads.iter().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let(old,_)=domain::outbound(codec,old.command,&old.wire,&old.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let(first,_)=domain::outbound(codec,first.command,&first.wire,&first.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            if old.checked_add(1)!=Some(first){return Err(Error::Storage);}
        }}
        
        #[cfg(all(test,windows))]
        failure_r4.phase("advance-original-confirmed-prefix");
if record.state=="complete"{let known=record.known.as_ref().ok_or(Error::Storage)?;let facts=&known.facts;
            chain.0.fights=chain.0.fights.checked_add(facts["fights"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.claims=chain.0.claims.checked_add(facts["claims"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.sweeps=chain.0.sweeps.checked_add(facts["sweeps"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.opens=chain.0.opens.checked_add(facts["opens"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            match record.before.plan.phase{
                domain::Phase::Claim=>chain.0.claim_pool.retain(|number|*number!=record.before.plan.number),
                domain::Phase::Open=>chain.0.claim_pool.clear(),
                domain::Phase::Fight|domain::Phase::Sweep=>{
                    let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
                    let(after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
                    chain.0.claim_pool=after.state_start.awards(domain::Rules::bundled().map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?.iter().map(|award|award.number).collect();
                }
            }
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let(after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
            chain.1=Some((known.after.clone(),after,known.reads.clone()));}
        result.push(record);
    }
        #[cfg(all(test,windows))]
        failure_r4.success();
Ok(result)
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in rows(db)? {let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
        if row.pending()&&owner.includes(&row.before.identity,&role) {return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    if rows(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
/// Only the sealed typed owner may exclude this exact original native before.
/// All rows are decoded and replayed before any role/identity filter is applied.
pub(crate) fn check_owned_pending(db:&Connection,journal:&Journal,owner:&GuildsecretOwner)->Result<(),Error> {
    let expected=Before::capture(owner)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if journal.path!=owner.path()||journal.identity!=expected.identity||!role.matches_role(expected.role.rid,&expected.role.server){return Err(Error::Proof);}
    let mut found=false;
    for row in rows(db)? {
        if row.before.attempt==expected.attempt {
            if row.before!=expected||found{return Err(Error::Changed);}found=true;
        }else if row.pending()&&(role.includes(&row.before.identity,&crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?)
            ||row.before.plan.phase==domain::Phase::Open&&row.before.snapshot.guild["gid"]==expected.snapshot.guild["gid"]&&row.before.snapshot.guild["gsrv_id"]==expected.snapshot.guild["gsrv_id"]) {
            return Err(Error::Pending);
        }
    }
    if !found{return Err(Error::Changed);}Ok(())
}
pub(crate) struct GuildsecretPermit {journal:Journal,owner:GuildsecretOwner,record:Record}
impl Journal {
    pub(crate) fn guildsecret_pending(&self)->Result<bool,Error> {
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
    pub(crate) fn reserve_guildsecret(&self,owner:&GuildsecretOwner,mut check:impl FnMut()->Result<(),String>)->Result<GuildsecretPermit,Error> {
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record {before,state:"reserved".into(),version:0,wire:None,ack:None,controls:Vec::new(),known:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            super::recruit::foreign_guildsecret(db,self,None)?;
            for pending in rows(db)?{if pending.pending()&&pending.before.plan.phase==domain::Phase::Open
                &&pending.before.snapshot.guild["gid"]==record.before.snapshot.guild["gid"]&&pending.before.snapshot.guild["gsrv_id"]==record.before.snapshot.guild["gsrv_id"]{return Err(Error::Pending);}}
            if !validate_schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO guildsecret_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            rows(db)?;Ok(())
        })?;Ok(GuildsecretPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl GuildsecretPermit {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error> {
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;rows(db)?;
            if record.state!="not_sent" {
                super::recruit::foreign_guildsecret(db,&journal,Some(&owner))?;
            }
            record.validate_record(db)?;
            let changed=db.execute("UPDATE guildsecret_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}rows(db)?;Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="reserved" {return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::guildsecret_native::test_point("wire-sql",&self.owner);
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
    pub(crate) fn recover_guildsecret(&self,owner:&GuildsecretOwner)->Result<Option<GuildsecretPermit>,Error> {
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
        Ok(original.map(|record|GuildsecretPermit {journal:self.clone(),owner:owner.clone(),record}))
    }
}
impl GuildsecretPermit {
    pub(crate) fn confirmed_original(&self)->Result<Option<(Value,Value)>,Error> {
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        self.record.validate_record(&db)?;let actual:Option<String>=db.query_row("SELECT record_json FROM guildsecret_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()) {return Err(Error::Changed);}
        rows(&db)?;drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if !matches!(self.record.state.as_str(),"complete"|"partial") {return Ok(None);}
        let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

impl GuildsecretPermit {pub(crate) fn terminal_original(&self)->Result<bool,Error>{Ok(self.confirmed_original()?.is_some())}
 pub(crate) fn not_sent_original(&self)->Result<bool,Error>{let terminal=self.confirmed_original()?;Ok(terminal.is_none()&&self.record.state=="not_sent")}
 pub(crate) fn confirmed_parts_original(&self)->Result<Option<(Vec<Packet>,Vec<Packet>,Vec<domain::Read>,Vec<domain::Control>)>,Error>{if self.confirmed_original()?.is_none(){return Ok(None);}let known=self.record.known.as_ref().ok_or(Error::Storage)?;Ok(Some((known.history.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.after.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.reads.clone(),known.controls.clone())))}}


#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct DurableControl{control:domain::Control,trigger:Fact,written:bool}
impl Record{
 fn validate_controls(&self)->Result<(),Error>{if self.before.schema==1&&!self.controls.is_empty()||self.controls.len()>8192||!self.controls.is_empty()&&(!matches!(self.state.as_str(),"ack"|"complete")||self.before.plan.phase!=domain::Phase::Fight){return Err(Error::Storage);}let codec=Codec::bundled().map_err(|_|Error::Storage)?;let mut seen=BTreeSet::new();let mut floor=self.before.native.last().ok_or(Error::Storage)?.sequence;
  if !self.controls.is_empty()&&self.ack.as_ref().is_none_or(|ack|ack.data["flag"]!=1){return Err(Error::Storage);}for(index,proof)in self.controls.iter().enumerate(){domain::validate_owned_control(codec,&self.before.snapshot,&proof.control,&proof.trigger.packet()?).map_err(|_|Error::Storage)?;if proof.control.trigger<=self.before.native.last().ok_or(Error::Storage)?.sequence||proof.control.floor<floor||!seen.insert((proof.control.trigger,proof.control.command))||!proof.written&&index+1!=self.controls.len(){return Err(Error::Storage);}floor=proof.control.floor;}
  Ok(())
 }
}
impl GuildsecretPermit{
 pub(crate) fn control_wire(&mut self,control:&domain::Control,packet:&Packet,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
  #[cfg(all(test,windows))]crate::transport::guildsecret_native::test_point("control-wire-sql",&self.owner);
  let trigger=Fact::capture(packet)?;let control=control.clone();self.change(check,|record|{if record.before.schema!=2||record.state!="ack"||record.before.plan.phase!=domain::Phase::Fight||record.controls.last().is_some_and(|proof|!proof.written){return Err(Error::Changed);}record.controls.push(DurableControl{control,trigger,written:false});Ok(())})
 }
 pub(crate) fn control_written(&mut self,control:&domain::Control,check:impl FnMut()->Result<(),String>)->Result<(),Error>{let control=control.clone();self.change(check,|record|{let proof=record.controls.last_mut().ok_or(Error::Changed)?;if proof.control!=control||proof.written{return Err(Error::Changed);}proof.written=true;Ok(())})}
}
/// Holds the original single IMMEDIATE connection through the real socket write.
pub(crate) struct GuildsecretSocketGuard{db:Connection,pair:crate::settings::GuildsecretCrossLock}
impl Drop for GuildsecretSocketGuard{fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
impl GuildsecretSocketGuard{pub(crate) fn connection(&self)->&Connection{&self.db}}
impl GuildsecretPermit {
    pub(crate) fn socket_guard(&self,command:u16,floor:u64,body:&[u8],control:Option<&domain::Control>,mut check:impl FnMut()->Result<(),String>)->Result<GuildsecretSocketGuard,Error> {
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let pair=self.owner.admission().cross().lock().map_err(|_|Error::Proof)?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_URI).map_err(|_|Error::Storage)?;
        db.busy_timeout(pair.remaining_sql().map_err(|_|Error::Proof)?).map_err(|_|Error::Storage)?;
        let receipts_attached=pair.attach(&db,true).map_err(|_|Error::Proof)?;
        db.busy_timeout(pair.remaining_sql().map_err(|_|Error::Proof)?).map_err(|_|Error::Storage)?;
        
        #[cfg(all(test,windows))]let guildsecret_busy=super::guildsecret_helper_sql_observer::before_begin(&db,pair.remaining_sql().map_err(|_|Error::Proof)?);
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]let _=guildsecret_busy.map(|observation|observation.acquired());
        let guard=GuildsecretSocketGuard{db,pair};
        #[cfg(all(test,windows))]crate::transport::economic_socket_combination::record_lease("guildsecret");
        // BEGIN may wait; scan foreign modules and the exact same original row
        // only after the database writer lock has actually been acquired.
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        guard.pair.current().map_err(|_|Error::Proof)?;
        if receipts_attached{crate::receipts::Journal::guildsecret_attached_clear(&guard.db,&self.owner.admission().receipt_identities().map_err(|_|Error::Proof)?)?;}
        {let result=super::recruit::foreign_guildsecret(&guard.db,&self.journal,Some(&self.owner));
        #[cfg(all(test,windows))]super::guildsecret_helper_sql_observer::observe("guildsecret",&guard.db,"guildsecret_attempts_v1",&self.record.before.attempt,&result);
        result?;}
        let values=rows(&guard.db)?;
        let actual=values.iter().find(|row|row.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if actual.before!=Before::capture(&self.owner)?||encode(actual)?!=encode(&self.record)? {return Err(Error::Changed);}
        if let Some(control)=control {
            let proof=actual.controls.last().ok_or(Error::Changed)?;
            if actual.before.schema!=2||actual.state!="ack"||actual.before.plan.phase!=domain::Phase::Fight||proof.control!=*control||proof.written
                ||control.command!=command||control.floor!=floor||control.through!=floor||control.body!=body {return Err(Error::Changed);}
        }else {
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||actual.before.plan.command()!=command||wire.floor!=floor||wire.body!=body {return Err(Error::Changed);}
        }
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        guard.pair.current().map_err(|_|Error::Proof)?;Ok(guard)
    }
}

#[cfg(all(test,windows))]
impl GuildsecretPermit{pub(crate) fn diagnostic_state_r4(&self)->&str{&self.record.state}}

/// Foreign free senders have no typed guildsecret own-row exception. Validate
/// every canonical record/chain before filtering the actual RID/server.
pub(crate) fn check_receipt_role_pending_at(db:&Connection,rid:u32,server:&str)->Result<(),Error>{
 if db.is_autocommit(){return Err(Error::Proof);}let role=crate::legacy_giftcode::role_digest(rid,server).map_err(|_|Error::Proof)?;
 for record in rows_at(db,"guildsecret_economic")?{if record.pending()&&crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?==role{return Err(Error::Pending);}}Ok(())
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
