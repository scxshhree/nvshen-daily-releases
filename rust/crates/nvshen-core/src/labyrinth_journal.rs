//! Original free exploration attempts; no fabricated diamond transaction.
use super::*;
#[path="labyrinth_archives.rs"] mod archives;
#[path="labyrinth_recovery.rs"] mod recovery;
pub(crate) use archives::{archived_debits,unrelated_daily_debits};
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,labyrinth_native::LabyrinthOwner},labyrinth as domain};
use serde::{Serialize,Deserialize};
use std::collections::{BTreeSet,BTreeMap};
use rusqlite::OptionalExtension;
const TABLE:&str="labyrinth_attempts_v1";
const SQL:&str="CREATE TABLE labyrinth_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
const LIMIT:usize=128*1024*1024;
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Fact{sequence:u64,command:u16,body:Vec<u8>,data:Value}
impl Fact{
    fn capture(packet:&Packet)->Result<Self,Error>{
        domain::native(Codec::bundled().map_err(|_|Error::Proof)?,packet).map_err(|_|Error::Proof)?;
        Ok(Self{sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or(Error::Proof)?})
    }
    fn packet(&self)->Result<Packet,Error>{
        let packet=Packet{sequence:self.sequence,command:self.command,body:self.body.clone().into(),tail:Vec::new().into(),data:Some(self.data.clone())};
        domain::native(Codec::bundled().map_err(|_|Error::Storage)?,&packet).map_err(|_|Error::Storage)?;Ok(packet)
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct StoredRole{rid:u32,server:String,name:String,level:u16}
impl StoredRole{
    fn capture(role:&Role)->Self{Self{rid:role.rid,server:role.server_id.clone(),name:role.name.clone(),level:role.level}}
    fn role(&self)->Role{Role{rid:self.rid,server_id:self.server.clone(),name:self.name.clone(),level:self.level}}
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Before{schema:u8,attempt:String,run:String,identity:String,account:String,channel:String,role:StoredRole,
    day:i64,source:Value,options:Value,policy:Option<crate::spending::Policy>,native:Vec<Fact>,reads:Vec<domain::Read>,snapshot:domain::Snapshot,plan:domain::Plan,body:Vec<u8>}
impl Before{
    fn snapshot(&self,codec:&Codec,packets:&[Packet],reads:&[domain::Read])->Result<domain::Snapshot,Error>{
        let read=if self.plan.phase==domain::Phase::MerchantBuy&&self.reads.len()==domain::MERCHANT_READ_COMMANDS.len(){domain::merchant_snapshot}else{domain::snapshot};
        read(codec,&self.role.role(),packets,reads).map_err(|_|Error::Storage)
    }
    fn capture(owner:&LabyrinthOwner)->Result<Self,Error>{
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let before=Self{schema:1,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,options:admission.options().saved().clone(),policy:owner.policy().cloned(),native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.plan().command(),owner.plan().values()).map_err(|_|Error::Proof)?};
        before.validate()?;Ok(before)
    }
    fn validate(&self)->Result<(),Error>{
        super::pure_proof_cache::validate(super::pure_proof_cache::Family::LabyrinthBefore,&encode(self)?,||self.validate_original())
    }
    fn validate_original(&self)->Result<(),Error>{
        if self.schema!=1||self.native.is_empty()||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())){return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let before=self.snapshot(codec,&packets,&self.reads)?;
        let time=before.time;
        if let Some(detail)=&self.plan.detail{
            let packet=Packet{command:detail.command(),sequence:detail.sequence,body:detail.body.clone().into(),data:Some(detail.raw.clone()),tail:Vec::new().into()};
            domain::native(codec,&packet).map_err(|_|Error::Storage)?;
            if detail.sequence>=self.native.first().ok_or(Error::Storage)?.sequence||self.plan.progress.confirmed.is_empty(){return Err(Error::Storage);}
            detail.current(&before.base,before.rooms.find(detail.room).map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?;
        }
        let options=domain::Options::parse(Some(&self.options)).map_err(|_|Error::Storage)?;
        if (self.plan.costs_diamonds()>0)!=self.policy.is_some(){return Err(Error::Storage);}if let Some(policy)=&self.policy{policy.validate().map_err(|_|Error::Storage)?;if self.plan.costs_diamonds()>policy.day_limit||self.plan.costs_diamonds()>policy.categories.get(self.plan.category()).copied().unwrap_or(0)||self.snapshot.money(3).map_err(|_|Error::Storage)?.checked_sub(self.plan.costs_diamonds()).is_none_or(|balance|balance<policy.reserve){return Err(Error::Storage);}}
        let merchant=self.plan.phase==domain::Phase::MerchantBuy;
        let initial=domain::Progress{skip_shop:self.plan.progress.skip_shop,..domain::Progress::initial()};
        let matches=if merchant{self.plan.progress==initial&&self.plan.original_time(i64::from(time))&&domain::Plan::merchant(&before.base,&before.shop,domain::uint(&self.plan.body,"id").map_err(|_|Error::Storage)?,&self.plan.progress).map_err(|_|Error::Storage)?==self.plan}
            else{options.writes()&&matches!(before.plan(&options,&self.plan.progress,self.plan.detail.as_ref()).map_err(|_|Error::Storage)?,domain::Selection::Action(plan)if plan==self.plan)};
        if before!=self.snapshot||!matches
            ||self.body!=codec.encode(self.plan.command(),self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["kind"]!="labyrinth-native-origin-v1"||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server||self.source["name"]!=self.role.name||self.source["grantsWire"]!=false
            ||crate::settings::labyrinth::source_record::replay_for(&self.source["sourceReceipt"],&self.account,&self.channel,&self.role.role()).map_err(|_|Error::Storage)?!=self.options
            ||self.source["sessionNonce"].as_str().is_none_or(|nonce|!nonce.starts_with("SessionNonce(")||!nonce.ends_with(')'))
        {return Err(Error::Storage);}Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Wire{floor:u64,body:Vec<u8>,wire:Vec<u8>}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Known{history:Vec<Fact>,after:Vec<Fact>,reads:Vec<domain::Read>,controls:Vec<domain::Control>,facts:Value}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct DurableControl{control:domain::Control,trigger:Fact,written:bool}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Record{before:Before,state:String,version:u8,wire:Option<Wire>,ack:Option<Fact>,controls:Vec<DurableControl>,known:Option<Known>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    readback:Option<recovery::Readback>}
impl Record{
    fn paid(&self,db:&Connection,name:&str)->Result<(),Error>{
        if self.before.plan.costs_diamonds()==0{return Ok(());}if !matches!(name,"main"|"guildsecret_economic"){return Err(Error::Storage);}
        let actual:(String,i64,String,u64,Option<u64>,u64,String)=db.query_row(&format!("SELECT identity,day,category,reserved,spent,income,state FROM {name}.entries WHERE id=?"),[&self.before.attempt],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?))).map_err(|_|Error::Storage)?;
        let(spent,income,state)=match self.state.as_str(){"complete"=>{let facts=&self.known.as_ref().ok_or(Error::Storage)?.facts;let spent=if facts["accepted"]==true{self.before.plan.costs_diamonds()}else{0};let income=facts["resources"]["diamondIncome"].as_u64().ok_or(Error::Storage)?;(Some(spent),income,"confirmed")},"not_sent"=>(None,0,"cancelled"),_=>(None,0,"pending")};
        let (spent,income,state)=match &self.readback {
            Some(proof)=>(Some(self.before.plan.costs_diamonds()),proof.income,"confirmed"),
            None=>(spent,income,state),
        };
        if actual!=(self.before.identity.clone(),self.before.day,self.before.plan.category().into(),self.before.plan.costs_diamonds(),spent,income,state.into()){return Err(Error::Storage);}Ok(())
    }
    fn pending(&self)->bool{self.readback.is_none() && !matches!(self.state.as_str(),"complete"|"not_sent")}
    // A previous read of an optional shelf cannot authorize a purchase and
    // never changed the room. Keep its original state for audit and transfer.
    fn blocks_action(&self) -> bool {
        self.pending() && !(self.before.plan.phase == domain::Phase::ShopBrowse
            && self.before.plan.body["action"] == 0 && self.before.plan.costs.is_empty()
            && self.before.plan.body["ext_list"].as_array().is_some_and(Vec::is_empty))
    }
    fn validate(&self)->Result<(),Error>{
        super::pure_proof_cache::validate(super::pure_proof_cache::Family::Labyrinth,&encode(self)?,||self.validate_original())
    }
    fn validate_original(&self)->Result<(),Error>{
        self.before.validate()?;
        let expected=match self.state.as_str(){"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),"wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"complete"=>(4,true,true,true),
            "not_sent" if matches!(self.version,1..=3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected||self.controls.len()>8192
            ||!self.controls.is_empty()&&(!matches!(self.state.as_str(),"ack"|"complete")||!self.before.plan.is_battle()){return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        let mut last=self.before.reads.iter().rev().find_map(|read|domain::outbound(codec,read.command,&read.wire,&read.body).ok().flatten()).ok_or(Error::Storage)?;
        if let Some(wire)=&self.wire{
            let next=domain::outbound(codec,self.before.plan.command(),&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            if wire.floor!=self.before.snapshot.cursor||wire.body!=self.before.body||last.0.checked_add(1)!=Some(next.0)
                ||next.1<self.before.snapshot.time||u64::from(next.1)>=u64::from(self.before.snapshot.time)+9||!self.before.plan.original_time(i64::from(next.1)){return Err(Error::Storage);}last=next;
        }
        if let Some(ack)=&self.ack{ack.packet()?;if (ack.command!=self.before.plan.command()&&!self.before.plan.result_push(ack.command))||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor{return Err(Error::Storage);}}
        let mut seen=BTreeSet::new();let mut control_floor=self.before.snapshot.cursor;
        for(index,durable)in self.controls.iter().enumerate(){
            domain::control_valid(codec,&self.before.snapshot,&durable.control,&durable.trigger.packet()?).map_err(|_|Error::Storage)?;
            if durable.control.floor<control_floor||!seen.insert((durable.control.trigger,durable.control.command))||!durable.written&&index+1!=self.controls.len()
                ||self.ack.as_ref().is_none_or(|ack|ack.data["code"]!=1&&ack.data["code"]!=2){return Err(Error::Storage);}control_floor=durable.control.floor;
        }
        if let Some(proof)=&self.readback{proof.validate(self)?;}
        if let Some(known)=&self.known{
            let history=known.history.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let mut cursor=self.before.snapshot.cursor;
            for packet in &history{if cursor.checked_add(1)!=Some(packet.sequence){return Err(Error::Storage);}cursor=packet.sequence;}
            let ack=self.ack.as_ref().ok_or(Error::Storage)?;
            if known.history.iter().filter(|fact|fact.command==ack.command).count()!=1||!known.history.contains(ack)
                ||known.after.iter().any(|fact|!known.history.contains(fact))||known.after.last().map(|fact|fact.sequence)!=Some(cursor){return Err(Error::Storage);}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let after=self.before.snapshot(codec,&packets,&known.reads)?;let time=after.time;
            if time<self.before.snapshot.time||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.before.day
                ||domain::delivered(codec,&self.before.snapshot,&after,&self.before.plan,&ack.packet()?,&history,&known.controls).map_err(|_|Error::Storage)?!=known.facts{return Err(Error::Storage);}
            let native=known.controls.iter().filter(|control|control.trigger>0).collect::<Vec<_>>();
            if native.len()!=self.controls.len(){return Err(Error::Storage);}
            for(control,durable)in native.iter().zip(&self.controls){if !durable.written||*control!=&durable.control||!known.history.contains(&durable.trigger){return Err(Error::Storage);}}
            let mut order_floor=self.before.snapshot.cursor;
            for control in &known.controls{
                if control.floor<order_floor||control.through<control.floor||control.through>cursor{return Err(Error::Storage);}order_floor=control.floor;
                if let Some(next)=domain::outbound(codec,control.command,&control.wire,&control.body).map_err(|_|Error::Storage)?{
                    if last.0.checked_add(1)!=Some(next.0)||next.1<last.1||!self.before.plan.original_time(i64::from(next.1)){return Err(Error::Storage);}last=next;
                }
                if control.trigger==0{
                    let expected=known.reads.iter().any(|read|read.command==control.command&&read.floor==control.floor&&read.through==control.through&&read.body==control.body&&read.wire==control.wire);
                    if !expected&&control.command!=1199||control.body!=codec.encode(control.command,&json!({})).map_err(|_|Error::Storage)?||control.through<=control.floor{return Err(Error::Storage);}
                    if !known.history.iter().any(|fact|fact.sequence>control.floor&&fact.sequence<=control.through&&fact.command==if control.command==10300{10301}else{control.command}){return Err(Error::Storage);}
                }
            }
            if known.reads.iter().any(|read|known.controls.iter().filter(|control|control.trigger==0&&control.command==read.command&&control.floor==read.floor&&control.through==read.through&&control.body==read.body&&control.wire==read.wire).count()!=1){return Err(Error::Storage);}
        }Ok(())
    }
}
fn encode<T:Serialize>(value:&T)->Result<String,Error>{let raw=serde_json::to_string(value).map_err(|_|Error::Storage)?;if raw.len()>LIMIT{return Err(Error::Storage);}Ok(raw)}
fn schema(db:&Connection,name:&str)->Result<bool,Error>{
    if !matches!(name,"main"|"guildsecret_economic"){return Err(Error::Storage);}
    let found:Option<(String,String,String)>=db.query_row(&format!("SELECT name,type,sql FROM {name}.sqlite_master WHERE name=? COLLATE NOCASE"),[TABLE],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((actual,kind,sql))=found else{return Ok(false);};if actual!=TABLE||kind!="table"||sql!=SQL{return Err(Error::Storage);}
    let triggers:u32=db.query_row(&format!("SELECT COUNT(*) FROM {name}.sqlite_master WHERE type='trigger' AND tbl_name=?"),[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare(&format!("PRAGMA {name}.index_list(labyrinth_attempts_v1)")).map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?))).map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_labyrinth_attempts_v1_1".into(),true,"pk".into(),false)]{return Err(Error::Storage);}Ok(true)
}
type SharedRecord=std::sync::Arc<Record>;
// Only the canonical parse is shared. SQL identity, ordering, linked charges,
// native ownership and the complete progress chain are checked on every read.
// Async actors can move between workers after the preflight read.
static RECENT: std::sync::Mutex<std::collections::VecDeque<(String, SharedRecord)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
fn replay(raw:&str)->Result<SharedRecord,Error>{
    let cacheable=!crate::migration_lineage::active() && raw.len()<=16*1024*1024;
    if cacheable {
        if let Some(hit)=RECENT.lock().ok().and_then(|mut cache|{

            let index=cache.iter().position(|(bytes,_)|bytes==raw)?;
            let entry=cache.remove(index)?;
            let record=entry.1.clone();
            cache.push_back(entry);
            Some(record)
        }) {return Ok(hit);}
    }
    let record:Record=serde_json::from_str(raw).map_err(|_|Error::Storage)?;
    if encode(&record)?!=raw{return Err(Error::Storage);}
    super::pure_proof_cache::validate(super::pure_proof_cache::Family::Labyrinth,raw,||record.validate_original())?;
    let record=SharedRecord::new(record);
    if cacheable {
        if let Ok(mut cache) = RECENT.lock() {
            if let Some((_, prior)) = cache.iter().find(|(text, _)| text == raw) {
                return Ok(prior.clone());
            }
            let mut bytes = cache.iter().map(|(raw, _)| raw.len()).sum::<usize>();
            let limit = if cfg!(all(windows, target_pointer_width="64")) { 144 } else { 96 };
            while cache.len() >= 96 || bytes + raw.len() > limit * 1024 * 1024 {
                let Some((removed, _)) = cache.pop_front() else { break; };
                bytes -= removed.len();
            }
            cache.push_front((raw.to_owned(), record.clone()));
        }
    }
    Ok(record)
}
fn rows(db:&Connection)->Result<Vec<SharedRecord>,Error>{rows_at(db,"main")}
fn rows_at(db:&Connection,name:&str)->Result<Vec<SharedRecord>,Error>{
    scan(db,name,None)
}
fn scoped_rows(db:&Connection,name:&str,owner:&super::role_owner::RoleOwner)->Result<Vec<SharedRecord>,Error>{
    scan(db,name,Some(owner))
}
fn scan(db:&Connection,name:&str,owner:Option<&super::role_owner::RoleOwner>)->Result<Vec<SharedRecord>,Error>{
    if !schema(db,name)?{return Ok(Vec::new());}
    let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {name}.labyrinth_attempts_v1 WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid")).map_err(|_|Error::Storage)?;
    let mut query=statement.query(params![owner.map(|r|r.identity()),owner.map(|r|r.role_key())]).map_err(|_|Error::Storage)?;let mut result=Vec::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();
    let mut chains=BTreeMap::<(String,String),(domain::Progress,Option<SharedRecord>,SharedRecord)>::new();
    while let Some(row)=query.next().map_err(|_|Error::Storage)?{
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT{return Err(Error::Storage);}
        let record=crate::migration_lineage::with_record_at(db,name,&raw,||replay(&raw),|_|Error::Storage)?;
        record.paid(db,name)?;
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role
            ||!ids.insert(record.before.attempt.clone())||record.blocks_action()&&!pending.insert(role){return Err(Error::Storage);}
        let entry=chains.entry((record.before.identity.clone(),record.before.run.clone())).or_insert_with(||(domain::Progress{skip_shop:record.before.plan.progress.skip_shop,..domain::Progress::initial()},None,record.clone()));
        if record.before.source!=entry.2.before.source{return Err(Error::Storage);}
        let options=domain::Options::parse(Some(&record.before.options)).map_err(|_|Error::Storage)?;
        let mut expected=entry.0.clone();
        if record.before.plan.phase!=domain::Phase::MerchantBuy{
            loop{match record.before.snapshot.plan(&options,&expected,record.before.plan.detail.as_ref()).map_err(|_|Error::Storage)?{
                domain::Selection::Deferred(id,reason)=>{let room=record.before.snapshot.rooms.find(id).map_err(|_|Error::Storage)?;expected.defer(&record.before.snapshot.base,room,&reason).map_err(|_|Error::Storage)?;},_=>break,
            }}
        }
        if record.before.plan.progress!=expected{return Err(Error::Storage);}
        if let Some(previous)=&entry.1{
            let known=previous.known.as_ref().ok_or(Error::Storage)?;
            if known.after!=record.before.native{return Err(Error::Storage);}
            let expected_detail:Option<domain::Detail>=if known.facts["detail"].is_null(){None}else{Some(serde_json::from_value(known.facts["detail"].clone()).map_err(|_|Error::Storage)?)};
            if record.before.plan.detail.is_some()&&record.before.plan.detail!=expected_detail{return Err(Error::Storage);}
            if expected_detail.is_some()&&record.before.plan.detail.is_none()&&matches!(previous.before.plan.phase,domain::Phase::DialogueDetail|domain::Phase::QuestionDetail|domain::Phase::QuestionAnswer){return Err(Error::Storage);}
        }else if record.before.plan.detail.is_some(){return Err(Error::Storage);}
        entry.0=expected;
        if record.state=="complete"{
            let known=record.known.as_ref().ok_or(Error::Storage)?;
            if known.facts["accepted"]==true{entry.0=entry.0.advance(&record.before.plan,&record.before.attempt,known.facts["roomCompleted"].as_bool().ok_or(Error::Storage)?,known.facts["fightWon"].as_bool().ok_or(Error::Storage)?,known.facts["stopAfterLoss"].as_bool().ok_or(Error::Storage)?).map_err(|_|Error::Storage)?;}
            entry.1=Some(record.clone());
        }
        result.push(record);
    }Ok(result)
}
pub(super) fn validate_schema(db:&Connection)->Result<bool,Error>{schema(db,"main")}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error>{if rows(db)?.iter().any(|record|record.blocks_action()){return Err(Error::Pending);}Ok(())}
pub(crate) fn check_daily_reward_scope(db:&Connection,owner:&super::role_owner::RoleOwner,day:i64,attached:bool)->Result<(),Error>{
    let schema=if attached {if db.is_autocommit(){return Err(Error::Proof);} "guildsecret_economic"}else{"main"};
    for r in scoped_rows(db,schema,owner)? {
        let b=&r.before;
        let key=crate::legacy_giftcode::role_digest(b.role.rid,&b.role.server).map_err(|_|Error::Storage)?;
        if !r.blocks_action() || !owner.includes(&b.identity,&key){continue;}
        if (owner.exploration_review_day().is_some() && owner.identity()!=b.identity)
            || !owner.matches_role(b.role.rid,&b.role.server) || b.day<=0 || b.day>=day || (b.day<day-1 && (owner.identity()!=b.identity || !crate::spending::is_full_approval_active()))
            || !matches!(b.plan.phase,domain::Phase::QuestionAnswer|domain::Phase::Fight)
            || !b.plan.costs.is_empty() || r.state!="ack" || r.wire.is_none()
            || !r.ack.as_ref().is_some_and(|a|a.command==20620 && a.data["room_id"]==b.plan.room
                && a.data["action"]==b.plan.body["action"] && matches!(a.data["code"].as_u64(),Some(1|2))) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    if let Some(day)=owner.exploration_review_day() {
        return check_daily_reward_scope(db,owner,day,false);
    }
    for record in scoped_rows(db,"main",owner)?{let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if record.blocks_action()&&owner.includes(&record.before.identity,&role){return Err(Error::Pending);}}Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error>{
    if rows(db)?.iter().any(|record|record.blocks_action()&&record.before.identity==identity){return Err(Error::Pending);}Ok(())
}
pub(crate) fn check_owned_pending(db:&Connection,journal:&Journal,owner:&LabyrinthOwner)->Result<(),Error>{
    let expected=Before::capture(owner)?;let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if journal.path!=owner.path()||journal.identity!=expected.identity||!role.matches_role(expected.role.rid,&expected.role.server){return Err(Error::Proof);}
    let mut found=false;
    for record in scoped_rows(db,"main",role)?{
        if record.before.attempt==expected.attempt{if found||record.before!=expected{return Err(Error::Changed);}found=true;}
        else if record.blocks_action()&&role.includes(&record.before.identity,&crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?){return Err(Error::Pending);}
    }if !found{return Err(Error::Changed);}Ok(())
}
pub(crate) fn check_receipt_role_pending_at(db:&Connection,rid:u32,server:&str)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}let role=crate::legacy_giftcode::role_digest(rid,server).map_err(|_|Error::Proof)?;
    for record in rows_at(db,"guildsecret_economic")?{if record.blocks_action()&&crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?==role{return Err(Error::Pending);}}Ok(())
}
pub(crate) fn check_attached_role(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}
    for record in scoped_rows(db,"guildsecret_economic",owner)?{
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if record.blocks_action()&&owner.includes(&record.before.identity,&role){return Err(Error::Pending);}
    }Ok(())
}
pub(crate) struct LabyrinthPermit{journal:Journal,owner:LabyrinthOwner,record:Record}
impl Journal{
    fn maze_rows(&self,db:&Connection)->Result<Vec<SharedRecord>,Error>{
        scoped_rows(db,"main",self.role_owner.as_ref().ok_or(Error::Proof)?)
    }
    pub(crate) fn labyrinth_pending(&self)->Result<bool,Error>{
        self.checked_paths()?;if !self.path.try_exists().map_err(|_|Error::Storage)?{return Ok(false);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;let tx=db.transaction().map_err(|_|Error::Storage)?;
        let result=if let Some(owner)=&self.role_owner{check_role_pending(&tx,owner)}else{
            #[cfg(test)]{check_identity_pending(&tx,&self.identity)}
            #[cfg(not(test))]{Err(Error::Proof)}
        };
        self.checked_paths()?;tx.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;
        result.map(|()|false).or_else(|error|if error==Error::Pending{Ok(true)}else{Err(error)})
    }
    pub(crate) fn reserve_labyrinth(&self,owner:&LabyrinthOwner,mut check:impl FnMut()->Result<(),String>)->Result<LabyrinthPermit,Error>{
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity{return Err(Error::Proof);}self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record{before,state:"reserved".into(),version:0,wire:None,ack:None,controls:Vec::new(),known:None,readback:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db|{
            super::recruit::foreign_labyrinth(db,self,owner,false)?;
            let plan=&record.before.plan;
            if plan.phase==domain::Phase::MerchantBuy&&(plan.start!=0||plan.end!=0)
                &&self.maze_rows(db)?.iter().any(|old|old.state=="complete"
                    &&old.before.role.rid==record.before.role.rid&&old.before.role.server==record.before.role.server
                    &&old.before.plan.phase==domain::Phase::MerchantBuy&&old.before.plan.start==plan.start
                    &&old.before.plan.end==plan.end&&old.before.plan.body==plan.body)
            {return Err(Error::Changed);}
            if record.before.plan.costs_diamonds()>0{let policy=record.before.policy.as_ref().ok_or(Error::Proof)?.clone();let gate=crate::spending::Gate::new(&self.path,owner.admission().account(),owner.admission().channel(),owner.admission().role().rid,&owner.admission().role().server_id,policy).map_err(|_|Error::Proof)?.with_full_approval(owner.admission().full_approval());gate.reserve_labyrinth_in(db,owner).map_err(|error|if error==crate::spending::Error::Pending{Error::Pending}else{Error::Proof})?;}
            if !schema(db,"main")?{db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO labyrinth_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            self.maze_rows(db)?;Ok(())
        })?;Ok(LabyrinthPermit{journal:self.clone(),owner:owner.clone(),record})
    }
    pub(crate) fn recover_labyrinth(&self,owner:&LabyrinthOwner)->Result<Option<LabyrinthPermit>,Error>{
        owner.journal_current().map_err(|_|Error::Storage)?;let expected=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=expected.identity{return Err(Error::Proof);}self.check_bound_role(expected.role.rid,&expected.role.server)?;
        self.checked_paths()?;if !self.path.try_exists().map_err(|_|Error::Storage)?{return Ok(None);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;let tx=db.transaction().map_err(|_|Error::Storage)?;
        let record=self.maze_rows(&tx)?.into_iter().find(|record|record.before.attempt==expected.attempt);
        if record.as_ref().is_some_and(|record|record.before!=expected){return Err(Error::Changed);}
        self.checked_paths()?;tx.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;owner.journal_current().map_err(|_|Error::Storage)?;
        Ok(record.map(|record|LabyrinthPermit{journal:self.clone(),owner:owner.clone(),record:(*record).clone()}))
    }
}
impl LabyrinthPermit{
    fn change(&mut self,foreign:bool,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error>{
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db|{
            owner.original().map_err(|_|Error::Proof)?;
            if !foreign{journal.maze_rows(db)?;}
            if foreign{super::recruit::foreign_labyrinth(db,&journal,&owner,true)?;owner.policy_current_in(db)?;}
            if record.before.plan.costs_diamonds()>0&&matches!(record.state.as_str(),"complete"|"not_sent"){
                let(spent,income,state)=if record.state=="complete"{let facts=&record.known.as_ref().ok_or(Error::Proof)?.facts;(Some(if facts["accepted"]==true{record.before.plan.costs_diamonds()}else{0}),facts["resources"]["diamondIncome"].as_u64().ok_or(Error::Proof)?,"confirmed")}else{(None,0,"cancelled")};
                let changed=db.execute("UPDATE entries SET spent=?,income=?,state=?,updated=? WHERE id=? AND identity=? AND day=? AND category=? AND reserved=? AND spent IS NULL AND income=0 AND state='pending'",params![spent,income,state,chrono::Utc::now().timestamp(),record.before.attempt,journal.identity,record.before.day,record.before.plan.category(),record.before.plan.costs_diamonds()]).map_err(|_|Error::Storage)?;if changed!=1{return Err(Error::Changed);}
            }
            record.validate()?;
            let changed=db.execute("UPDATE labyrinth_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1{return Err(Error::Changed);}journal.maze_rows(db)?;Ok(())
        })?;self.record=record;Ok(())
    }
    pub(crate) fn handed(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
        self.change(true,check,|record|{if record.state!="reserved"{return Err(Error::Changed);}record.state="handed".into();record.version=1;Ok(())})
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error>{
        let owner=self.owner.clone();self.change(true,move||owner.original(),|record|{
            if record.state!="handed"{return Err(Error::Changed);}record.wire=Some(Wire{floor,body:body.into(),wire:wire.into()});record.state="wire_entered".into();record.version=2;Ok(())
        })
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error>{
        // Persist an actual ACK as a fact even if a late foreign owner now
        // blocks future sends. This gives no new permission or settlement.
        let owner=self.owner.clone();self.change(false,move||owner.original(),|record|{
            if record.state!="wire_entered"{return Err(Error::Changed);}record.ack=Some(Fact::capture(packet)?);record.state="ack".into();record.version=3;Ok(())
        })
    }
    pub(crate) fn complete(&mut self,history:&[Packet],after:&[Packet],reads:&[domain::Read],controls:&[domain::Control],facts:Value,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
        self.change(true,check,|record|{
            if record.state!="ack"{return Err(Error::Changed);}
            record.known=Some(Known{history:history.iter().map(Fact::capture).collect::<Result<_,_>>()?,after:after.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),controls:controls.to_vec(),facts});
            record.state="complete".into();record.version=4;Ok(())
        })
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error>{
        let owner=self.owner.clone();self.change(false,move||owner.never_entered(),|record|{
            if !matches!(record.state.as_str(),"reserved"|"handed"|"wire_entered"){return Err(Error::Changed);}
            record.wire=None;record.state="not_sent".into();record.version+=1;Ok(())
        })
    }
    pub(crate) fn control_wire(&mut self,control:&domain::Control,packet:&Packet,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
        let trigger=Fact::capture(packet)?;let control=control.clone();self.change(true,check,|record|{
            if record.state!="ack"||!record.before.plan.is_battle()||record.controls.last().is_some_and(|control|!control.written){return Err(Error::Changed);}
            record.controls.push(DurableControl{control,trigger,written:false});Ok(())
        })
    }
    pub(crate) fn control_written(&mut self,control:&domain::Control,check:impl FnMut()->Result<(),String>)->Result<(),Error>{
        let control=control.clone();self.change(false,check,|record|{let proof=record.controls.last_mut().ok_or(Error::Changed)?;
            if proof.control!=control||proof.written{return Err(Error::Changed);}proof.written=true;Ok(())})
    }
    pub(crate) fn confirmed_original(&self)->Result<Option<(Value,Value)>,Error>{
        self.owner.journal_current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        self.record.validate()?;let actual:Option<String>=db.query_row("SELECT record_json FROM labyrinth_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()){return Err(Error::Changed);}self.journal.maze_rows(&db)?;drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if self.record.state!="complete"{return Ok(None);}let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let after=self.record.before.snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&packets,&known.reads)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

#[cfg(all(test,windows))]
#[test]
fn labyrinth_durable_role_roundtrip_is_symmetric_and_missing_binding_never_defaults(){
    let original=Role{rid:7,server_id:"ns_300".into(),name:"原绑定角色".into(),level:160};let stored=StoredRole::capture(&original);
    let raw=serde_json::to_value(&stored).unwrap();assert_eq!(raw,json!({"rid":7,"server":"ns_300","name":"原绑定角色","level":160}));
    let restored:StoredRole=serde_json::from_value(raw.clone()).unwrap();assert!(restored==stored);let role=restored.role();assert_eq!((role.rid,role.server_id,role.name,role.level),(7,"ns_300".into(),"原绑定角色".into(),160));
    for key in["rid","server","name","level"]{let mut missing=raw.clone();missing.as_object_mut().unwrap().remove(key);assert!(serde_json::from_value::<StoredRole>(missing).is_err());}
    let mut extra=raw;extra["serverId"]=json!("foreign");assert!(serde_json::from_value::<StoredRole>(extra).is_err());
}
pub(crate) struct LabyrinthSocketGuard{db:Connection,pair:crate::settings::GuildsecretCrossLock}
impl Drop for LabyrinthSocketGuard{fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
impl LabyrinthSocketGuard{pub(crate) fn connection(&self)->&Connection{&self.db}}
impl LabyrinthPermit{
    pub(crate) fn socket_guard(&self,command:u16,floor:u64,body:&[u8],control:Option<&domain::Control>,mut check:impl FnMut()->Result<(),String>)->Result<LabyrinthSocketGuard,Error>{
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let pair=self.owner.admission().cross().lock().map_err(|_|Error::Proof)?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_URI).map_err(|_|Error::Storage)?;
        db.busy_timeout(pair.remaining_sql().map_err(|_|Error::Proof)?).map_err(|_|Error::Storage)?;
        let attached=pair.attach(&db,true).map_err(|_|Error::Proof)?;db.busy_timeout(pair.remaining_sql().map_err(|_|Error::Proof)?).map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]let busy=super::labyrinth_sql_observer::before_begin(&db,pair.remaining_sql().map_err(|_|Error::Proof)?);
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]let _=busy.map(|busy|busy.acquired());
        let guard=LabyrinthSocketGuard{db,pair};
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;guard.pair.current().map_err(|_|Error::Proof)?;
        if attached{crate::receipts::Journal::attached_clear_on_day(&guard.db,&self.owner.admission().receipt_identities().map_err(|_|Error::Proof)?,Some(self.owner.admission().day().map_err(|_|Error::Proof)?))?;}
        super::recruit::foreign_labyrinth(&guard.db,&self.journal,&self.owner,true)?;
        self.owner.policy_current_in(&guard.db)?;
        let actual=self.journal.maze_rows(&guard.db)?.into_iter().find(|record|record.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if actual.before!=Before::capture(&self.owner)?||*actual!=self.record{return Err(Error::Changed);}
        if let Some(control)=control{
            let proof=actual.controls.last().ok_or(Error::Changed)?;
            if actual.state!="ack"||!actual.before.plan.is_battle()||proof.control!=*control||proof.written||control.command!=command||control.floor!=floor||control.through!=floor||control.body!=body{return Err(Error::Changed);}
        }else{
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||actual.before.plan.command()!=command||wire.floor!=floor||wire.body!=body{return Err(Error::Changed);}
        }
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;guard.pair.current().map_err(|_|Error::Proof)?;Ok(guard)
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
