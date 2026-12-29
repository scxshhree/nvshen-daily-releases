//! Pyramid first-free attempts in the original economic DB; no fabricated diamond entry.
use super::*;
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,pyramid_native::PyramidOwner},pyramid as domain};
use serde::{Serialize,Deserialize};
use std::collections::BTreeSet;
use rusqlite::OptionalExtension;
const TABLE:&str="pyramid_attempts_v1";
const SQL:&str="CREATE TABLE pyramid_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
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
    day:i64,source:Value,legacy:Value,original_options:Value,daily:bool,options:Value,native:Vec<Fact>,reads:Vec<domain::Read>,snapshot:domain::Snapshot,plan:domain::Plan,body:Vec<u8>,
    #[serde(default,skip_serializing_if="Option::is_none")]composite:Option<CompositeOrigin>}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct CompositeOrigin {source:Value,catalog:Value,overview:Option<Value>,stage:crate::festivalclaim::Stage}
impl CompositeOrigin {
 fn capture(admission:&crate::login::service::pyramid::PyramidAdmission)->Result<Option<Self>,Error>{
  admission.original().map_err(|_|Error::Proof)?;
  let Some(scope)=admission.composite()else{return Ok(None);};
  let(source,catalog,overview)=admission.composite_receipt_source_original().map_err(|_|Error::Proof)?.ok_or(Error::Proof)?;
  Ok(Some(Self{source,catalog:catalog.ok_or(Error::Proof)?,overview,stage:scope.stage().clone()}))
 }
 fn validate(&self,before:&Before)->Result<(),Error>{
  let parent=crate::festivalclaim::Options::from_source(&self.source).map_err(|_|Error::Storage)?;
  if before.daily||!parent.holiday||parent.dry||self.source["settingsPath"]!=before.source["source"]["settingsPath"]||self.source["settingsRevision"]!=before.source["source"]["settingsRevision"]||self.source["source"]!=before.source["source"]["source"]||parent.original_tasks()["actclaim"]!=before.original_options||self.source["grantsWire"]!=false{return Err(Error::Storage);}
  let codec=Codec::bundled().map_err(|_|Error::Storage)?;let validate_page=|command:u16,page:&Value|->Result<(),Error>{let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],page,0).map_err(|_|Error::Storage)?;if codec.decode(command,&body).map_err(|_|Error::Storage)?.data!=*page{return Err(Error::Storage);}Ok(())};
  validate_page(16601,&self.catalog)?;if let Some(overview)=&self.overview{validate_page(16602,overview)?;}
  let catalog=crate::festivalclaim::Catalog::parse(&self.catalog).map_err(|_|Error::Storage)?;let stages=crate::festivalclaim::Rules::bundled().map_err(|_|Error::Storage)?.stages(&parent.phase(1).map_err(|_|Error::Storage)?,Some(&catalog),self.overview.as_ref()).map_err(|_|Error::Storage)?;
  if self.stage.route!=crate::festivalclaim::Route::Pyramid||stages.iter().filter(|stage|*stage==&self.stage).count()!=1||self.stage.event.as_ref().is_none_or(|event|!domain::event_same(&event.raw,&before.snapshot.event))||self.stage.pyramid_options().map_err(|_|Error::Storage)?.saved()!=&before.options{return Err(Error::Storage);}Ok(())
 }
}
impl Before {
    fn capture(owner:&PyramidOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let value=Self {schema:1,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),
            role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,legacy:owner.legacy_evidence().map_err(|_|Error::Proof)?,original_options:admission.original_options().clone(),daily:admission.daily().is_some(),options:admission.options().saved().clone(),
            native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),composite:CompositeOrigin::capture(admission)?,
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(30112,&owner.plan().values()).map_err(|_|Error::Proof)?};
        value.validate()?;Ok(value)
    }
    fn validate(&self)->Result<(),Error> {
        if self.schema!=1||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {return Err(Error::Storage);}
        let source=self.source["source"]["source"].as_str().ok_or(Error::Storage)?;
        let exact=|value:&Value,keys:&[&str]|value.as_object().is_some_and(|object|object.len()==keys.len()&&keys.iter().all(|key|object.contains_key(*key)));
        let digest=|value:&Value|value.as_str().is_some_and(|raw|raw.len()==64&&raw.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)));
        let absolute=|value:&Value|value.as_str().is_some_and(|raw|crate::migration_lineage::historical_absolute(std::path::Path::new(raw)));
        if !exact(&self.source,&["source","accountSource","accountRevision","identity","rid","server","grantsWire"])
            ||!exact(&self.source["source"],&["settingsPath","settingsRevision","source","actclaim","grantsWire"])
            ||!absolute(&self.source["source"]["source"])||!absolute(&self.source["source"]["settingsPath"])||!absolute(&self.source["accountSource"])
            ||!digest(&self.source["source"]["settingsRevision"])||!digest(&self.source["accountRevision"])
            ||self.source["grantsWire"]!=false||self.source["source"]["grantsWire"]!=false||self.role.name.is_empty()||self.role.server.is_empty() {return Err(Error::Storage);}
        crate::settings::pyramid::validate_pyramid_receipt_evidence(&self.legacy,self.role.rid,&self.role.server,std::path::Path::new(source)).map_err(|_|Error::Storage)?;
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let before=domain::native_snapshot(codec,&self.role.role(),&packets,&self.reads,&self.snapshot.holiday).map_err(|_|Error::Storage)?;let time=before.now;
        let options=domain::Options::parse(Some(&self.options)).map_err(|_|Error::Storage)?;
        if before!=self.snapshot||before.plan(&options,&domain::Rules::bundled().map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=codec.encode(30112,&self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server
            ||self.source["source"]["actclaim"]!=self.original_options
            ||if let Some(composite)=&self.composite{composite.validate(self).is_err()}else if self.daily{domain::daily_options(&self.original_options).map_err(|_|Error::Storage)?!=self.options}else{self.options!=self.original_options}
            ||self.legacy["role"]!=json!([self.role.rid,self.role.server])||self.legacy["version"]!=1
            ||self.legacy["originalPending"]!=false||!self.legacy["receipt"]["pending"].is_null() {return Err(Error::Storage);}
        Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Wire {floor:u64,body:Vec<u8>,wire:Vec<u8>}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Known {history:Vec<Fact>,after:Vec<Fact>,reads:Vec<domain::Read>,holiday:Vec<domain::Frame>,facts:Value}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {before:Before,state:String,version:u32,wire:Option<Wire>,ack:Option<Fact>,known:Option<Known>}
impl Record {
    fn pending(&self)->bool {!matches!(self.state.as_str(),"complete"|"not_sent")}
    fn validate(&self)->Result<(),Error> {
        self.before.validate()?;
        let expected=match self.state.as_str() {"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),
            "wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"complete"=>(5,true,true,true),
            "not_sent" if matches!(self.version,1|2|3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        if let Some(wire)=&self.wire {
            let floor=self.before.native.last().ok_or(Error::Storage)?.sequence;
            let (index,time)=domain::outbound(codec,30112,&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let previous=self.before.reads.iter().rev().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let (old,_)=domain::outbound(codec,previous.command,&previous.wire,&previous.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if wire.floor!=floor||wire.body!=self.before.body||old.checked_add(1)!=Some(index)||u64::from(time)<now||u64::from(time)>=now+9 {return Err(Error::Storage);}
        }
        if let Some(ack)=&self.ack {
            ack.packet()?;
            if ack.command!=30112||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor {return Err(Error::Storage);}
        }

        if let Some(known)=&self.known {
            let ack=self.ack.as_ref().ok_or(Error::Storage)?;
            if !domain::ack(codec,&self.before.plan,&ack.packet()?).map_err(|_|Error::Storage)?||known.history.iter().filter(|fact|fact.command==30112).count()!=1
                ||!known.history.iter().any(|fact|fact==ack) {return Err(Error::Storage);}
            let history=known.history.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let mut cursor=self.wire.as_ref().ok_or(Error::Storage)?.floor;
            for packet in &history {if cursor.checked_add(1)!=Some(packet.sequence) {return Err(Error::Storage);}cursor=packet.sequence;}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if packets.last().map(|packet|packet.sequence)!=Some(cursor)||known.after.iter().any(|fact|!known.history.contains(fact)) {return Err(Error::Storage);}
            let after=domain::native_snapshot(codec,&self.before.role.role(),&packets,&known.reads,&known.holiday).map_err(|_|Error::Storage)?;let time=after.now;
            let first=known.reads.iter().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let (next,at)=domain::outbound(codec,first.command,&first.wire,&first.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let wire=self.wire.as_ref().ok_or(Error::Storage)?;
            let (previous,was)=domain::outbound(codec,30112,&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            if previous.checked_add(1)!=Some(next)||at<was {return Err(Error::Storage);}

            let before_now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if u64::from(time)<before_now||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.before.day
                ||domain::confirmed(codec,&self.before.snapshot,&after,&self.before.plan,&ack.packet()?,&history).map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
        }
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
    let mut statement=db.prepare("PRAGMA index_list(pyramid_attempts_v1)").map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_pyramid_attempts_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}Ok(true)
}
fn rows(db:&Connection)->Result<Vec<Record>,Error> {
    if !validate_schema(db)? {return Ok(Vec::new());}
    let mut statement=db.prepare("SELECT id,identity,role_key,record_json FROM pyramid_attempts_v1 ORDER BY rowid").map_err(|_|Error::Storage)?;
    let mut query=statement.query([]).map_err(|_|Error::Storage)?;let mut result=Vec::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)? {
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT {return Err(Error::Storage);}
        let record:Record=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;crate::migration_lineage::with_record_at(db,"main",&raw,||record.validate(),|_|Error::Storage)?;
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
pub(crate) struct PyramidPermit {journal:Journal,owner:PyramidOwner,record:Record}
impl Journal {
    pub(crate) fn pyramid_pending(&self)->Result<bool,Error> {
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
    pub(crate) fn reserve_pyramid(&self,owner:&PyramidOwner,mut check:impl FnMut()->Result<(),String>)->Result<PyramidPermit,Error> {
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record {before,state:"reserved".into(),version:0,wire:None,ack:None,known:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            super::arena235::check_role_pending(db,self.role_owner.as_ref().ok_or(Error::Proof)?)?;
            super::recruit::foreign_arena235(db,self)?;
            let role_owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
            if rows(db)?.iter().any(|old|old.state=="complete"&&old.before.plan.end>=record.before.plan.end
                &&role_owner.includes(&old.before.identity,&crate::legacy_giftcode::role_digest(old.before.role.rid,&old.before.role.server).unwrap_or_default())){return Err(Error::Pending);}
            if !validate_schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO pyramid_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            rows(db)?;Ok(())
        })?;Ok(PyramidPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl PyramidPermit {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error> {
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;record.validate()?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;rows(db)?;
            if matches!(record.state.as_str(),"handed"|"wire_entered") {
                super::arena235::check_non_pyramid_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
                super::recruit::foreign_arena235(db,&journal)?;
            }
            let changed=db.execute("UPDATE pyramid_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}rows(db)?;Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="reserved" {return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::pyramid_native::test_point("wire-sql",&self.owner);
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="handed" {return Err(Error::Changed);}
            record.wire=Some(Wire {floor,body:body.into(),wire:wire.into()});record.state="wire_entered".into();record.version=2;Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="wire_entered" {return Err(Error::Changed);}
            record.ack=Some(Fact::capture(packet)?);record.state="ack".into();record.version=3;Ok(())})
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[domain::Read],holiday:&[domain::Frame],facts:Value,
        check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="ack" {return Err(Error::Changed);}
            record.known=Some(Known {history:history.iter().map(Fact::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),holiday:holiday.to_vec(),facts});
            record.state="complete".into();record.version=5;Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|record| {if !matches!(record.state.as_str(),"reserved"|"handed"|"wire_entered") {return Err(Error::Changed);}
            record.wire=None;record.state="not_sent".into();record.version+=1;Ok(())})
    }
}


impl Journal {
    // This is a read-only observation of the exact original owner after a
    // transaction may have committed before its final CURRENT returned an error.
    pub(crate) fn recover_pyramid(&self,owner:&PyramidOwner)->Result<Option<PyramidPermit>,Error> {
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
        Ok(original.map(|record|PyramidPermit {journal:self.clone(),owner:owner.clone(),record}))
    }
}

/// Receipt-only terminal authority for this actual owner and exact durable row.
/// It never creates a gameplay sender or grants a mutation replay.
pub(crate) struct PyramidTerminal {journal:Journal,owner:PyramidOwner,record:Record,raw:String}
impl PyramidTerminal {
    pub(crate) fn owner(&self)->&PyramidOwner {&self.owner}
    pub(crate) fn state(&self)->&str {&self.record.state}
    pub(crate) fn current(&self)->Result<(),String> {
        self.owner.journal_current()?;
        let found=self.journal.recover_pyramid(&self.owner).map_err(|e|e.to_string())?.ok_or("Original pyramid terminal row missing")?;
        if found.record.pending()||encode(&found.record).map_err(|e|e.to_string())?!=self.raw {return Err("Original pyramid terminal row changed".into());}
        self.owner.journal_current()
    }
    pub(crate) fn confirmed(&self)->Result<Option<(Value,Value)>,Error> {
        self.current().map_err(|_|Error::Proof)?;self.record.validate()?;
        if self.record.state!="complete" {return Ok(None);}
        let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let after=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&packets,&known.reads,&known.holiday).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}
impl PyramidPermit {
    pub(crate) fn terminal(&self)->Result<Option<PyramidTerminal>,Error> {
        if self.record.pending(){return Ok(None);}
        self.record.validate()?;
        let terminal=PyramidTerminal {journal:self.journal.clone(),owner:self.owner.clone(),record:self.record.clone(),raw:encode(&self.record)?};
        terminal.current().map_err(|_|Error::Proof)?;Ok(Some(terminal))
    }

}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    if rows(db)?.iter().any(Record::pending){return Err(Error::Pending);}Ok(())
}

impl Journal {
    // Same-role aliases and a later local day cannot replay an already proved
    // first draw when a server or legacy receipt has rolled back to cnt0.
    pub(crate) fn pyramid_completed_for(&self,owner:&PyramidOwner)->Result<bool,Error> {
        owner.current().map_err(|_|Error::Proof)?;self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)?{return Ok(false);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let tx=db.transaction().map_err(|_|Error::Storage)?;let role=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let found=rows(&tx)?.iter().any(|record|record.state=="complete"&&record.before.plan.end>=owner.plan().end
            &&role.includes(&record.before.identity,&crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).unwrap_or_default()));
        self.checked_paths()?;tx.rollback().map_err(|_|Error::Storage)?;owner.current().map_err(|_|Error::Proof)?;self.checked_paths()?;Ok(found)
    }
}

#[cfg(all(test,windows))]
#[path="pyramid_journal_tests.rs"]
mod tests;

impl PyramidPermit {
    /// Full original native replay; caller owns the already-held SQL lease.
    pub(crate) fn socket_current_in(&self,db:&Connection,command:u16,floor:u64,body:&[u8])->Result<(),Error>{
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let expected=Before::capture(&self.owner)?;
        let values=rows(db)?;
        let actual=values.iter().find(|row|row.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if encode(actual)?!=encode(&self.record)?||encode(&actual.before)?!=encode(&expected)?{return Err(Error::Changed);}
        self.journal.check_bound_role(actual.before.role.rid,&actual.before.role.server)?;
        super::arena235::check_non_pyramid_role_pending(db,self.journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::recruit::foreign_arena235(db,&self.journal)?;
        
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||command!=30112||wire.floor!=floor||wire.body!=body{return Err(Error::Changed);}
        
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
