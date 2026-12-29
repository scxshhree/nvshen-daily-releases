//! Durable free-arena attempts; stored JSON can validate facts but mint no sender.
use super::*;
use crate::{arena235_domain as domain,transport::{arena235::AttemptOwner235,Packet}};
use serde::{Deserialize,Serialize};
use std::collections::BTreeSet;

#[path="arena_completion_journal.rs"]
pub(crate) mod completion;
const TABLE:&str="arena_attempts235_v1";
const SQL:&str="CREATE TABLE arena_attempts235_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
const LIMIT:usize=16*1024*1024;
const MAX_ROWS235:usize=100_000;
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fact235 {sequence:u64,command:u16,body:Vec<u8>,data:Value}
impl Fact235 {
    pub(crate) fn capture(packet:&Packet)->Result<Self,Error> {
        crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|Error::Proof)?,packet).map_err(|_|Error::Proof)?;
        Ok(Self {sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or(Error::Proof)?})
    }
    fn packet(&self)->Result<Packet,Error> {
        let packet=Packet {sequence:self.sequence,command:self.command,body:self.body.clone().into(),tail:Vec::new().into(),data:Some(self.data.clone())};
        if Self::capture(&packet).map_err(|_|Error::Storage)?!=*self {return Err(Error::Storage);}Ok(packet)
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Before235 {
    schema:u8,attempt:String,run:String,identity:String,account:String,channel:String,rid:u32,server:String,name:String,level:u16,
    day:i64,source:Value,options:Value,native:Vec<Fact235>,reads:Vec<Value>,plan:Value,body:Vec<u8>,
}
impl Before235 {
    fn from_owner(owner:&AttemptOwner235)->Result<Self,Error> {
        owner.original().map_err(|_|Error::Proof)?;
        let role=owner.role();
        let value=Self {schema:1,attempt:owner.attempt().simple().to_string(),run:owner.run().simple().to_string(),
            identity:owner.identity().map_err(|_|Error::Proof)?,account:owner.account().into(),channel:owner.channel().into(),
            rid:role.rid,server:role.server_id.clone(),name:role.name.clone(),
            level:role.level,day:owner.day().map_err(|_|Error::Proof)?,source:owner.source().map_err(|_|Error::Proof)?,
            options:owner.options().clone(),native:owner.before_packets().iter().map(Fact235::capture).collect::<Result<_,_>>()?,
            reads:owner.before_reads().to_vec(),plan:owner.plan().evidence(),
            body:Codec::bundled().map_err(|_|Error::Proof)?.encode(20203,&owner.plan().values()).map_err(|_|Error::Proof)?};
        value.validate().map_err(|e|{e})?;Ok(value)
    }
    fn role(&self)->Role {Role {rid:self.rid,server_id:self.server.clone(),name:self.name.clone(),level:self.level}}
    fn validate(&self)->Result<(),Error> {
        if self.schema!=1||self.native.len()>4096||self.rid==0||self.identity.len()!=64
            ||crate::spending::identity(&self.account,&self.channel,self.rid,&self.server).map_err(|_|{Error::Storage})?!=self.identity
            ||[&self.attempt,&self.run].iter().any(|raw|uuid::Uuid::parse_str(raw).map_or(true,|id|id.is_nil()||id.simple().to_string()!=raw.as_str())) {
            return Err(Error::Storage);
        }
        let packets=self.native.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
        validate_reads235(&packets,&self.reads).map_err(|error|{
            #[cfg(all(test,windows))]
            eprintln!("ARENA_CW_JOURNAL phase=original-before-read-proof-refused reason={error:?}; packet_count={}; read_count={}",packets.len(),self.reads.len());
            error
        })?;
        let profile=self.source.get("executionProfile");
        if self.plan.get("executionProfile")!=profile {return Err(Error::Storage);}
        let goals=domain::execution::ExecutionGoals235::replay(&self.options,profile).map_err(|_|{Error::Storage})?;
        let daily_only=goals.effective().get("daily_only").map_or(Ok(true),|value|value.as_bool().ok_or(Error::Storage))?;
        if daily_only {
            let daily=packets.iter().find(|packet|packet.command==10400).and_then(|packet|packet.data.as_ref()).ok_or(Error::Storage)?;
            let quests=daily["quest_list"].as_array().ok_or(Error::Storage)?;
            let selected=quests.iter().filter(|quest|quest["id"]==90005).collect::<Vec<_>>();
            if selected.len()!=1||selected[0]["finish"]!=0 {return Err(Error::Storage);}
        }
        let before=domain::Before::observe(Codec::bundled().map_err(|_|{Error::Storage})?,&self.role(),&packets).map_err(|_|{Error::Storage})?;
        let plan=before.replay_plan(&self.options,&self.plan).map_err(|_|{Error::Storage})?.ok_or(Error::Storage)?;
        if self.plan!=plan.evidence()||Codec::bundled().map_err(|_|{Error::Storage})?.encode(20203,&plan.values()).map_err(|_|{Error::Storage})?!=self.body
            ||crate::spending::server_day(i64::from(before.server_now())).map_err(|_|{Error::Storage})?!=self.day
            ||self.source["identity"]!=self.identity||self.source["rid"]!=self.rid||self.source["server"]!=self.server
            ||self.source["source"]["arena"]!=self.options {return Err(Error::Storage);}
        Ok(())
    }
}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Known235 {history:Vec<Fact235>,after:Vec<Fact235>,reads:Vec<Value>,facts:Value}
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Wire235 {floor:u64,body:Vec<u8>,wire:Vec<u8>}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record235 {before:Before235,state:String,version:u32,wire:Option<Wire235>,ack:Option<Fact235>,known:Option<Known235>,
    #[serde(default,skip_serializing_if="Option::is_none")] daily_reset:Option<super::daily_reset::Reset>}
impl Record235 {
    fn pending(&self)->bool {self.daily_reset.is_none() && !matches!(self.state.as_str(),"complete"|"checked_attack"|"checked_wire"|"not_sent")}
    fn validate(&self)->Result<(),Error> {
        self.before.validate()?;
        if let Some(reset)=&self.daily_reset {
            if !matches!(self.state.as_str(),"ack"|"wire_entered") || self.before.plan["command"]!=20203
                || self.before.plan.get("executionProfile").is_none() {return Err(Error::Proof);}
            reset.check(self.before.rid,&self.before.server,self.before.day,90005)?;
        }
        let expected=match self.state.as_str() {
            "reserved"=>(0,false,false,false),"handed"=>(1,false,false,false),
            "wire_entered"=>(2,true,false,false),"ack"=>(3,true,true,false),
            "checked_wire"=>(3,true,false,true),
            "known"|"checked_attack"=>(4,true,true,true),"complete"=>(5,true,true,true),
            "not_sent" if matches!(self.version,1|2)=>(self.version,false,false,false),
            _=>return Err(Error::Storage),
        };
        if (self.version,self.wire.is_some(),self.ack.is_some(),self.known.is_some())!=expected {return Err(Error::Storage);}
        if let Some(wire)=&self.wire {
            if wire.body!=self.before.body||wire.floor!=self.before.native.last().ok_or(Error::Storage)?.sequence {return Err(Error::Storage);}
            validate_wire235(&wire.wire,&wire.body)?;
            let codec=Codec::bundled().map_err(|_|Error::Storage)?;
            let previous=self.before.reads.iter().rev().find(|read|read["command"].as_u64().is_some_and(|cmd|crate::transport::needs_signature(cmd as u16))).ok_or(Error::Storage)?;
            let previous_command=previous["command"].as_u64().and_then(|cmd|u16::try_from(cmd).ok()).ok_or(Error::Storage)?;
            let previous_wire:Vec<u8>=serde_json::from_value(previous["wire"].clone()).map_err(|_|Error::Storage)?;
            let previous_body=codec.encode(previous_command,&json!({})).map_err(|_|Error::Storage)?;
            let (old_index,_)=validate_outbound235(previous_command,&previous_wire,&previous_body)?.ok_or(Error::Storage)?;
            let (index,time)=validate_outbound235(20203,&wire.wire,&wire.body)?.ok_or(Error::Storage)?;
            let before=self.before.native.iter().rev().find(|fact|fact.command==1199).and_then(|fact|fact.data["time"].as_u64()).ok_or(Error::Storage)?;
            if old_index.checked_add(1)!=Some(index)||u64::from(time)<before||u64::from(time)>=before+9 {return Err(Error::Storage);}
        }
        if let Some(ack)=&self.ack {
            let packet=ack.packet()?;
            if packet.command!=20203||packet.sequence<=self.wire.as_ref().ok_or(Error::Storage)?.floor
                ||!matches!(packet.data.as_ref().and_then(|v|v["code"].as_u64()),Some(0|1)) {return Err(Error::Storage);}
        }
        if let Some(known)=&self.known {
            let codec=Codec::bundled().map_err(|_|Error::Storage)?;
            let initial=self.before.native.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
            let before=domain::Before::observe(codec,&self.before.role(),&initial).map_err(|_|Error::Storage)?;
            let plan=before.replay_plan(&self.before.options,&self.before.plan).map_err(|_|Error::Storage)?.ok_or(Error::Storage)?;
            let history=known.history.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
            let after=known.after.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
            validate_reads235(&after,&known.reads)?;
            let after=domain::Before::observe(codec,&self.before.role(),&after).map_err(|_|Error::Storage)?;
            if self.state=="checked_wire" {
                if !known.history.is_empty() || self.before.plan["executionProfile"]["kind"]!="simple_daily_arena_v1"
                    || domain::recheck_unacknowledged(&before,&plan,&after).map_err(|_|Error::Storage)?!=known.facts {
                    return Err(Error::Storage);
                }
            } else if self.state=="checked_attack" {
                if !known.history.is_empty() || self.ack.as_ref().is_none_or(|p|p.data["code"]!=1)
                    || self.before.plan.get("executionProfile").is_none()
                    || domain::recheck_daily_attack(&before,&plan,&after).map_err(|_| Error::Storage)?!=known.facts {
                    return Err(Error::Storage);
                }
            } else if !known.history.iter().any(|fact|Some(fact)==self.ack.as_ref())
                ||domain::settle(codec,&before,&plan,&history,&after).map_err(|_|Error::Storage)?!=known.facts {return Err(Error::Storage);}
        }
        Ok(())
    }
}
fn encode<T:Serialize>(value:&T)->Result<String,Error> {
    let raw=serde_json::to_string(value).map_err(|_|Error::Storage)?;
    if raw.len()>LIMIT {return Err(Error::Storage);}Ok(raw)
}
#[cfg(test)]
pub(crate) fn check_arena_reconnect_fixture(raw:&str) {
    let row:Record235=serde_json::from_str(raw).unwrap();
    let codec=Codec::bundled().unwrap();
    let read=|source:&[Fact235]|domain::Before::observe(codec,&row.before.role(),
        &source.iter().map(|f|f.packet().unwrap()).collect::<Vec<_>>()).unwrap();
    let before=read(&row.before.native);
    let after=read(&row.known.as_ref().unwrap().after);
    let plan=before.replay_plan(&row.before.options,&row.before.plan).unwrap().unwrap();
    domain::check_reconnect_test(&before,&plan,&after);
}
fn validate_reads235(packets:&[Packet],reads:&[Value])->Result<(),Error> {
    let commands=[1199u16,10300,20030,20200,20208,20201,20222,10400,10500,1199];
    if reads.len()!=commands.len()||packets.is_empty() {return Err(Error::Storage);}
    let codec=Codec::bundled().map_err(|_|{Error::Storage})?;
    let assembled=reads.first().and_then(|read|read.get("assembly")).is_some();
    let mut cursor=packets[0].sequence.checked_sub(1).ok_or(Error::Storage)?;
    let mut prior_index=None;
    for (read,command) in reads.iter().zip(commands) {
        let object=read.as_object().ok_or(Error::Storage)?;
        let floor=read["floor"].as_u64().ok_or(Error::Storage)?;
        if floor>cursor && assembled && command==1199 && prior_index.is_some() {
            // The final clock waits for a new sample. A fully decoded passive
            // notice in that interval is not a response to either query.
            for packet in packets.iter().filter(|p|p.sequence>cursor && p.sequence<=floor).collect::<Vec<_>>() {
                if packet.sequence!=cursor+1 || !matches!(packet.command,13301|12741|12761|27222|27227|25811|24811) {
                    return Err(Error::Storage);
                }
                crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Error::Storage)?;
                cursor=packet.sequence;
            }
        }
        if object.len()!=(if assembled {7}else{6})||assembled&&read["assembly"]!="arena_fixed_reads_v1"
            ||read["command"]!=command||read["written"]!=true||read["floor"].as_u64()!=Some(cursor) {return Err(Error::Storage);}
        let body:Vec<u8>=serde_json::from_value(read["body"].clone()).map_err(|_|{Error::Storage})?;
        let wire:Vec<u8>=serde_json::from_value(read["wire"].clone()).map_err(|_|{Error::Storage})?;
        if codec.encode(command,&json!({})).map_err(|_|{Error::Storage})?!=body {return Err(Error::Storage);}
        if let Some((index,_))=validate_outbound235(command,&wire,&body)? {
            if prior_index.is_some_and(|old:u32|old.checked_add(1)!=Some(index)) {return Err(Error::Storage);}
            prior_index=Some(index);
        }
        let through=read["through"].as_u64().filter(|end|*end>cursor).ok_or(Error::Storage)?;
        let interval=packets.iter().filter(|packet|packet.sequence>cursor&&packet.sequence<=through).collect::<Vec<_>>();
        if interval.len()!=usize::try_from(through-cursor).map_err(|_|{Error::Storage})? {return Err(Error::Storage);}
        let required=if command==10300 {vec![10301,10302]}else{vec![command]};
        for expected in required {
            let matched=interval.iter().filter(|packet|packet.command==expected&&
                (expected!=20201||packet.data.as_ref().is_some_and(|v|v["type"]==0))).count();
            if matched!=1 {return Err(Error::Storage);}
        }
        for packet in interval {
            let owned=packet.command==command||(command==10300&&matches!(packet.command,10301|10302))
                ||command==10500&&packet.command==10504;
            if assembled&&(packet.command==10102||!owned&&[1199,10301,10302,20030,20060,20200,20208,20201,20222,10400,10500,10504].contains(&packet.command)) {return Err(Error::Storage);}
            if !owned&&(crate::recruit_domain::protection::invalidates_protection(packet.command)
                ||matches!(packet.command,20203|20206|20207|20209|20210|23201|16607)) {
                #[cfg(all(test,windows))]
                eprintln!("ARENA_CW_JOURNAL phase=original-read-foreign-protection-refusal query={command}; packet={}; sequence={}; floor={cursor}; through={through}; assembled={assembled}",packet.command,packet.sequence);
                return Err(Error::Storage);
            }
        }
        cursor=through;
    }
    if packets.last().map(|packet|packet.sequence)!=Some(cursor) {return Err(Error::Storage);}
    if assembled {
        for command in [10301,10302,20030,20200,20208,20222,10400,10500] {
            if packets.iter().filter(|packet|packet.command==command).count()!=1 {return Err(Error::Storage);}
        }
        let clocks=packets.iter().filter(|packet|packet.command==1199).collect::<Vec<_>>();
        if clocks.len()!=2||clocks[0].data.as_ref().and_then(|value|value["time"].as_u64())
            .zip(clocks[1].data.as_ref().and_then(|value|value["time"].as_u64())).is_none_or(|(first,last)|last<=first) {return Err(Error::Storage);}
    }
    Ok(())
}
#[cfg(all(test,windows))]
pub(crate) fn validate_assembly_reads_test(packets:&[Packet],reads:&[Value])->Result<(),Error> {validate_reads235(packets,reads)}
fn schema(db:&Connection)->Result<bool,Error> {
    let mut query=db.prepare("SELECT name,type,sql FROM sqlite_master WHERE name=? COLLATE NOCASE").map_err(|_|Error::Storage)?;
    let found=query.query_map([TABLE],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if found.is_empty() {return Ok(false);}
    if found.len()!=1||found[0].0!=TABLE||found[0].1!="table"||found[0].2!=SQL {return Err(Error::Storage);}
    let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?",[TABLE],|row|row.get(0)).map_err(|_|Error::Storage)?;
    let mut index=db.prepare("PRAGMA index_list(arena_attempts235_v1)").map_err(|_|Error::Storage)?;
    let indexes=index.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
    if triggers!=0||indexes!=[("sqlite_autoindex_arena_attempts235_v1_1".into(),true,"pk".into(),false)] {return Err(Error::Storage);}
    Ok(true)
}
pub(super) fn validate_schema(db:&Connection)->Result<(),Error> {schema(db)?;completion::control_schema(db).map(|_|())}
fn rows235(db:&Connection)->Result<Vec<Record235>,Error> {
    scoped_records(db,None)
}
fn scoped_records(db:&Connection,scope:Option<&super::role_owner::RoleOwner>)->Result<Vec<Record235>,Error>{
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("journal.battle-rows");
    if !schema(db)? {return Ok(Vec::new());}
    let mut query=db.prepare("SELECT id,identity,role_key,record_json FROM arena_attempts235_v1 WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid").map_err(|_|Error::Storage)?;
    let mut cursor=query.query(rusqlite::params![scope.map(|o|o.identity()),scope.map(|o|o.role_key())]).map_err(|_|Error::Storage)?;let mut values=Vec::new();let mut ids=BTreeSet::new();
    let mut replay_ids=BTreeSet::new();let mut pending_roles=BTreeSet::new();let mut pending_identities=BTreeSet::new();
    while let Some(row)=cursor.next().map_err(|_|Error::Storage)? {
        if values.len()>=MAX_ROWS235 {return Err(Error::Storage);}
        let raw:String=row.get(3).map_err(|_|Error::Storage)?;
        if raw.len()>LIMIT {return Err(Error::Storage);}
        let value:Record235=serde_json::from_str(&raw).map_err(|_|Error::Storage)?;
        if encode(&value)?!=raw {return Err(Error::Storage);}
        super::pure_proof_cache::validate(super::pure_proof_cache::Family::ArenaBattle,&raw,||value.validate())?;
        if row.get::<_,String>(0).map_err(|_|Error::Storage)?!=value.before.attempt
            ||row.get::<_,String>(1).map_err(|_|Error::Storage)?!=value.before.identity
            ||row.get::<_,String>(2).map_err(|_|Error::Storage)?!=crate::legacy_giftcode::role_digest(value.before.rid,&value.before.server).map_err(|_|Error::Storage)?
            ||!ids.insert(value.before.attempt.clone()) {return Err(Error::Storage);}
        let role=crate::legacy_giftcode::role_digest(value.before.rid,&value.before.server).map_err(|_|Error::Storage)?;
        if value.pending()&&(!pending_roles.insert(role.clone())||!pending_identities.insert(value.before.identity.clone())) {return Err(Error::Storage);}
        if let Some(known)=value.known.as_ref().filter(|k|value.state!="checked_wire"
            || k.facts["source"]!="independent_daily_unchanged") {
            let replay=known.facts["nativeAttackLog"]["replay_id"].as_u64().filter(|value|*value>0).ok_or(Error::Storage)?;
            if !replay_ids.insert((role,replay)) {return Err(Error::Storage);}
        }
        values.push(value);
    }Ok(values)
}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    completion::control_replacement_clear(db)?;
    if rows235(db)?.iter().any(Record235::pending) {return Err(Error::Pending);}Ok(())
}
pub(crate) fn check_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    super::crossarena::check_role_pending(db,owner)?;super::crossladder::check_role_pending(db,owner)?;super::elitematch::check_role_pending(db,owner)?;super::gemrealm::check_role_pending(db,owner)?;super::arena_team::check_role_pending(db,owner)?;super::shop_purchase::check_role_pending(db,owner)?;super::guild_modes::check_role_pending(db,owner)?;super::home_progression::check_role_pending(db,owner)?;super::stargod_draw::check_role_pending(db,owner)?;super::trial_training::check_role_pending(db,owner)?;super::practise_primus::check_role_pending(db,owner)?;super::additional_play::check_role_pending(db,owner)?;
    super::helper::check_role_pending(db,owner)?;
    super::blackshop::check_role_pending(db,owner)?;super::interstellar::check_role_pending(db,owner)?;
    super::pyramid::check_role_pending(db,owner)?;
    check_non_pyramid_role_pending(db,owner)
}
pub(crate) fn check_non_pyramid_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error>{
    super::helper::check_role_pending(db,owner)?;
    super::bossrealm::check_role_pending(db,owner)?;
    super::guildsecret::check_role_pending(db,owner)?;super::labyrinth::check_role_pending(db,owner)?;
    super::endless2::check_role_pending(db,owner)?;
    super::heaven::check_role_pending(db,owner)?;
    super::story_sweep::check_role_pending(db,owner)?;
    super::usegift::check_role_pending(db,owner)?;super::guildbox::check_role_pending(db,owner)?;super::element::check_role_pending(db,owner)?;check_native_role_pending235(db,owner)
}
pub(crate) fn check_non_story_sweep_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    super::helper::check_role_pending(db,owner)?;
    super::bossrealm::check_role_pending(db,owner)?;
    super::guildsecret::check_role_pending(db,owner)?;super::labyrinth::check_role_pending(db,owner)?;
    super::endless2::check_role_pending(db,owner)?;
    super::pyramid::check_role_pending(db,owner)?;
    super::heaven::check_role_pending(db,owner)?;
    super::usegift::check_role_pending(db,owner)?;super::guildbox::check_role_pending(db,owner)?;super::element::check_role_pending(db,owner)?;check_native_role_pending235(db,owner)
}
pub(crate) fn check_non_usegift_role_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    super::helper::check_role_pending(db,owner)?;
    super::bossrealm::check_role_pending(db,owner)?;
    super::guildsecret::check_role_pending(db,owner)?;super::labyrinth::check_role_pending(db,owner)?;
    super::element::check_role_pending(db,owner)?;
    super::pyramid::check_role_pending(db,owner)?;
    super::heaven::check_role_pending(db,owner)?;
    super::endless2::check_role_pending(db,owner)?;
    super::story_sweep::check_role_pending(db,owner)?;super::guildbox::check_role_pending(db,owner)?;check_native_role_pending235(db,owner)
}
pub(crate) fn check_native_role_pending235(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    completion::control_pending(db,owner)?;
    check_attack_pending(db,owner)
}
pub(crate) fn check_free_endless_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    completion::check_free_endless_controls(db,owner)?;
    check_attack_pending(db,owner)
}
fn check_attack_pending(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in scoped_records(db,Some(owner))? {
        let b=&row.before;
        if !row.pending() || !owner.includes(&b.identity,&crate::legacy_giftcode::role_digest(b.rid,&b.server).map_err(|_|Error::Storage)?) {continue;}
        if b.plan["command"]==20203 && matches!(row.state.as_str(),"wire_entered"|"ack")
            && owner.prior_independent_attempt(&b.identity,b.rid,&b.server,b.day) {continue;}
        return Err(Error::Pending);
    }
    Ok(())
}
pub(crate) fn check_identity_pending(db:&Connection,identity:&str)->Result<(),Error> {
    super::helper::check_identity_pending(db,identity)?;
    super::story_sweep::check_identity_pending(db,identity)?;
    super::pyramid::check_identity_pending(db,identity)?;
    super::usegift::check_identity_pending(db,identity)?;
    super::heaven::check_identity_pending(db,identity)?;
    super::bossrealm::check_identity_pending(db,identity)?;
    super::endless2::check_identity_pending(db,identity)?;
    super::guildbox::check_identity_pending(db,identity)?;
    super::element::check_identity_pending(db,identity)?;
    completion::control_identity_pending(db,identity)?;
    if rows235(db)?.iter().any(|row|row.pending()&&row.before.identity==identity) {return Err(Error::Pending);}Ok(())
}
fn validate_wire235(bytes:&[u8],body:&[u8])->Result<(),Error> {
    validate_outbound235(20203,bytes,body).map(|_|())
}
fn validate_outbound235(command:u16,bytes:&[u8],body:&[u8])->Result<Option<(u32,u32)>,Error> {
    if !crate::transport::needs_signature(command) {
        return if crate::codec::frame(command,body).map_err(|_|Error::Storage)?==bytes {Ok(None)}else{Err(Error::Storage)};
    }
    let size=usize::try_from(u32::from_be_bytes(bytes.get(..4).ok_or(Error::Storage)?.try_into().map_err(|_|Error::Storage)?)).map_err(|_|Error::Storage)?;
    let end=size.checked_add(4).filter(|end|*end<=bytes.len()).ok_or(Error::Storage)?;
    if size<2||bytes.get(4..6)!=Some(1197u16.to_be_bytes().as_slice()) {return Err(Error::Storage);}
    let codec=Codec::bundled().map_err(|_|Error::Storage)?;let mut used=0;
    let value=crate::codec::decode_fields(&codec.schema.send["1197"],bytes.get(6..end).ok_or(Error::Storage)?,&mut used,0).map_err(|_|Error::Storage)?;
    let index=value["idx"].as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).ok_or(Error::Storage)?;
    let time=value["time"].as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).ok_or(Error::Storage)?;
    if used!=end-6||value!=crate::transport::signing_fields(command,index,time)
        ||bytes.get(end..)!=Some(crate::codec::frame(command,body).map_err(|_|Error::Storage)?.as_slice()) {return Err(Error::Storage);}Ok(Some((index,time)))
}
pub(super) fn record_daily_reset(db:&Connection,journal:&Journal,day:i64,reset:&super::daily_reset::Reset)->Result<usize,Error>{
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let mut changed=0;
    for mut row in scoped_records(db,Some(owner))? {
        let b=&row.before;
        if !row.pending() || !matches!(row.state.as_str(),"ack"|"wire_entered") || b.day>=day
            || b.identity!=journal.identity || !owner.matches_role(b.rid,&b.server)
            || b.plan.get("executionProfile").is_none() || b.plan["command"]!=20203
            || reset.check(b.rid,&b.server,b.day,90005).is_err() {continue;}
        let original=encode(&row)?;
        row.daily_reset=Some(reset.clone());
        row.validate()?;
        changed+=db.execute("UPDATE arena_attempts235_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
            params![encode(&row)?,row.before.attempt,journal.identity,original]).map_err(|_|Error::Storage)?;
    }
    Ok(changed)
}
pub(crate) struct Permit235 {journal:Journal,owner:AttemptOwner235,record:Record235}
impl Journal {
    pub(crate) fn daily_arena_ack_pending(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        Ok(scoped_records(&db,Some(owner))?.into_iter().any(|row|row.before.identity==self.identity &&
            owner.matches_role(row.before.rid,&row.before.server) && row.before.day==day &&
            (matches!(row.state.as_str(),"ack"|"known") && row.ack.as_ref().is_some_and(|ack|ack.data["code"]==1)
                || row.state=="wire_entered" && row.before.plan["executionProfile"]["kind"]=="simple_daily_arena_v1") &&
            row.before.plan.get("executionProfile").is_some()))
    }
    pub(crate) fn recheck_arena_attack(
        &self, day:i64, packets:&[Packet], reads:&[Value], check:impl Fn()->Result<(),String>,
    )->Result<bool,String>{
        let owner=self.role_owner.as_ref().ok_or("缺少竞技场原角色")?;
        let mut reason=None;
        let checked=self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db|{
            let mut pending=scoped_records(db,Some(owner))?.into_iter().filter(|v| v.before.identity==self.identity && v.pending());
            let Some(mut row)=pending.next() else {return completion::recheck_refresh(db,self,day,packets,reads,&mut reason)};
            let no_ack=row.state=="wire_entered" && row.ack.is_none()
                && row.before.plan["executionProfile"]["kind"]=="simple_daily_arena_v1";
            if pending.next().is_some() || row.before.day!=day
                || !owner.matches_role(row.before.rid,&row.before.server) || row.before.plan.get("executionProfile").is_none()
                || !no_ack && (!matches!(row.state.as_str(),"ack"|"known") || row.ack.as_ref().is_none_or(|ack|ack.data["code"]!=1)) {return Ok(false);}
            let raw=encode(&row)?;
            let old=row.before.native.iter().map(Fact235::packet).collect::<Result<Vec<_>,_>>()?;
            validate_reads235(packets,reads)?;
            let codec=Codec::bundled().map_err(|_|Error::Proof)?;
            let before=domain::Before::observe(codec,&row.before.role(),&old).map_err(|_|Error::Proof)?;
            let plan=before.replay_plan(&row.before.options,&row.before.plan).map_err(|_|Error::Proof)?.ok_or(Error::Proof)?;
            let after=domain::Before::observe(codec,&row.before.role(),packets).map_err(|_|Error::Proof)?;
            let facts=(if no_ack {domain::recheck_unacknowledged(&before,&plan,&after)}
                else {domain::recheck_daily_attack(&before,&plan,&after)}).map_err(|why|{
                reason=Some(why);
                Error::Proof
            })?;
            if let Some(known)=&row.known {
                if row.state!="known" || known.facts["nativeAttackLog"]!=facts["nativeAttackLog"]
                    || known.facts["won"]!=facts["won"] {return Err(Error::Proof);}
                row.state="complete".into();
            }else{
                row.known=Some(Known235{history:vec![],after:packets.iter().map(Fact235::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts});
                row.state=if no_ack {"checked_wire"} else {"checked_attack"}.into();
            }
            row.version+=1;
            row.validate()?;
            if db.execute("UPDATE arena_attempts235_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&row)?,row.before.attempt,self.identity,raw]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            scoped_records(db,Some(owner))?;
            Ok(true)
        });
        checked.map_err(|e|reason.unwrap_or_else(||format!("竞技场战报复核失败：{e}")))
    }
    pub(crate) fn arena235_wins(&self,day:i64)->Result<u32,Error> {
        Ok(self.arena235_daily_counts(day)?.0)
    }
    pub(crate) fn arena235_daily_counts(&self,day:i64)->Result<(u32,u32),Error> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("journal.wins");
        self.checked_paths()?;
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let read=db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|_|Error::Storage)?;
        let values=scoped_records(&read,self.role_owner.as_ref())?;let mut total=0u32;let mut fights=0u32;
        for row in values {
            let role=crate::legacy_giftcode::role_digest(row.before.rid,&row.before.server).map_err(|_|Error::Storage)?;
            if row.before.day==day&&matches!(row.state.as_str(),"complete"|"checked_attack"|"checked_wire")&&owner.includes(&row.before.identity,&role) {
                if row.known.as_ref().is_some_and(|known|known.facts["won"]==true) {total=total.checked_add(1).ok_or(Error::Storage)?;}
                if row.before.plan["command"]==20203 && row.known.as_ref().is_some_and(|known|known.facts["won"].is_boolean()) {
                    fights=fights.checked_add(1).ok_or(Error::Storage)?;
                }
            }
        }
        self.checked_paths()?;read.rollback().map_err(|_|Error::Storage)?;self.checked_paths()?;Ok((total,fights))
    }
    pub(crate) fn observe_arena235(&self,owner:&AttemptOwner235)->Result<Option<String>,Error> {
        owner.journal_current().map_err(|_|Error::Proof)?;self.checked_paths()?;
        let expected=Before235::from_owner(owner)?;
        if self.path!=owner.path()||self.identity!=expected.identity {return Err(Error::Changed);}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let read=db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|_|Error::Storage)?;
        let values=scoped_records(&read,self.role_owner.as_ref())?;
        let row=values.iter().find(|row|row.before.attempt==expected.attempt);
        if row.is_some_and(|row|row.before!=expected)||row.is_none()&&owner.never_entered().is_err() {return Err(Error::Changed);}
        let state=row.map(|row|row.state.clone());
        owner.journal_current().map_err(|_|Error::Proof)?;self.checked_paths()?;
        read.rollback().map_err(|_|Error::Storage)?;
        owner.journal_current().map_err(|_|Error::Proof)?;self.checked_paths()?;Ok(state)
    }
    // Only arena attacks and controls can be reconciled by arena reads.
    // Reservation still checks all domains under the write lock.
    pub(crate) fn arena235_pending(&self)->Result<bool,Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        check_native_role_pending235(&db,owner).map(|()|false).or_else(|e|if e==Error::Pending {Ok(true)}else{Err(e)})
    }
    pub(crate) fn reserve_arena235(&self,owner:&AttemptOwner235,mut check:impl FnMut()->Result<(),String>)->Result<Permit235,Error> {
        let before=Before235::from_owner(owner)?;
        let scope=self.role_owner.as_ref().ok_or(Error::Proof)?;
        if self.path!=owner.path()||self.identity!=before.identity||!scope.matches_role(before.rid,&before.server) {return Err(Error::Changed);}
        #[cfg(all(test,windows))]crate::transport::arena235::late_pending_point("battle-handed-sql");
        let record=Record235 {before,state:"handed".into(),version:1,wire:None,ack:None,known:None,daily_reset:None};
        self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            check_role_pending(db,scope).map_err(|e|{e})?;
            super::recruit::foreign_arena_for_day(db,self,Some(record.before.day)).map_err(|e|{e})?;
            if !schema(db)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            // The pending check verified the existing rows under this lock.
            // The trigger-free insert adds only this validated reservation.
            let count:usize=db.query_row("SELECT COUNT(*) FROM arena_attempts235_v1",[],|row|row.get(0)).map_err(|_|Error::Storage)?;
            if count>=MAX_ROWS235 {return Err(Error::Storage);}
            record.validate()?;
            if db.execute("INSERT INTO arena_attempts235_v1 VALUES (?,?,?,?)",params![record.before.attempt,self.identity,
                crate::legacy_giftcode::role_digest(record.before.rid,&record.before.server).map_err(|_|Error::Storage)?,encode(&record)?]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            Ok(())
        })?;
        Ok(Permit235 {journal:self.clone(),owner:owner.clone(),record})
    }
}
impl Permit235 {
    fn change(&mut self,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record235)->Result<(),Error>)->Result<(),Error> {
        self.change_with(TransactionBehavior::Immediate,||check(),next)
    }
    fn change_with(&mut self,behavior:TransactionBehavior,mut check:impl FnMut()->Result<(),String>,next:impl FnOnce(&mut Record235)->Result<(),Error>)->Result<(),Error> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("journal.battle-transition");
        let old=encode(&self.record)?;let mut new=self.record.clone();next(&mut new)?;new.validate()?;
        let journal=self.journal.clone();let owner=self.owner.clone();
        journal.recruit_database(behavior,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;
            let awaiting_send=matches!(new.state.as_str(),"handed"|"wire_entered");
            if awaiting_send {
                let row=super::recruit::foreign_owned_arena_battle(db,&journal,&owner,&self.record)?;
                if encode(&row)?!=old {return Err(Error::Changed);}
            } else {scoped_records(db,journal.role_owner.as_ref())?;}
            let changed=db.execute("UPDATE arena_attempts235_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&new)?,new.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}
            // ACK also changes neither the pending set nor any replay key.
            // The prior rows were validated in this transaction, and the
            // trigger-free update replaces exactly the original row.
            if !awaiting_send&&new.state!="ack" {scoped_records(db,journal.role_owner.as_ref())?;}
            Ok(())
        })?;self.record=new;Ok(())
    }
    pub(crate) fn wire(&mut self,floor:u64,body:&[u8],wire:&[u8])->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::arena235::test_point235("wire-sql");
        #[cfg(all(test,windows))]crate::transport::arena235::late_pending_point("battle-wire-sql");
        let owner=self.owner.clone();self.change(move||owner.original(),|row|{if row.state!="handed" {return Err(Error::Changed);}
            row.wire=Some(Wire235 {floor,body:body.into(),wire:wire.into()});row.state="wire_entered".into();row.version=2;Ok(())})
    }
    pub(crate) fn ack(&mut self,packet:&Packet)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|row|{if row.state!="wire_entered" {return Err(Error::Changed);}
            row.ack=Some(Fact235::capture(packet)?);row.state="ack".into();row.version=3;Ok(())})
    }
    pub(crate) fn known(&mut self,history:&[Packet],after:&[Packet],reads:&[Value],facts:Value)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.original(),|row|{if row.state!="ack" {return Err(Error::Changed);}
            row.known=Some(Known235 {history:history.iter().map(Fact235::capture).collect::<Result<_,_>>()?,
                after:after.iter().map(Fact235::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts});row.state="known".into();row.version=4;Ok(())})
    }
    pub(crate) fn complete(&mut self,check:impl FnMut()->Result<(),String>)->Result<(),Error> {
        #[cfg(all(test,windows))]
        crate::transport::arena235::test_point235("complete-sql");
        self.change_with(TransactionBehavior::Exclusive,check,|row|{if row.state!="known" {return Err(Error::Changed);}row.state="complete".into();row.version=5;Ok(())})
    }
    pub(crate) fn not_sent(&mut self)->Result<(),Error> {
        let owner=self.owner.clone();self.change(move||owner.never_entered(),|row|{if !matches!(row.state.as_str(),"reserved"|"handed") {return Err(Error::Changed);}
            row.state="not_sent".into();row.version+=1;Ok(())})
    }
}

pub(super) fn check_other_arena_battle(db:&Connection,journal:&Journal,owner:&AttemptOwner235,record:&Record235)->Result<Record235,Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if !role.matches_role(owner.role().rid,&owner.role().server_id){return Err(Error::Proof);}
    completion::control_pending(db,role)?;
    let expected=&record.before;
    if expected.attempt!=owner.attempt().simple().to_string()||expected.rid!=owner.role().rid
        ||expected.server!=owner.role().server_id||expected.identity!=journal.identity {return Err(Error::Proof);}
    let mut own=None;
    for row in scoped_records(db,Some(role))?{if row.before.attempt==expected.attempt{if &row.before!=expected{return Err(Error::Changed);}own=Some(row);}
        else if row.pending()&&role.includes(&row.before.identity,&crate::legacy_giftcode::role_digest(row.before.rid,&row.before.server).map_err(|_|Error::Storage)?){return Err(Error::Pending);}}
    own.ok_or(Error::Changed)
}
pub(crate) fn check_other_arena_control(db:&Connection,journal:&Journal,owner:&crate::transport::arena235::ControlOwner)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if !role.matches_role(owner.role().rid,&owner.role().server_id){return Err(Error::Proof);}
    if scoped_records(db,Some(role))?.iter().any(|row|row.pending()&&role.includes(&row.before.identity,&crate::legacy_giftcode::role_digest(row.before.rid,&row.before.server).unwrap_or_default())){return Err(Error::Pending);}
    completion::other_control_pending(db,role,owner)
}
impl Permit235{
    pub(crate) fn socket_current_in(&self,db:&Connection,floor:u64,body:&[u8])->Result<(),Error>{
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let row=super::recruit::foreign_owned_arena_battle(db,&self.journal,&self.owner,&self.record)?;
        if encode(&row)?!=encode(&self.record)?||row.state!="wire_entered"||row.wire.as_ref().is_none_or(|wire|wire.floor!=floor||wire.body!=body){return Err(Error::Changed);}
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{completion::validate_transfer(db)?;rows235(db).map(|_|())}
