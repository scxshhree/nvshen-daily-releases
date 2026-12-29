//! Free inventory attempts in the original economic DB; no fabricated diamond entry.
use super::*;
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,heaven_native::HeavenOwner},heaven as domain};
use serde::{Serialize,Deserialize};
use std::collections::BTreeSet;
use rusqlite::OptionalExtension;
const TABLE:&str="heaven_attempts_v1";
const SQL:&str="CREATE TABLE heaven_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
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
struct Before {schema:u8,#[serde(default,skip_serializing_if="Option::is_none")]route:Option<crate::heaven::Route>,attempt:String,run:String,identity:String,account:String,channel:String,role:StoredRole,
    day:i64,source:Value,options:Value,derived:Option<Value>,policy:Option<Value>,native:Vec<Fact>,reads:Vec<domain::Read>,snapshot:domain::Snapshot,plan:domain::Plan,body:Vec<u8>}
impl Before {
    fn capture(owner:&HeavenOwner)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let route=admission.route();let value=Self {schema:if route==crate::heaven::Route::Heaven{1}else{2},route:if route==crate::heaven::Route::Heaven{None}else{Some(route)},attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),
            role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,options:admission.options().saved().clone(),derived:admission.options().derived().cloned(),policy:owner.policy().map(serde_json::to_value).transpose().map_err(|_|Error::Proof)?,
            native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Error::Proof)?};
        value.validate()?;Ok(value)
    }
    fn validate(&self)->Result<(),Error> {
        if !matches!((self.schema,self.route),(1,None)|(2,Some(crate::heaven::Route::Ruins)))||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (before,time)=domain::native_snapshot(codec,&self.role.role(),&packets,&self.reads).map_err(|_|Error::Storage)?;
        let options=domain::Options::replay_for_route(&self.options,self.derived.as_ref(),self.route.unwrap_or_default()).map_err(|_|Error::Storage)?;
        if before!=self.snapshot||before.plan(&options,&self.plan.progress).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=codec.encode(self.plan.command(),&self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server
            ||self.source["source"][self.route.unwrap_or_default().key()]!=self.options {return Err(Error::Storage);}
        if self.plan.cost!=0||self.policy.is_some(){return Err(Error::Storage);}
        match self.route{None=>if !self.source["route"].is_null()||!self.source["source"]["route"].is_null(){return Err(Error::Storage);},Some(route)=>if self.schema!=2||self.derived.is_some()||self.source["route"]!=route.key()||self.source["source"]["route"]!=route.key(){return Err(Error::Storage);}}
        match &self.derived{Some(derived)=>{let daily=&self.source["daily"];if daily["key"]!="heaven"||daily["identity"]!=self.identity||daily["rid"]!=self.role.rid||daily["server"]!=self.role.server||daily["day"]!=self.day||daily["derived"]!=*derived||daily["nonce"]!=self.source["sessionNonce"]{return Err(Error::Storage);}},None=>if !self.source["daily"].is_null(){return Err(Error::Storage);}}
        if self.source["sessionNonce"].as_str().is_none_or(|n|!n.starts_with("SessionNonce(")||!n.ends_with(')')){return Err(Error::Storage);}
        match (&self.policy,self.plan.cost) {(Some(value),cost) if cost>0=>{let policy:crate::spending::Policy=serde_json::from_value(value.clone()).map_err(|_|Error::Storage)?;
            policy.validate().map_err(|_|Error::Storage)?;if policy.categories[self.plan.category()]<u64::from(cost) {return Err(Error::Storage);}},(None,0)=>{},_=>return Err(Error::Storage)}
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
    #[serde(default,skip_serializing_if="Vec::is_empty")]recheck:Vec<Fact>}
impl Record {
    fn pending(&self)->bool {!matches!(self.state.as_str(),"complete"|"not_sent"|"checked_draw"|"checked_sweep")}
    fn validate_record(&self,db:&Connection)->Result<(),Error> {
        self.before.validate()?;
        self.validate_transition_fields(db)
    }
    fn validate_transition_fields(&self,db:&Connection)->Result<(),Error> {
        let expected=match self.state.as_str() {"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),
            "wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"complete"|"partial"=>(5,true,true,true),
            "checked_draw"=>(4,true,true,false),
            "checked_sweep"=>(4,true,self.ack.is_some(),false),
            "not_sent" if matches!(self.version,1|2|3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if matches!(self.state.as_str(),"checked_draw"|"checked_sweep")==self.recheck.is_empty(){return Err(Error::Storage);}
        if !self.recheck.is_empty(){
            if self.before.derived.is_none(){return Err(Error::Storage);}
            let packets=self.recheck.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if self.state=="checked_sweep" {
                let ack=self.ack.as_ref().map(Fact::packet).transpose()?;
                domain::recheck_free_sweep(&self.before.snapshot,&self.before.plan,ack.as_ref(),&packets).map_err(|_|Error::Proof)?;
            }else{
                domain::recheck_free_draw(&self.before.snapshot,&self.before.plan,&self.ack.as_ref().ok_or(Error::Storage)?.packet()?,&packets).map_err(|_|Error::Proof)?;
            }
        }
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        if let Some(wire)=&self.wire {
            let floor=self.before.native.last().ok_or(Error::Storage)?.sequence;
            let (index,time)=domain::outbound(codec,self.before.plan.command(),&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let previous=self.before.reads.iter().rev().find(|read|crate::transport::needs_signature(read.command)).ok_or(Error::Storage)?;
            let (old,_)=domain::outbound(codec,previous.command,&previous.wire,&previous.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let now=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            let cursor_ok = wire.floor == floor;
            let body_ok = wire.body == self.before.body;
            let sequence_ok = old.checked_add(1) == Some(index);
            let age = i128::from(time) - i128::from(now);
            if !cursor_ok || !body_ok || !sequence_ok || !(0..9).contains(&age) {
                eprintln!("[heaven] receipt mismatch cursor_ok={cursor_ok} body_ok={body_ok} sequence_ok={sequence_ok} age_seconds={age}");
                return Err(Error::Storage);
            }
        }
        if let Some(ack)=&self.ack {
            ack.packet()?;
            if ack.command!=self.before.plan.command()||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor {return Err(Error::Storage);}
        }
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
                ||domain::delivered(codec,&self.before.snapshot,&after,&self.before.plan,&ack.packet()?,&history,self.wire.as_ref().ok_or(Error::Storage)?.floor).map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
            let partial=known.facts.get("partial").and_then(Value::as_bool).ok_or(Error::Storage)?;
            if (self.state=="partial")!=partial||partial {return Err(Error::Storage);}
        }
        if self.before.plan.cost>0 {
            let row:(String,i64,String,i64,Option<i64>,i64,String)=db.query_row(
                "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",[&self.before.attempt],
                |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_|Error::Storage)?;
            let (state,spent)=match self.state.as_str() {
                "complete"=>("confirmed",Some(self.known.as_ref().ok_or(Error::Storage)?.facts["diamondSpent"].as_i64()
                    .filter(|v|*v>=0&&*v<=i64::from(self.before.plan.cost)).ok_or(Error::Storage)?)),
                "not_sent"=>("cancelled",None),_=>("pending",None),
            };
            if row!=(self.before.identity.clone(),self.before.day,self.before.plan.category().into(),i64::from(self.before.plan.cost),spent,0,state.into()) {return Err(Error::Storage);}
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
    let mut statement=db.prepare("PRAGMA index_list(heaven_attempts_v1)").map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_heaven_attempts_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}Ok(true)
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
    let mut statement=db.prepare("SELECT id,identity,role_key,record_json FROM heaven_attempts_v1 WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid").map_err(|_|Error::Storage)?;
    let mut query=statement.query(rusqlite::params![scope.map(|o|o.identity()),scope.map(|o|o.role_key())]).map_err(|_|Error::Storage)?;let mut result=Vec::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();let mut chains=std::collections::BTreeMap::<(String,String),(domain::Progress,Option<Vec<Fact>>)>::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)? {
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT {return Err(Error::Storage);}
        let record:Record=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;
        if record.before.plan.cost==0 {
            super::pure_proof_cache::validate(super::pure_proof_cache::Family::HeavenFree,&raw,||record.validate_record(db))?;
        }else{record.validate_record(db)?;}
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if encode(&record)?!=raw||row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role
            ||!ids.insert(record.before.attempt.clone())||record.pending()&&!pending.insert(role) {return Err(Error::Storage);}
        let chain=chains.entry((record.before.identity.clone(),record.before.run.clone())).or_insert_with(||(domain::Progress::default(),None));
        if record.before.plan.progress!=chain.0||chain.1.as_ref().is_some_and(|previous|previous!=&record.before.native){return Err(Error::Storage);}
        if record.state=="complete"{let known=record.known.as_ref().ok_or(Error::Storage)?;let facts=&known.facts;
            chain.0.claims=chain.0.claims.checked_add(facts["claims"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.progress=chain.0.progress.checked_add(facts["progressClaims"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.draws=chain.0.draws.checked_add(facts["draws"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            chain.0.sweeps=chain.0.sweeps.checked_add(facts["sweeps"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Error::Storage)?).ok_or(Error::Storage)?;
            if record.before.plan.phase==domain::Phase::Draw&&facts["draws"]==1{chain.0.groups.insert(record.before.plan.group);}chain.1=Some(known.after.clone());}
        result.push(record);
    }Ok(result)
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in scoped_records(db,Some(owner))? {let role=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
        if row.pending()&&owner.includes(&row.before.identity,&role) {return Err(Error::Pending);}}
    Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    if rows(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
pub(crate) struct HeavenPermit {journal:Journal,owner:HeavenOwner,record:Record}
impl Journal {
    pub(crate) fn daily_heaven_sweep_pending(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        Ok(rows(&db)?.iter().any(|r|r.before.identity==self.identity && r.before.day==day
            && matches!(r.state.as_str(),"wire_entered"|"ack") && r.before.plan.phase==domain::Phase::Sweep && r.before.plan.cost==0))
    }
    pub(crate) fn settle_daily_heaven(&self,day:i64,packets:&[Packet],mut current:impl FnMut()->Result<(),String>)->Result<u32,Error>{
        self.recruit_database(TransactionBehavior::Immediate,||current().map_err(|_|Error::Changed),|db|{
            let mut record=rows(db)?.into_iter().find(|r|r.before.identity==self.identity && r.before.day==day
                && r.before.plan.cost==0 && ((r.state=="ack" && r.before.plan.phase==domain::Phase::Draw)
                    ||(matches!(r.state.as_str(),"wire_entered"|"ack") && r.before.plan.phase==domain::Phase::Sweep))).ok_or(Error::Pending)?;
            self.check_bound_role(record.before.role.rid,&record.before.role.server)?;
            let raw=encode(&record)?;
            record.recheck=packets.iter().map(Fact::capture).collect::<Result<_,_>>()?;
            record.state=if record.before.plan.phase==domain::Phase::Sweep{"checked_sweep"}else{"checked_draw"}.into();
            record.version=4;
            record.validate_record(db)?;
            if db.execute("UPDATE heaven_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,self.identity,raw]).map_err(|_|Error::Storage)?!=1{return Err(Error::Changed);}
            rows(db)?;
            Ok(record.before.plan.group)
        })
    }
    pub(crate) fn heaven_pending(&self)->Result<bool,Error> {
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
    pub(crate) fn reserve_heaven(&self,owner:&HeavenOwner,mut check:impl FnMut()->Result<(),String>)->Result<HeavenPermit,Error> {
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity {return Err(Error::Changed);}
        self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record {before,state:"reserved".into(),version:0,wire:None,ack:None,known:None,recheck:vec![]};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            super::recruit::foreign_heaven(db,self,None,record.before.day)?;
            if owner.plan().cost>0 {let admission=owner.admission();let gate=crate::spending::Gate::new(owner.path(),admission.account(),admission.channel(),admission.role().rid,&admission.role().server_id,owner.policy().ok_or(Error::Proof)?.clone()).map_err(|_|Error::Proof)?.with_full_approval(admission.full_approval());
                gate.reserve_heaven_in(db,owner).map_err(|e|if e==crate::spending::Error::Pending {Error::Pending}else{Error::Invalid})?;}
            if !validate_schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO heaven_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            scoped_records(db,self.role_owner.as_ref())?;Ok(())
        })?;Ok(HeavenPermit {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl HeavenPermit {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error> {
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;
            let existing=scoped_records(db,journal.role_owner.as_ref())?;
            let awaiting_send=matches!(record.state.as_str(),"handed"|"wire_entered");
            if awaiting_send {
                Self::check_other_pending(&journal,&self.record,&existing)?;
                super::recruit::foreign_heaven(db,&journal,Some(&owner),owner.admission().day().map_err(|_|Error::Proof)?)?;
            }
            if record.before.plan.cost>0&&matches!(record.state.as_str(),"complete"|"not_sent") {
                let (state,spent)=if record.state=="complete" {("confirmed",Some(record.known.as_ref().ok_or(Error::Proof)?.facts["diamondSpent"].as_i64().ok_or(Error::Proof)?))}else{("cancelled",None)};
                let changed=db.execute("UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=? AND state='pending' AND reserved=? AND category=?",
                    params![state,spent,chrono::Utc::now().timestamp(),record.before.attempt,journal.identity,record.before.plan.cost,record.before.plan.category()]).map_err(|_|Error::Storage)?;
                if changed!=1 {return Err(Error::Changed);}
            }
            // The full row replay above validated the original Before,
            // and the exact old row is still required by the UPDATE.
            record.validate_transition_fields(db)?;
            let changed=db.execute("UPDATE heaven_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}
            // Handoff, wire staging and ACK each leave the validated reward
            // chain and pending set unchanged. The new fields were checked
            // above, and the guarded UPDATE must match the exact old row.
            if !matches!(record.state.as_str(),"handed"|"wire_entered"|"ack") {scoped_records(db,journal.role_owner.as_ref())?;}
            Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="reserved" {return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::heaven_native::test_point("wire-sql",&self.owner);
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="handed" {return Err(Error::Changed);}
            record.wire=Some(Wire {floor,body:body.into(),wire:wire.into()});record.state="wire_entered".into();record.version=2;Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|record| {if record.state!="wire_entered" {return Err(Error::Changed);}
            record.ack=Some(Fact::capture(packet)?);record.state="ack".into();record.version=3;Ok(())})
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[domain::Read],facts:Value,
        check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        self.change(check,|record| {if record.state!="ack" {return Err(Error::Changed);}
            record.known=Some(Known {history:history.iter().map(Fact::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts});
            record.state=if record.known.as_ref().is_some_and(|known|known.facts["partial"]==true) {"partial"}else{"complete"}.into();record.version=5;Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|record| {if !matches!(record.state.as_str(),"reserved"|"handed"|"wire_entered") {return Err(Error::Changed);}
            record.wire=None;record.state="not_sent".into();record.version+=1;Ok(())})
    }
}


impl Journal {
    // This is a read-only observation of the exact original owner after a
    // transaction may have committed before its final CURRENT returned an error.
    pub(crate) fn recover_heaven(&self,owner:&HeavenOwner)->Result<Option<HeavenPermit>,Error> {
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
        Ok(original.map(|record|HeavenPermit {journal:self.clone(),owner:owner.clone(),record}))
    }
}
impl HeavenPermit {
    fn check_other_pending(journal:&Journal,record:&Record,rows:&[Record])->Result<(),Error>{
        journal.check_bound_role(record.before.role.rid,&record.before.role.server)?;
        let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
        for row in rows {
            if row.before.attempt!=record.before.attempt&&row.pending() {
                let key=crate::legacy_giftcode::role_digest(row.before.role.rid,&row.before.role.server).map_err(|_|Error::Storage)?;
                if role.includes(&row.before.identity,&key) {return Err(Error::Pending);}
            }
        }
        Ok(())
    }
    pub(crate) fn confirmed_original(&self)->Result<Option<(Value,Value)>,Error> {
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        self.record.validate_record(&db)?;let actual:Option<String>=db.query_row("SELECT record_json FROM heaven_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()) {return Err(Error::Changed);}
        rows(&db)?;drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if !matches!(self.record.state.as_str(),"complete"|"partial") {return Ok(None);}
        let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

impl HeavenPermit{
 pub(crate) fn terminal_original(&self)->Result<bool,Error>{Ok(self.confirmed_original()?.is_some())}
 pub(crate) fn not_sent_original(&self)->Result<bool,Error>{let terminal=self.confirmed_original()?;Ok(terminal.is_none()&&self.record.state=="not_sent")}
 pub(crate) fn confirmed_parts_original(&self)->Result<Option<(Vec<Packet>,Vec<Packet>,Vec<domain::Read>)>,Error>{if self.confirmed_original()?.is_none(){return Ok(None);}let known=self.record.known.as_ref().ok_or(Error::Storage)?;
  Ok(Some((known.history.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.after.iter().map(Fact::packet).collect::<Result<_,_>>()?,known.reads.clone())))}
}

impl HeavenPermit {
    /// Full original native replay; caller owns the already-held SQL lease.
    pub(crate) fn socket_current_in(&self,db:&Connection,command:u16,floor:u64,body:&[u8])->Result<(),Error>{
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let values=rows(db)?;
        let actual=values.iter().find(|row|row.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        // The permit captured its immutable original Before at construction.
        // rows() replays the database proof; compare it byte-for-byte with the permit.
        if encode(actual)?!=encode(&self.record)?{return Err(Error::Changed);}
        Self::check_other_pending(&self.journal,&self.record,&values)?;
        super::recruit::foreign_heaven(db,&self.journal,Some(&self.owner),self.owner.admission().day().map_err(|_|Error::Proof)?)?;
        
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||command!=self.owner.plan().command()||wire.floor!=floor||wire.body!=body{return Err(Error::Changed);}
        
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
