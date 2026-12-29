//! Original free exploration attempts; no fabricated diamond transaction.
use super::*;
use crate::{codec::Codec,login::gateway::Role,transport::{Packet,interstellar_native::InterstellarOwner},interstellar as domain};
use serde::{Serialize,Deserialize};
use std::collections::{BTreeSet,BTreeMap};
use rusqlite::OptionalExtension;
const TABLE:&str="interstellar_attempts_v1";
const SQL:&str="CREATE TABLE interstellar_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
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
    day:i64,source:Value,options:Value,native:Vec<Fact>,reads:Vec<domain::Read>,snapshot:domain::Snapshot,plan:domain::Plan,body:Vec<u8>}
impl Before{
    fn capture(owner:&InterstellarOwner)->Result<Self,Error>{
        owner.original().map_err(|_|Error::Proof)?;let admission=owner.admission();
        let before=Self{schema:1,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:admission.identity().map_err(|_|Error::Proof)?,account:admission.account().into(),channel:admission.channel().into(),role:StoredRole::capture(admission.role()),day:admission.day().map_err(|_|Error::Proof)?,
            source:admission.evidence().map_err(|_|Error::Proof)?,options:admission.options().saved().clone(),native:owner.packets().iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:owner.reads().to_vec(),snapshot:owner.snapshot().clone(),
            plan:owner.plan().clone(),body:Codec::bundled().map_err(|_|Error::Proof)?.encode(owner.plan().command(),owner.plan().values()).map_err(|_|Error::Proof)?};
        before.validate()?;Ok(before)
    }
    fn validate_source(&self)->Result<(),Error>{if crate::settings::interstellar::source_record::replay_for(&self.source["sourceReceipt"],&self.account,&self.channel,&self.role.role()).map_err(|_|Error::Storage)?!=self.options{return Err(Error::Storage);}Ok(())}
    fn validate(&self)->Result<(),Error>{self.validate_source()?;self.validate_pure()}
    fn validate_pure(&self)->Result<(),Error>{let raw=encode(self)?;super::pure_proof_cache::validate(super::pure_proof_cache::Family::InterstellarBefore,&raw,||self.validate_native())}
    fn validate_native(&self)->Result<(),Error>{
        if self.schema!=1||self.native.is_empty()||self.native.len()>8192||self.role.rid==0
            ||crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server).map_err(|_|Error::Storage)?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())){return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;let packets=self.native.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let(mut before,time)=domain::native_snapshot(codec,&self.role.role(),&packets,&self.reads).map_err(|_|Error::Storage)?;
        if let Some(offer)=&self.snapshot.offer{
            if offer.sequence>=self.native.first().ok_or(Error::Storage)?.sequence||self.plan.progress.chain.is_empty(){return Err(Error::Storage);}
            offer.require(&before.map,before.map.tile(domain::number(&offer.raw,"line").map_err(|_|Error::Storage)?,domain::number(&offer.raw,"index").map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?).map_err(|_|Error::Storage)?;
            before.offer=Some(offer.clone());
        }
        let options=domain::Options::parse(Some(&self.options)).map_err(|_|Error::Storage)?;
        if !options.writes()||before!=self.snapshot
            ||domain::Plan::build(&before,&options,&self.plan.progress).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
                &&domain::Plan::tail_order(&before,&options,&self.plan.progress).map_err(|_|Error::Storage)?.as_ref()!=Some(&self.plan)
            ||self.body!=codec.encode(self.plan.command(),self.plan.values()).map_err(|_|Error::Storage)?
            ||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.day
            ||self.source["kind"]!="interstellar-native-origin-v1"||self.source["identity"]!=self.identity||self.source["rid"]!=self.role.rid||self.source["server"]!=self.role.server||self.source["name"]!=self.role.name||self.source["grantsWire"]!=false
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
    #[serde(default,skip_serializing_if="Option::is_none")] expired_cycle:Option<[Fact;3]>,
    #[serde(default,skip_serializing_if="Option::is_none")] team_readback:Option<(Vec<Fact>,Vec<domain::Read>)>}
impl Record{
    fn pending(&self)->bool{self.expired_cycle.is_none() && self.team_readback.is_none() && !matches!(self.state.as_str(),"complete"|"not_sent")}
    fn team_ack(&self)->bool{
        self.state=="ack" && self.before.plan.phase==domain::Phase::SaveTeam &&
        self.controls.is_empty() && self.expired_cycle.is_none() &&
        self.ack.as_ref().is_some_and(|a|a.command==28611 && a.data["flag"]==1)
    }
    fn can_readback(&self)->bool {
        use domain::Phase;
        let plan=&self.before.plan;
        if !self.controls.is_empty() || self.expired_cycle.is_some() || self.wire.is_none(){return false;}
        if self.state=="wire_entered" && self.ack.is_none(){
            return matches!(plan.phase,Phase::FreeHire|Phase::Order|Phase::Chest|Phase::Enter|Phase::Next);
        }
        if self.state!="ack" {return false;}
        let Some(a)=&self.ack else{return false;};
        if a.command!=plan.command(){return false;}
        match plan.phase {
            Phase::SaveTeam=>self.team_ack(),
            Phase::Enter|Phase::Next|Phase::Chest|Phase::Order=>a.data["flag"]==1,
            _=>(plan.is_fight() || matches!(plan.phase,Phase::ChooseRelic|Phase::Recover|Phase::Revive|Phase::FreeHire|Phase::AbandonShop)
                || plan.is_relic_offer()) && a.command==28600 && a.data["code"]==1 && a.data["action"]==plan.body["action"]
                && a.data["line"]==plan.line && a.data["index"]==plan.index,
        }
    }
    fn validate_team_readback(&self)->Result<(),Error>{
        let Some((frames,reads))=&self.team_readback else{return Ok(())};
        if !self.can_readback(){return Err(Error::Proof);}
        let packets=frames.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Proof)?,
            &self.before.role.role(),&packets,reads).map_err(|_|Error::Proof)?;
        let prior=&self.before.snapshot;
        let plan=&self.before.plan;
        let transition=matches!(plan.phase,domain::Phase::Enter|domain::Phase::Next);
        let expected=if transition {
            prior.cycle.current(&after.cycle,i64::from(after.time)).map_err(|_|Error::Proof)?;
            let floor=match plan.phase {
                domain::Phase::Enter if prior.map.floor==0 && plan.body==json!({})=>1,
                domain::Phase::Next if prior.map.claimed && (1..=2).contains(&prior.map.floor)
                    && plan.body==json!({"floor":prior.map.floor+1,"difficulty":1})=>prior.map.floor+1,
                _=>return Err(Error::Proof),
            };
            if after.map.floor!=floor || after.map.claimed || after.map.can_reward || after.map.line!=1
                || after.map.tiles.is_empty() || after.map.tile(after.map.line,after.map.index).is_err(){return Err(Error::Proof);}
            prior.team.clone()
        } else if plan.phase==domain::Phase::Order {domain::verify_order_readback(prior,&after,plan).map_err(|_|Error::Proof)?;prior.team.clone()} else if plan.phase==domain::Phase::Chest { domain::verify_chest_readback(prior,&after,plan).map_err(|_|Error::Proof)?;prior.team.clone() } else if plan.is_fight() {
            domain::verify_cleared_tile(prior,&after,plan).map_err(|_|Error::Proof)?;
            prior.team.clone()
        } else if plan.phase==domain::Phase::Offer {
            domain::verify_offer_readback(prior,&after,plan).map_err(|_|Error::Proof)?;
            prior.team.clone()
        } else if matches!(plan.phase,domain::Phase::ChooseRelic|domain::Phase::Recover|domain::Phase::Revive|domain::Phase::FreeHire|domain::Phase::AbandonShop) {
            domain::verify_event_readback(prior,&after,plan).map_err(|_|Error::Proof)?;
            prior.team.clone()
        } else {
            domain::Team::parse(plan.body.clone(),Some(&after.heroes)).map_err(|_|Error::Proof)?
        };
        if after.time<=prior.time || after.cycle.reset!=prior.cycle.reset || (!transition && after.map.floor!=prior.map.floor)
            || after.idle["is_in_combat"]!=0 || !(if plan.is_fight(){expected.matches_after_fight(&after.team,&after.heroes)}else{expected.same_deployment(&after.team)})
            || after.assets["gold"]!=prior.assets["gold"] || after.assets["red_gold"]!=prior.assets["red_gold"]
            || crate::spending::server_day(i64::from(after.time)).ok()!=Some(self.before.day){
            return Err(Error::Proof);
        }
        Ok(())
    }
    fn expired_fight(&self,now:i64)->bool {
        self.state=="ack" && self.before.plan.is_fight() && self.controls.is_empty()
            && self.ack.as_ref().is_some_and(|a|a.data["code"]==1)
            && i64::from(self.before.snapshot.cycle.reset)<=now
            && self.before.plan.cycle==self.before.snapshot.cycle.reset
    }
    fn validate_expiry(&self)->Result<(),Error> {
        let Some([role,cycle,clock])=&self.expired_cycle else{return Ok(())};
        for fact in [role,cycle,clock] {fact.packet()?;}
        let now=clock.data["time"].as_i64().ok_or(Error::Storage)?;
        if [role.command,cycle.command,clock.command]!=[10301,28602,1199]
            || !(role.sequence<cycle.sequence && cycle.sequence<clock.sequence)
            || role.data["rid"]!=self.before.role.rid || role.data["srv_id"]!=self.before.role.server
            || role.data["name"]!=self.before.role.name || !self.expired_fight(now)
            || domain::Cycle::parse(cycle.data.clone(),now).map_err(|_|Error::Storage)?.reset<=self.before.plan.cycle
        {return Err(Error::Storage);}
        Ok(())
    }
    fn validate(&self)->Result<(),Error>{self.before.validate_source()?;let raw=encode(self)?;self.validate_after_source(&raw)}
    fn validate_after_source(&self,canonical:&str)->Result<(),Error>{super::pure_proof_cache::validate(super::pure_proof_cache::Family::Interstellar,canonical,||self.validate_pure())}
    fn validate_pure(&self)->Result<(),Error>{
        self.before.validate_pure()?;
        self.validate_expiry()?;
        self.validate_team_readback()?;
        let expected=match self.state.as_str(){"reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),"wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),"complete"=>(4,true,true,true),
            "not_sent" if matches!(self.version,1..=3)=>(self.version,false,false,false),_=>return Err(Error::Storage)};
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected||self.controls.len()>8192
            ||!self.controls.is_empty()&&(!matches!(self.state.as_str(),"ack"|"complete")||!self.before.plan.is_fight()){return Err(Error::Storage);}
        let codec=Codec::bundled().map_err(|_|Error::Storage)?;
        let mut last=self.before.reads.iter().rev().find_map(|read|domain::outbound(codec,read.command,&read.wire,&read.body).ok().flatten()).ok_or(Error::Storage)?;
        if let Some(wire)=&self.wire{
            let next=domain::outbound(codec,self.before.plan.command(),&wire.wire,&wire.body).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            if wire.floor!=self.before.snapshot.cursor||wire.body!=self.before.body||last.0.checked_add(1)!=Some(next.0)
                ||next.1<self.before.snapshot.time||u64::from(next.1)>=u64::from(self.before.snapshot.time)+9||!self.before.plan.clock_valid(i64::from(next.1)){return Err(Error::Storage);}last=next;
        }
        if let Some(ack)=&self.ack{ack.packet()?;if ack.command!=self.before.plan.command()||ack.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor{return Err(Error::Storage);}}
        let mut seen=BTreeSet::new();let mut control_floor=self.before.snapshot.cursor;
        for(index,durable)in self.controls.iter().enumerate(){
            domain::validate_owned_control(codec,&self.before.snapshot,&durable.control,&durable.trigger.packet()?).map_err(|_|Error::Storage)?;
            if durable.control.floor<control_floor||!seen.insert((durable.control.trigger,durable.control.command))||!durable.written&&index+1!=self.controls.len()
                ||self.ack.as_ref().is_none_or(|ack|ack.data["code"]!=1){return Err(Error::Storage);}control_floor=durable.control.floor;
        }
        if let Some(known)=&self.known{
            let history=known.history.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let mut cursor=self.before.snapshot.cursor;
            for packet in &history{if cursor.checked_add(1)!=Some(packet.sequence){return Err(Error::Storage);}cursor=packet.sequence;}
            let ack=self.ack.as_ref().ok_or(Error::Storage)?;
            if known.history.iter().filter(|fact|fact.command==self.before.plan.command()).count()!=1||!known.history.contains(ack)
                ||known.after.iter().any(|fact|!known.history.contains(fact))||known.after.last().map(|fact|fact.sequence)!=Some(cursor){return Err(Error::Storage);}
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            let(after,time)=domain::native_snapshot(codec,&self.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
            if time<self.before.snapshot.time||crate::spending::server_day(i64::from(time)).map_err(|_|Error::Storage)?!=self.before.day
                ||domain::delivered(codec,&self.before.snapshot,&after,&self.before.plan,&ack.packet()?,&history,&known.controls).map_err(|_|Error::Storage)?!=known.facts{return Err(Error::Storage);}
            let native=known.controls.iter().filter(|control|control.trigger>0).collect::<Vec<_>>();
            if native.len()!=self.controls.len(){return Err(Error::Storage);}
            for(control,durable)in native.iter().zip(&self.controls){if !durable.written||*control!=&durable.control||!known.history.contains(&durable.trigger){return Err(Error::Storage);}}
            let mut order_floor=self.before.snapshot.cursor;
            for control in &known.controls{
                if control.floor<order_floor||control.through<control.floor||control.through>cursor{return Err(Error::Storage);}order_floor=control.floor;
                if let Some(next)=domain::outbound(codec,control.command,&control.wire,&control.body).map_err(|_|Error::Storage)?{
                    if last.0.checked_add(1)!=Some(next.0)||next.1<last.1||!self.before.plan.clock_valid(i64::from(next.1)){return Err(Error::Storage);}last=next;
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
    if !matches!(name,"main"|"interstellar_economic"|"guildsecret_economic"){return Err(Error::Storage);}
    let found:Option<(String,String,String)>=db.query_row(&format!("SELECT name,type,sql FROM {name}.sqlite_master WHERE name=? COLLATE NOCASE"),[TABLE],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(|_|Error::Storage)?;
    let Some((actual,kind,sql))=found else{return Ok(false);};if actual!=TABLE||kind!="table"||sql!=SQL{return Err(Error::Storage);}
    let triggers:u32=db.query_row(&format!("SELECT COUNT(*) FROM {name}.sqlite_master WHERE type='trigger' AND tbl_name=?"),[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut statement=db.prepare(&format!("PRAGMA {name}.index_list(interstellar_attempts_v1)")).map_err(|_|Error::Storage)?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?))).map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_interstellar_attempts_v1_1".into(),true,"pk".into(),false)]{return Err(Error::Storage);}Ok(true)
}
// Cache parsing only. Each scan still checks ownership, lineage and the full chain.
type ParsedRecord=std::sync::Arc<Record>;
fn parsed_record(raw:&str)->Result<ParsedRecord,Error>{
    const LIMIT_BYTES:usize=if cfg!(all(windows,target_pointer_width="64")){192*1024*1024}else{64*1024*1024};
    static CACHE:std::sync::Mutex<std::collections::VecDeque<(String,ParsedRecord)>>=
        std::sync::Mutex::new(std::collections::VecDeque::new());
    if let Ok(mut cache)=CACHE.lock(){
        if let Some(index)=cache.iter().position(|(text,_)|text==raw){
            let entry=cache.remove(index).ok_or(Error::Storage)?;
            let record=entry.1.clone();
            cache.push_back(entry);
            return Ok(record);
        }
    }
    let record:Record=serde_json::from_str(raw).map_err(|_|Error::Storage)?;
    if encode(&record)?!=raw{return Err(Error::Storage);}
    let record=ParsedRecord::new(record);
    if raw.len()<=LIMIT_BYTES && !record.pending(){
        if let Ok(mut cache)=CACHE.lock(){
            let mut bytes=cache.iter().map(|(text,_)|text.len()).sum::<usize>();
            while bytes+raw.len()>LIMIT_BYTES || cache.len()>=128 {
                if let Some((text,_))=cache.pop_front(){bytes-=text.len();}else{break;}
            }
            // Admit cold entries at the eviction end so a long scan cannot flush every hot row.
            cache.push_front((raw.to_owned(),record.clone()));
        }
    }
    Ok(record)
}
fn rows(db:&Connection)->Result<Vec<ParsedRecord>,Error>{rows_at(db,"main")}
fn rows_at(db:&Connection,name:&str)->Result<Vec<ParsedRecord>,Error>{scan_owned(db,name,None)}
fn scan_owned(db:&Connection,name:&str,owner:Option<&super::role_owner::RoleOwner>)->Result<Vec<ParsedRecord>,Error>{
    scan_filter(db,name,owner.map(|o|o.identity()),owner.map(|o|o.role_key()))
}
fn scan_filter(db:&Connection,name:&str,identity:Option<&str>,role_key:Option<&str>)->Result<Vec<ParsedRecord>,Error>{
    if !schema(db,name)?{return Ok(Vec::new());}
    let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {name}.interstellar_attempts_v1 WHERE ?2 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid")).map_err(|_|Error::Storage)?;
    let mut query=statement.query(params![identity,role_key]).map_err(|_|Error::Storage)?;let mut result=Vec::<ParsedRecord>::new();let mut ids=BTreeSet::new();let mut pending=BTreeSet::new();
    let mut chains=BTreeMap::<(String,String),(domain::Progress,Option<usize>,Value)>::new();
    // One SQL scan authenticates each exact source/role/options tuple once. The
    // set ends with this read; every later scan decrypts and replays it again.
    // Indices refer only to this scan's already authenticated immutable rows.
    // Compare the full tuple directly instead of serializing its large source
    // receipt for every row; no proof or authorization survives this scan.
    let mut authenticated_sources=Vec::<usize>::new();
    #[cfg(all(test,windows))]let scan_started=std::time::Instant::now();
    #[cfg(all(test,windows))]let mut scan_bytes=0usize;
    while let Some(row)=query.next().map_err(|_|Error::Storage)?{
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;if result.len()>=100000||raw.len()>LIMIT{return Err(Error::Storage);}
        #[cfg(all(test,windows))]{scan_bytes=scan_bytes.saturating_add(raw.len());}
        let record=parsed_record(&raw)?;
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if row.get::<_,String>(0).map_err(|_|Error::Storage)?!=record.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=record.before.identity||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=role
            ||!ids.insert(record.before.attempt.clone())||record.pending()&&!pending.insert(role){return Err(Error::Storage);}
        let authenticated=authenticated_sources.iter().any(|index|{
            let previous:&Record=&result[*index];
            record.before.source["sourceReceipt"]==previous.before.source["sourceReceipt"]
                &&record.before.account==previous.before.account&&record.before.channel==previous.before.channel
                &&record.before.role==previous.before.role&&record.before.options==previous.before.options
        });
        crate::migration_lineage::with_record_at(db,name,&raw,||{
            if !authenticated||crate::migration_lineage::active(){record.before.validate_source()?;}
            record.validate_after_source(&raw)
        },|_|Error::Storage)?;
        if !authenticated{authenticated_sources.push(result.len());}
        let options=domain::Options::parse(Some(&record.before.options)).map_err(|_|Error::Storage)?;
        let entry=chains.entry((record.before.identity.clone(),record.before.run.clone())).or_insert((domain::Progress::initial(),None,record.before.source.clone()));
        if record.before.source!=entry.2{return Err(Error::Storage);}
        let expected=entry.0.observed(&record.before.snapshot,&options).map_err(|_|Error::Storage)?;
        if record.before.plan.progress!=expected{return Err(Error::Storage);}
        if let Some(previous_index)=entry.1{
            let previous_record:&Record=result.get(previous_index).ok_or(Error::Storage)?;
            let previous=&previous_record.before;
            let known=previous_record.known.as_ref().ok_or(Error::Storage)?;
            if known.after!=record.before.native&&(!record.before.snapshot.terminal_double||!record.before.native.starts_with(&known.after)){return Err(Error::Storage);}
            let observed_offer=if matches!(previous.plan.phase,domain::Phase::Offer|domain::Phase::SelectShop)&&known.facts["accepted"]==true{
                let expected=match domain::Rules::bundled().and_then(|rules|rules.kind(previous.plan.event)).map_err(|_|Error::Storage)?{5=>28622,6=>28614,7=>28621,_=>return Err(Error::Storage)};
                let packet=known.history.iter().find(|packet|packet.command==expected).ok_or(Error::Storage)?.packet()?;
                Some(domain::Offer::capture(Codec::bundled().map_err(|_|Error::Storage)?,&packet,&record.before.snapshot.map,record.before.snapshot.map.tile(previous.plan.line,previous.plan.index).map_err(|_|Error::Storage)?,previous.plan.phase==domain::Phase::Offer).map_err(|_|Error::Storage)?)
            }else{None};
            if record.before.snapshot.offer!=observed_offer{return Err(Error::Storage);}
        }else if record.before.snapshot.offer.is_some(){return Err(Error::Storage);}
        entry.0=expected;
        if record.state=="complete"{
            let known=record.known.as_ref().ok_or(Error::Storage)?;
            if known.facts["accepted"]==true{entry.0=entry.0.advance(&record.before.plan,&record.before.attempt,known.facts["loss"].as_bool().ok_or(Error::Storage)?).map_err(|_|Error::Storage)?;}
            entry.1=Some(result.len());
        }
        result.push(record);
    }
    #[cfg(all(test,windows))]if scan_started.elapsed()>=Duration::from_millis(50){eprintln!("[interstellar-scan-cost] rows={} bytes={} source_replays={} elapsed_ms={}",result.len(),scan_bytes,authenticated_sources.len(),scan_started.elapsed().as_millis());}
    Ok(result)
}
pub(super) fn validate_schema(db:&Connection)->Result<bool,Error>{schema(db,"main")}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error>{if rows(db)?.iter().any(|r|r.pending()){return Err(Error::Pending);}Ok(())}
pub(crate) fn check_daily_reward_scope(db:&Connection,owner:&super::role_owner::RoleOwner,day:i64,attached:bool)->Result<(),Error>{
    let schema=if attached {if db.is_autocommit(){return Err(Error::Proof);} attached_economic(db)?}else{"main"};
    for r in scan_owned(db,schema,Some(owner))? {
        let b=&r.before;
        let key=crate::legacy_giftcode::role_digest(b.role.rid,&b.role.server).map_err(|_|Error::Storage)?;
        if !r.pending() || !owner.includes(&b.identity,&key){continue;}
        if (owner.exploration_review_day().is_some() && owner.identity()!=b.identity)
            || !owner.matches_role(b.role.rid,&b.role.server) || b.day<=0 || b.day>=day || (b.day<day-1 && (owner.identity()!=b.identity || !crate::spending::is_full_approval_active()))
            || !b.plan.is_fight() || r.state!="ack" || r.wire.is_none() || !r.controls.is_empty()
            || !r.ack.as_ref().is_some_and(|a|a.command==28600 && a.data["action"]==b.plan.body["action"]
                && a.data["line"]==b.plan.line && a.data["index"]==b.plan.index && a.data["code"]==1) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    if let Some(day)=owner.exploration_review_day() {
        return check_daily_reward_scope(db,owner,day,false);
    }
    for record in scan_owned(db,"main",Some(owner))?{let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if record.pending()&&owner.includes(&record.before.identity,&role){return Err(Error::Pending);}}Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error>{
    if rows(db)?.iter().any(|record|record.pending()&&record.before.identity==identity){return Err(Error::Pending);}Ok(())
}
pub(crate) fn check_owned_pending(db:&Connection,journal:&Journal,owner:&InterstellarOwner)->Result<(),Error>{
    let expected=Before::capture(owner)?;let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if journal.path!=owner.path()||journal.identity!=expected.identity||!role.matches_role(expected.role.rid,&expected.role.server){return Err(Error::Proof);}
    let mut found=false;
    for record in scan_owned(db,"main",Some(role))?{
        if record.before.attempt==expected.attempt{if found||record.before!=expected{return Err(Error::Changed);}found=true;}
        else if record.pending()&&role.includes(&record.before.identity,&crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?){return Err(Error::Pending);}
    }if !found{return Err(Error::Changed);}Ok(())
}
fn attached_economic(db:&Connection)->Result<&'static str,Error>{
    let mut names=db.prepare("SELECT name FROM pragma_database_list WHERE name IN ('guildsecret_economic','interstellar_economic')").map_err(|_|Error::Storage)?;
    let names=names.query_map([],|row|row.get::<_,String>(0)).map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    match names.as_slice(){[name] if name=="guildsecret_economic"=>Ok("guildsecret_economic"),[name] if name=="interstellar_economic"=>Ok("interstellar_economic"),_=>Err(Error::Storage)}
}
pub(crate) fn check_receipt_role_pending_at(db:&Connection,rid:u32,server:&str)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}let role=crate::legacy_giftcode::role_digest(rid,server).map_err(|_|Error::Proof)?;
    for record in scan_filter(db,attached_economic(db)?,None,Some(&role))?{if record.pending()&&crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?==role{return Err(Error::Pending);}}Ok(())
}
pub(crate) fn check_attached_role(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    if db.is_autocommit(){return Err(Error::Proof);}
    for record in scan_owned(db,attached_economic(db)?,Some(owner))?{
        let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
        if record.pending()&&owner.includes(&record.before.identity,&role){return Err(Error::Pending);}
    }Ok(())
}
pub(crate) struct InterstellarPermit{journal:Journal,owner:InterstellarOwner,record:Record}
impl Journal{
    pub(crate) fn expired_star_fight(&self,now:i64)->Result<bool,Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        Ok(scan_owned(&db,"main",Some(owner))?.iter().any(|r|r.before.identity==self.identity
            && owner.matches_role(r.before.role.rid,&r.before.role.server) && r.pending() && r.expired_fight(now)))
    }
    pub(crate) fn record_star_reset(&self,packets:[Packet;3])->Result<(),Error> {
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let [role,cycle,clock]=packets;
        self.database(|db|{
            let mut pending=scan_owned(db,"main",Some(owner))?.into_iter().filter(|r|r.pending());
            let mut row=(*pending.next().ok_or(Error::Changed)?).clone();
            if pending.next().is_some() || row.before.identity!=self.identity
                || !owner.matches_role(row.before.role.rid,&row.before.role.server) {return Err(Error::Changed);}
            let old=encode(&row)?;
            row.expired_cycle=Some([Fact::capture(&role)?,Fact::capture(&cycle)?,Fact::capture(&clock)?]);
            row.validate()?;
            if db.execute("UPDATE interstellar_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&row)?,row.before.attempt,self.identity,old]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            scan_owned(db,"main",Some(owner))?;
            Ok(())
        })
    }
    pub(crate) fn pending_star_team(&self)->Result<Option<String>,Error>{
        self.checked_paths()?;
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let mut pending=scan_owned(&db,"main",Some(owner))?.into_iter().filter(|r|r.pending());
        let Some(row)=pending.next() else{return Ok(None)};
        Ok((pending.next().is_none() && row.can_readback() && row.before.identity==self.identity
            && owner.matches_role(row.before.role.rid,&row.before.role.server)).then_some(row.before.attempt.clone()))
    }
    pub(crate) fn confirm_star_team(&self,id:&str,packets:&[Packet],reads:&[domain::Read])->Result<(),Error>{
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        self.database(|db|{
            let mut pending=scan_owned(db,"main",Some(owner))?.into_iter().filter(|r|r.pending());
            let mut row=(*pending.next().ok_or(Error::Changed)?).clone();
            if pending.next().is_some() || !row.can_readback() || row.before.identity!=self.identity ||
                row.before.attempt!=id || !owner.matches_role(row.before.role.rid,&row.before.role.server){return Err(Error::Changed);}
            let old=encode(&row)?;
            row.team_readback=Some((packets.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads.to_vec()));
            row.validate()?;
            if db.execute("UPDATE interstellar_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&row)?,id,self.identity,old]).map_err(|_|Error::Storage)?!=1{return Err(Error::Changed);}
            check_role_pending(db,owner)
        })
    }
    pub(crate) fn interstellar_pending(&self)->Result<bool,Error>{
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
    pub(crate) fn reserve_interstellar(&self,owner:&InterstellarOwner,mut check:impl FnMut()->Result<(),String>)->Result<InterstellarPermit,Error>{
        let before=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=before.identity{return Err(Error::Proof);}self.check_bound_role(before.role.rid,&before.role.server)?;
        let record=Record{before,state:"reserved".into(),version:0,wire:None,ack:None,controls:Vec::new(),known:None,expired_cycle:None,team_readback:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db|{
            super::recruit::foreign_interstellar(db,self,owner,false)?;
            if !schema(db,"main")?{db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            let role=crate::legacy_giftcode::role_digest(record.before.role.rid,&record.before.role.server).map_err(|_|Error::Storage)?;
            db.execute("INSERT INTO interstellar_attempts_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,role,encode(&record)?]).map_err(|_|Error::Storage)?;
            scan_owned(db,"main",self.role_owner.as_ref())?;Ok(())
        })?;Ok(InterstellarPermit{journal:self.clone(),owner:owner.clone(),record})
    }
    pub(crate) fn recover_interstellar(&self,owner:&InterstellarOwner)->Result<Option<InterstellarPermit>,Error>{
        owner.journal_current().map_err(|_|Error::Storage)?;let expected=Before::capture(owner)?;
        if self.path!=owner.path()||self.identity!=expected.identity{return Err(Error::Proof);}self.check_bound_role(expected.role.rid,&expected.role.server)?;
        self.checked_paths()?;if !self.path.try_exists().map_err(|_|Error::Storage)?{return Ok(None);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;let tx=db.transaction().map_err(|_|Error::Storage)?;
        let record=scan_owned(&tx,"main",self.role_owner.as_ref())?.into_iter().find(|record|record.before.attempt==expected.attempt);
        if record.as_ref().is_some_and(|record|record.before!=expected){return Err(Error::Changed);}
        self.checked_paths()?;tx.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;owner.journal_current().map_err(|_|Error::Storage)?;
        Ok(record.map(|record|InterstellarPermit{journal:self.clone(),owner:owner.clone(),record:(*record).clone()}))
    }
}
impl InterstellarPermit{
    fn change(&mut self,foreign:bool,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record)->Result<(),Error>)->Result<(),Error>{
        let old=encode(&self.record)?;let mut record=self.record.clone();next(&mut record)?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db|{
            owner.original().map_err(|_|Error::Proof)?;
            if foreign{super::recruit::foreign_interstellar(db,&journal,&owner,true)?;}else{scan_owned(db,"main",journal.role_owner.as_ref())?;}
            let canonical=encode(&record)?;
            record.before.validate_source()?;record.validate_after_source(&canonical)?;
            let changed=db.execute("UPDATE interstellar_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",params![canonical,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1{return Err(Error::Changed);}scan_owned(db,"main",journal.role_owner.as_ref())?;Ok(())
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
            if record.state!="ack"||!record.before.plan.is_fight()||record.controls.last().is_some_and(|control|!control.written){return Err(Error::Changed);}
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
        self.record.validate()?;let actual:Option<String>=db.query_row("SELECT record_json FROM interstellar_attempts_v1 WHERE id=? AND identity=?",params![self.record.before.attempt,self.journal.identity],|row|row.get(0)).optional().map_err(|_|Error::Storage)?;
        if actual.as_deref()!=Some(encode(&self.record)?.as_str()){return Err(Error::Changed);}
        let owner=self.journal.role_owner.as_ref().ok_or(Error::Proof)?;
        if !owner.matches_role(self.record.before.role.rid,&self.record.before.role.server){return Err(Error::Proof);}
        scan_owned(&db,"main",Some(owner))?;
        drop(db);self.journal.checked_paths()?;self.owner.journal_current().map_err(|_|Error::Proof)?;
        if self.record.state!="complete"{return Ok(None);}let known=self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
        let(after,_)=domain::native_snapshot(Codec::bundled().map_err(|_|Error::Storage)?,&self.record.before.role.role(),&packets,&known.reads).map_err(|_|Error::Storage)?;
        Ok(Some((known.facts.clone(),after.evidence())))
    }
}

#[cfg(all(test,windows))]
#[test]
fn interstellar_durable_role_roundtrip_is_symmetric_and_missing_binding_never_defaults(){
    let original=Role{rid:7,server_id:"ns_300".into(),name:"原绑定角色".into(),level:160};let stored=StoredRole::capture(&original);
    let raw=serde_json::to_value(&stored).unwrap();assert_eq!(raw,json!({"rid":7,"server":"ns_300","name":"原绑定角色","level":160}));
    let restored:StoredRole=serde_json::from_value(raw.clone()).unwrap();assert!(restored==stored);let role=restored.role();assert_eq!((role.rid,role.server_id,role.name,role.level),(7,"ns_300".into(),"原绑定角色".into(),160));
    for key in["rid","server","name","level"]{let mut missing=raw.clone();missing.as_object_mut().unwrap().remove(key);assert!(serde_json::from_value::<StoredRole>(missing).is_err());}
    let mut extra=raw;extra["serverId"]=json!("foreign");assert!(serde_json::from_value::<StoredRole>(extra).is_err());
}
pub(crate) struct InterstellarSocketGuard{db:Connection,pair:crate::settings::InterstellarCrossLock}
impl Drop for InterstellarSocketGuard{fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
impl InterstellarSocketGuard{pub(crate) fn connection(&self)->&Connection{&self.db}}
impl InterstellarPermit{
    pub(crate) fn socket_guard(&self,command:u16,floor:u64,body:&[u8],control:Option<&domain::Control>,mut check:impl FnMut()->Result<(),String>)->Result<InterstellarSocketGuard,Error>{
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let pair=self.owner.admission().cross().lock().map_err(|_|Error::Proof)?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_URI).map_err(|_|Error::Storage)?;
        db.busy_timeout(pair.remaining_sql().map_err(|_|Error::Proof)?).map_err(|_|Error::Storage)?;
        let attached=pair.attach(&db,true).map_err(|_|Error::Proof)?;db.busy_timeout(pair.remaining_sql().map_err(|_|Error::Proof)?).map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]let busy=super::interstellar_sql_observer::before_begin(&db,pair.remaining_sql().map_err(|_|Error::Proof)?);
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|Error::Storage)?;
        #[cfg(all(test,windows))]busy.map(|busy|busy.acquired());
        let guard=InterstellarSocketGuard{db,pair};
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;guard.pair.current().map_err(|_|Error::Proof)?;
        if attached{crate::receipts::Journal::interstellar_attached_clear(&guard.db,&self.owner.admission().receipt_identities().map_err(|_|Error::Proof)?)?;}
        super::recruit::foreign_interstellar(&guard.db,&self.journal,&self.owner,true)?;
        let actual=scan_owned(&guard.db,"main",self.journal.role_owner.as_ref())?.into_iter().find(|record|record.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if actual.before!=Before::capture(&self.owner)?||*actual!=self.record{return Err(Error::Changed);}
        if let Some(control)=control{
            let proof=actual.controls.last().ok_or(Error::Changed)?;
            if actual.state!="ack"||!actual.before.plan.is_fight()||proof.control!=*control||proof.written||control.command!=command||control.floor!=floor||control.through!=floor||control.body!=body{return Err(Error::Changed);}
        }else{
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||actual.before.plan.command()!=command||wire.floor!=floor||wire.body!=body{return Err(Error::Changed);}
        }
        check().map_err(|_|Error::Proof)?;self.owner.current().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;guard.pair.current().map_err(|_|Error::Proof)?;Ok(guard)
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
