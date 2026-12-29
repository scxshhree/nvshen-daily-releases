//! Original helper attempt and independently linked multi-category diamond rows.
use super::*;
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,helper_native::HelperOwner},helper as domain};
use serde::{Serialize,Deserialize};
use std::collections::BTreeSet;
use rusqlite::OptionalExtension;
const TABLE:&str="helper_attempts_v1";
const SQL:&str="CREATE TABLE helper_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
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
    day:i64,source:Value,options:Value,policy:Option<Value>,native:Vec<Fact>,reads:Vec<domain::Read>,snapshot:domain::Snapshot,plan:domain::Plan,body:Vec<u8>}
impl Before {
    fn capture(owner:&HelperOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let value=Self {schema:1,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),
            role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,options:admission.options().saved().clone(),policy:owner.policy().map(serde_json::to_value).transpose().map_err(|_|Error::Proof)?,
            native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(10980,&owner.plan().values()).map_err(|_|Error::Proof)?};
        value.validate()?;Ok(value)
    }
    fn validate(&self)->Result<(),Error> {
        if self.schema!=1||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let options=domain::Options::parse(Some(&self.options)).map_err(|_|Error::Storage)?;
        let (before,time)=domain::native_snapshot(codec,&self.role.role(),&options,&packets,&self.reads).map_err(|_|Error::Storage)?;
        if before!=self.snapshot||before.plan(&options).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=codec.encode(10980,&self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server
            ||self.source["source"]["helper"]!=self.options {return Err(Error::Storage);}
        match (&self.policy,self.plan.total) {
            (Some(raw),amount) if amount>0=>{let policy:crate::spending::Policy=serde_json::from_value(raw.clone()).map_err(|_|Error::Storage)?;
                policy.validate().map_err(|_|Error::Storage)?;
                if self.plan.cost.iter().any(|(key,cost)|policy.categories.get(key).copied().unwrap_or(0)<u64::from(*cost)) {return Err(Error::Storage);}},
            (None,0)=>{},_=>return Err(Error::Storage),
        }
        Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Wire {floor:u64,body:Vec<u8>,wire:Vec<u8>}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Known {history:Vec<Fact>,after:Vec<Fact>,reads:Vec<domain::Read>,facts:Value}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {before:Before,state:String,version:u32,wire:Option<Wire>,ack:Option<Fact>,known:Option<Known>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    prefix:Option<Known>}

impl Record {
    fn pending(&self)->bool {!matches!(self.state.as_str(),"complete"|"not_sent")}
    fn validate_record(&self,db:&Connection)->Result<(),Error> {self.validate_record_at(db,"main")}
    fn validate_record_at(&self,db:&Connection,schema:&str)->Result<(),Error> {
        let prefix=helper_schema_prefix(schema)?;
        self.before.validate()?;
        let expected=match self.state.as_str() {"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),
            "wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"ack_prefix"=>(4,true,true,false),"complete"=>(5,true,true,true),
            "not_sent" if matches!(self.version,1|2)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        if let Some(wire)=&self.wire {
            let floor=self.before.native.last().ok_or(Error::Storage)?.sequence;
            let (index,time)=domain::outbound(codec,10980,&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let previous=self.before.reads.iter().rev().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let (old,_)=domain::outbound(codec,previous.command,&previous.wire,&previous.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if wire.floor!=floor||wire.body!=self.before.body||old.checked_add(1)!=Some(index)||u64::from(time)<now||u64::from(time)>=now+9 {return Err(Error::Storage);}
        }
        if let Some(ack)=&self.ack {
            ack.packet()?;
            if ack.command!=10980||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor {return Err(Error::Storage);}
        }
        if self.prefix.is_some()!=(self.state=="ack_prefix") {return Err(Error::Storage);}
        if let Some(known)=self.known.as_ref().or(self.prefix.as_ref()) {
            if known.facts["partial"].as_bool()!=Some(self.state=="ack_prefix") {return Err(Error::Storage);}
            let ack=self.ack.as_ref().ok_or(Error::Storage)?;
            if known.history.iter().filter(|fact|fact.command==10980).count()!=1
                ||!known.history.iter().any(|fact|fact==ack) {return Err(Error::Storage);}
            let history=known.history.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let mut cursor=self.wire.as_ref().ok_or(Error::Storage)?.floor;
            for packet in &history {if cursor.checked_add(1)!=Some(packet.sequence) {return Err(Error::Storage);}cursor=packet.sequence;}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if packets.last().map(|packet|packet.sequence)!=Some(cursor)||known.after.iter().any(|fact|!known.history.contains(fact)) {return Err(Error::Storage);}
            let (after,time)=domain::native_snapshot(codec,&self.before.role.role(),&domain::Options::parse(Some(&self.before.options)).map_err(|_|Error::Storage)?,&packets,&known.reads).map_err(|_|Error::Storage)?;
            let before_now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if u64::from(time)<before_now||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.before.day
                ||domain::delivered(codec,&self.before.snapshot,&after,&self.before.plan,&ack.packet()?,&history,self.wire.as_ref().ok_or(Error::Storage)?.floor).map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
        }
        for (category,reserved) in &self.before.plan.cost {
            let id=format!("{}-{category}",self.before.attempt);
            let row:(String,i64,String,i64,Option<i64>,i64,String)=db.query_row(
                &format!("SELECT identity,day,category,reserved,spent,income,state FROM {prefix}entries WHERE id=?"),[&id],
                |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_|Error::Storage)?;
            let (state,spent)=match self.state.as_str() {
                "complete"=>("confirmed",Some(self.known.as_ref().ok_or(Error::Storage)?.facts["costByCategory"].get(category).map_or(Some(0),Value::as_i64).filter(|v|*v>=0&&*v<=i64::from(*reserved)).ok_or(Error::Storage)?)),
                "not_sent"=>("cancelled",None),_=>("pending",None),
            };
            if row!=(self.before.identity.clone(),self.before.day,category.clone(),i64::from(*reserved),spent,0,state.into()) {return Err(Error::Storage);}
        }
        Ok(())
    }
}
fn encode<T:Serialize>(value:&T)->Result<String,Error> {
    let raw=serde_json::to_string(value).map_err(|_|Error::Storage)?;if raw.len()>LIMIT {return Err(Error::Storage);}Ok(raw)
}
fn helper_schema_prefix(schema:&str)->Result<&'static str,Error>{match schema{"main"=>Ok(""),"guildsecret_economic"=>Ok("guildsecret_economic."),"interstellar_economic"=>Ok("interstellar_economic."),_=>Err(Error::Storage)}}
pub(super) fn validate_schema(db:&Connection)->Result<bool,Error> {validate_schema_at(db,"main")}
fn validate_schema_at(db:&Connection,schema:&str)->Result<bool,Error> {
    let prefix=helper_schema_prefix(schema)?;
    let found:Option<(String,String,String)>=db.query_row(&format!("SELECT name,type,sql FROM {prefix}sqlite_master WHERE name=? COLLATE NOCASE"),[TABLE],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((name,kind,sql))=found else{return Ok(false);};if name!=TABLE||kind!="table"||sql!=SQL {return Err(Error::Storage);}
    let triggers:u32=db.query_row(&format!("SELECT COUNT(*) FROM {prefix}sqlite_master WHERE type='trigger' AND tbl_name=?"),[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare(&format!("PRAGMA {prefix}index_list(helper_attempts_v1)")).map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_helper_attempts_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}Ok(true)
}
pub(super) fn check_story_sweep_replacement_clear(db:&Connection)->Result<(),Error> {super::story_sweep::check_replacement_clear(db)}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    if rows(db)?.iter().any(Record::pending) {return Err(Error::Pending);}Ok(())
}
fn rows(db:&Connection)->Result<Vec<Record>,Error> {rows_at(db,"main")}
fn rows_at(db:&Connection,schema:&str)->Result<Vec<Record>,Error> {
    let prefix=helper_schema_prefix(schema)?;
    if !validate_schema_at(db,schema)? {return Ok(Vec::new());}
    let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {prefix}helper_attempts_v1 ORDER BY rowid")).map_err(|_|Error::Storage)?;
    let mut query=statement.query([]).map_err(|_|Error::Storage)?;let mut result=Vec::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)? {
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT {return Err(Error::Storage);}
        let record:Record=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;record.validate_record_at(db,schema)?;
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if encode(&record)?!=raw||row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role
            ||!ids.insert(record.before.attempt.clone())||record.pending()&&!pending.insert(role) {return Err(Error::Storage);}
        result.push(record);
    }Ok(result)
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in rows(db)? {let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
        if row.pending()&&owner.includes(&row.before.identity,&role) {return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    if rows(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
pub(crate) struct HelperPermit {journal:Journal,owner:HelperOwner,record:Record}
impl Journal {
    pub(crate) fn helper_pending(&self)->Result<bool,Error> {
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
    pub(crate) fn reserve_helper(&self,owner:&HelperOwner,mut check:impl FnMut()->Result<(),String>)->Result<HelperPermit,Error> {
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record {before,state:"reserved".into(),version:0,wire:None,ack:None,known:None,prefix:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            super::recruit::foreign_helper(db,self,None)?;
            if owner.plan().total>0 {
                let admission=owner.admission();let gate=crate::spending::Gate::new(owner.path(),admission.account(),admission.channel(),admission.role().rid,&admission.role().server_id,owner.policy().ok_or(Error::Proof)?.clone()).map_err(|_|Error::Proof)?.with_full_approval(admission.full_approval());
                gate.reserve_helper_in(db,owner).map_err(|e|if e==crate::spending::Error::Pending {Error::Pending}else{Error::Invalid})?;
            }
            if !validate_schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO helper_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            rows(db)?;Ok(())
        })?;Ok(HelperPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl HelperPermit {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error> {
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;rows(db)?;
            if matches!(record.state.as_str(),"handed"|"wire_entered") {
                super::recruit::foreign_helper(db,&journal,Some(&owner))?;
            }
            if matches!(record.state.as_str(),"complete"|"not_sent") {
                for (category,reserved) in &record.before.plan.cost {
                    let id=format!("{}-{category}",record.before.attempt);
                    let (state,spent)=if record.state=="complete" {("confirmed",Some(record.known.as_ref().ok_or(Error::Proof)?.facts["costByCategory"].get(category).map_or(Some(0),Value::as_i64).ok_or(Error::Proof)?))}else{("cancelled",None)};
                    let changed=db.execute("UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=? AND state='pending' AND reserved=? AND category=?",
                        params![state,spent,chrono::Utc::now().timestamp(),id,journal.identity,reserved,category]).map_err(|_|Error::Storage)?;
                    if changed!=1 {return Err(Error::Changed);}
                }
            }
            record.validate_record(db)?;
            let changed=db.execute("UPDATE helper_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}rows(db)?;Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::helper_native::test_point("handed-sql",&self.owner);
        self.change(check,|record| {if record.state!="reserved" {return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::helper_native::test_point("wire-sql",&self.owner);
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="handed" {return Err(Error::Changed);}
            record.wire=Some(Wire {floor,body:body.into(),wire:wire.into()});record.state="wire_entered".into();record.version=2;Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="wire_entered" {return Err(Error::Changed);}
            record.ack=Some(Fact::capture(packet)?);record.state="ack".into();record.version=3;Ok(())})
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[domain::Read],facts:Value,
        check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::helper_native::test_point("confirm-before-lock",&self.owner);
        self.change(check,|record| {if record.state!="ack" {return Err(Error::Changed);}
            let partial=facts["partial"].as_bool().ok_or(Error::Proof)?;
            let observed=Known {history:history.iter().map(Fact::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts};
            if partial {record.prefix=Some(observed);record.state="ack_prefix".into();record.version=4;}
            else {record.known=Some(observed);record.state="complete".into();record.version=5;}Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|record| {if !matches!(record.state.as_str(),"reserved"|"handed") {return Err(Error::Changed);}
            record.state="not_sent".into();record.version+=1;Ok(())})
    }
}


impl Journal {
    // This is a read-only observation of the exact original owner after a
    // transaction may have committed before its final CURRENT returned an error.
    pub(crate) fn recover_helper(&self,owner:&HelperOwner)->Result<Option<HelperPermit>,Error> {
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
        Ok(original.map(|record|HelperPermit {journal:self.clone(),owner:owner.clone(),record}))
    }
}
impl HelperPermit {
    pub(crate) fn confirmed_original(&self)->Result<Option<(Value,Value)>,Error> {
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;self.record.validate_record(&db)?;
        let actual:Option<String>=db.query_row("SELECT record_json FROM helper_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()) {return Err(Error::Changed);}
        rows(&db)?;drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if !matches!(self.record.state.as_str(),"complete"|"ack_prefix") {return Ok(None);}
        let known=self.record.known.as_ref().or(self.record.prefix.as_ref()).ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&domain::Options::parse(Some(&self.record.before.options)).map_err(|_|Error::Storage)?,&packets,&known.reads).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

pub(crate) struct HelperSocketGuard {db:Connection,free:crate::receipts::helper_boundary::FreeLease}
impl Drop for HelperSocketGuard {fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
impl HelperPermit {
    pub(crate) fn socket_guard(&self,command:u16,floor:u64,body:&[u8],mut check:impl FnMut()->Result<(),String>)->Result<HelperSocketGuard,Error> {
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let free=self.owner.guildsecret_free_lease().map_err(|_|Error::Proof)?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]let guildsecret_busy=super::guildsecret_helper_sql_observer::before_begin(&db,Duration::from_secs(5));
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]let _=guildsecret_busy.map(|observation|observation.acquired());
        let guard=HelperSocketGuard {db,free};
        // BEGIN can wait: re-read own row, policy/source/custody and all foreign
        // owners on this same held connection immediately before write_all.
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let expected=Before::capture(&self.owner)?;let actual=rows(&guard.db)?.into_iter().find(|row|row.before.attempt==expected.attempt).ok_or(Error::Changed)?;
        if encode(&actual)?!=encode(&self.record)?||actual.before!=expected {return Err(Error::Changed);}
        let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
        if actual.state!="wire_entered"||command!=10980||wire.floor!=floor||wire.body!=body {return Err(Error::Changed);}
        {let result=super::recruit::foreign_helper(&guard.db,&self.journal,Some(&self.owner));
        #[cfg(all(test,windows))]
        super::blackshop_helper_sql_observer::observe("helper",&guard.db,"helper_attempts_v1",&self.record.before.attempt,&result);
        #[cfg(all(test,windows))]super::guildsecret_helper_sql_observer::observe("helper",&guard.db,"helper_attempts_v1",&self.record.before.attempt,&result);
        result?;}guard.free.current().map_err(|_|Error::Proof)?;
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;Ok(guard)
    }
}

/// Only this retained live owner can identify its own pending row and debit
/// entries. A stored DTO, matching identity, day, body or copied SQL row cannot.
pub(crate) fn owned_entry_ids(db:&Connection,journal:&Journal,owner:&HelperOwner)->Result<BTreeSet<String>,Error> {
    owner.original().map_err(|_|Error::Proof)?;journal.checked_paths()?;
    let before=Before::capture(owner)?;
    if journal.path!=owner.path()||journal.identity!=before.identity {return Err(Error::Changed);}
    journal.check_bound_role(before.role.rid,&before.role.server)?;
    let scope=journal.role_owner.as_ref().ok_or(Error::Proof)?;let mut original=None;
    for row in rows(db)? {
        if row.before.attempt==before.attempt {
            if original.is_some()||row.before!=before||!row.pending() {return Err(Error::Changed);}original=Some(row);
        }else {
            let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
            if row.pending()&&scope.includes(&row.before.identity,&role) {return Err(Error::Pending);}
        }
    }
    original.ok_or(Error::Changed)?;
    Ok(before.plan.cost.keys().map(|category|format!("{}-{category}",before.attempt)).collect())
}

/// The attached original economic DB is locked by the caller's original free
/// Connection. Reuse full schema/native/entries validation before role filtering.
pub(crate) fn check_role_pending_attached(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}
    for row in rows_at(db,"guildsecret_economic")?{let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
        if row.pending()&&owner.includes(&row.before.identity,&role){return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_receipt_role_pending_at(db:&Connection,rid:u32,server:&str)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}let role=crate::legacy_giftcode::role_digest(rid,server).map_err(|_|Error::Proof)?;
    for row in rows_at(db,"guildsecret_economic")?{if row.pending()&&crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?==role{return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_interstellar_attached_role(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}
    for record in rows_at(db,"interstellar_economic")?{
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if record.pending()&&owner.includes(&record.before.identity,&role){return Err(Error::Pending);}
    }Ok(())
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
