//! Original story Boss13005 only; decoded data never constructs a sender.
use crate::{codec::Codec,economic_resources::complete_native_packet,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
use std::sync::{Arc,OnceLock};
type Result<T>=std::result::Result<T,String>;
fn bad()->String {"副本掃蕩原生配置、计数、资源或到账证据无效".into()}
fn n(value:&Value,key:&str)->Result<u32> {value.get(key).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)}
fn array<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>> {value.get(key).and_then(Value::as_array).ok_or_else(bad)}
#[derive(Clone,Debug)]
pub(crate) struct Options {saved:Value,pub(crate) times:u32,pub(crate) maximum:bool,pub(crate) tickets:bool,pub(crate) dry:bool}
impl Options {
    pub(crate) fn parse(value:Option<&Value>)->Result<Self> {
        let saved=value.cloned().unwrap_or(Value::Null);let empty=serde_json::Map::new();
        let values=if saved.is_null(){&empty}else{saved.as_object().ok_or_else(bad)?};
        let times=values.get("times").map_or(Some(1),Value::as_u64).and_then(|v|u32::try_from(v).ok()).filter(|v|*v<=99).ok_or_else(bad)?;
        let flag=|key:&str,default:bool|values.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
        let maximum=flag("use_max",true)?;let tickets=flag("allow_tickets",false)?;let dry=flag("dry_run",true)?;
        Ok(Self {saved,times,maximum,tickets,dry})
    }
    pub(crate) fn writes(&self)->bool {!self.dry&&self.times>0}
    pub(crate) fn saved(&self)->&Value {&self.saved}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stage {name:String,mode:u8,chapter:u8,boss:bool}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {maximum:u32,total:u64}
#[derive(Clone)]
pub(crate) struct Rules {pub(crate) free:u32,pub(crate) daily:u32,pub(crate) per_stage:u32,pub(crate) ticket:u32,
    stages:Arc<BTreeMap<u32,Stage>>,assets:Arc<BTreeMap<String,u32>>,levels:Arc<BTreeMap<u32,Level>>}
impl Rules {
    pub(crate) fn bundled()->Result<Self> {
        // Compile-time immutable rules only; no Current/permission/clock result
        // is retained or reused by this table lookup.
        static RULES:OnceLock<Result<Rules>>=OnceLock::new();
        RULES.get_or_init(Self::load).clone()
    }
    fn load()->Result<Self> {
        let value:Value=serde_json::from_str(include_str!("../../../data/story-sweep-rules.json")).map_err(|_|bad())?;
        let stages:BTreeMap<u32,Stage>=serde_json::from_value(value["stages"].clone()).map_err(|_|bad())?;
        let assets:BTreeMap<String,u32>=serde_json::from_value(value["assetIds"].clone()).map_err(|_|bad())?;
        let levels:BTreeMap<u32,Level>=serde_json::from_value(value["levels"].clone()).map_err(|_|bad())?;
        if value["schema"]!=1||stages.len()!=680||stages.iter().any(|(id,s)|*id==0||s.name.is_empty()||s.mode==0||s.chapter==0)
            ||levels.len()!=300||levels.values().any(|row|row.maximum==0)
            ||assets.get("gold")!=Some(&3)||assets.get("red_gold")!=Some(&4)||assets.get("coin")!=Some(&1)
            ||(n(&value,"free")?,n(&value,"daily")?,n(&value,"perStage")?,n(&value,"ticket")?)!=(3,10,5,10003) {return Err(bad());}
        Ok(Self {free:3,daily:10,per_stage:5,ticket:10003,stages:Arc::new(stages),assets:Arc::new(assets),levels:Arc::new(levels)})
    }
    pub(crate) fn name(&self,id:u32)->Result<&str> {self.stages.get(&id).map(|s|s.name.as_str()).ok_or_else(bad)}
    fn experience(&self,assets:&Value)->Result<u64> {
        let level=n(assets,"lev")?;let row=self.levels.get(&level).ok_or_else(bad)?;
        let exp=n(assets,"exp")?;if exp>=row.maximum&&level<300 {return Err(bad());}
        self.levels.range(..level).try_fold(u64::from(exp),|sum,(_,row)|sum.checked_add(u64::from(row.maximum)).ok_or_else(bad))
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Counters {pub(crate) base:Value,pub(crate) quick:Value,rows:BTreeMap<u32,Value>}
impl Counters {
    pub(crate) fn observe(base:&Value,quick:&Value,rules:&Rules)->Result<Self> {
        let global=n(base,"auto_num")?;let maximum=n(base,"auto_num_max")?;
        if global>rules.daily||maximum>255||n(quick,"auto_num")?!=global||n(quick,"auto_num_max")?!=maximum {return Err(bad());}
        let mut modes=BTreeSet::new();let mut rows=BTreeMap::new();
        for mode in array(base,"mode_list")? {
            let mode_id=n(mode,"mode")?;if mode_id==0||!modes.insert(mode_id) {return Err(bad());}
            let mut chapters=BTreeSet::new();
            for chapter in array(mode,"chapter_list")? {
                let id=n(chapter,"chapter_id")?;if id==0||!chapters.insert(id)||n(chapter,"status")?>3 {return Err(bad());}
                for row in array(chapter,"dun_list")? {
                    let id=n(row,"dun_id")?;let stage=rules.stages.get(&id).ok_or_else(bad)?;
                    if u32::from(stage.mode)!=mode_id||u32::from(stage.chapter)!=n(chapter,"chapter_id")?||n(row,"status")?>3
                        ||n(row,"auto_num")?>rules.per_stage.min(maximum)||rows.insert(id,row.clone()).is_some() {return Err(bad());}
                }
            }
        }
        Ok(Self {base:base.clone(),quick:quick.clone(),rows})
    }
    pub(crate) fn select(&self,options:&Options,rules:&Rules)->Result<Option<u32>> {
        let maximum=n(&self.base,"auto_num_max")?;let cleared=n(&self.base,"max_dun_id")?;let current=n(&self.base,"dun_id")?;
        Ok(self.rows.iter().rev().find_map(|(id,row)| {
            (row["status"]==3&&rules.stages[id].boss&&*id<=cleared
                &&n(row,"auto_num").is_ok_and(|used|used<rules.per_stage.min(maximum))
                &&(options.maximum||*id==current)).then_some(*id)
        }))
    }
    pub(crate) fn next(&self,target:u32,options:&Options,rules:&Rules)->Result<Option<bool>> {
        let row=self.rows.get(&target).ok_or_else(bad)?;let maximum=n(&self.base,"auto_num_max")?;
        if row["status"]!=3||!rules.stages.get(&target).ok_or_else(bad)?.boss||target>n(&self.base,"max_dun_id")?
            ||!options.maximum&&target!=n(&self.base,"dun_id")? {return Err(bad());}
        if n(&self.base,"auto_num")?>=rules.daily.min(maximum)||n(row,"auto_num")?>=rules.per_stage.min(maximum) {return Ok(None);}
        let free=n(&self.base,"auto_num")?<rules.free;
        Ok((free||options.tickets).then_some(free))
    }
    pub(crate) fn row(&self,target:u32)->Result<&Value> {self.rows.get(&target).ok_or_else(bad)}
    fn advanced(&self,target:u32,rules:&Rules)->Result<Self> {
        let mut base=self.base.clone();let mut quick=self.quick.clone();
        base["auto_num"]=json!(n(&base,"auto_num")?.checked_add(1).ok_or_else(bad)?);
        quick["auto_num"]=json!(n(&quick,"auto_num")?.checked_add(1).ok_or_else(bad)?);
        let mut changed=0;
        for mode in base["mode_list"].as_array_mut().ok_or_else(bad)? {
            for chapter in mode["chapter_list"].as_array_mut().ok_or_else(bad)? {
                for row in chapter["dun_list"].as_array_mut().ok_or_else(bad)? {
                    if row["dun_id"]==target {row["auto_num"]=json!(n(row,"auto_num")?.checked_add(1).ok_or_else(bad)?);changed+=1;}
                }
            }
        }
        if changed!=1 {return Err(bad());}Self::observe(&base,&quick,rules)
    }
    pub(crate) fn evidence(&self)->Value {json!({"base":self.base,"quick":self.quick})}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag {pub(crate) command:u16,volume:u32,open_times:u8,items:BTreeMap<u32,Value>}
impl Bag {
    fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self> {
        let supplement=match command {10500=>Some(10504),10501=>Some(10505),10502|10503=>None,_=>return Err(bad())};
        let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();let mut cursor=0;let mut bytes=0usize;
        if packets.is_empty()||packets.len()>1024 {return Err(bad());}
        for packet in packets {
            if packet.sequence<=cursor||packet.command!=command&&Some(packet.command)!=supplement {return Err(bad());}cursor=packet.sequence;
            bytes=bytes.checked_add(packet.body.len()).filter(|v|*v<=8*1024*1024).ok_or_else(bad)?;
            let data=complete_native_packet(codec,packet).map_err(|_|bad())?;
            if packet.command==command {
                if header.is_some(){return Err(bad());}header=Some((n(data,"volume")?,u8::try_from(n(data,"open_times")?).map_err(|_|bad())?));
            }else if header.is_none()||!supplements.insert(packet.body.to_vec()) {return Err(bad());}
            let mut page=BTreeSet::new();
            for row in array(data,"item_list")? {
                let id=n(row,"id")?;let bid=n(row,"base_id")?;n(row,"quantity")?;
                if id==0||bid==0||!page.insert(id)||items.get(&id).is_some_and(|old|old!=row) {return Err(bad());}
                items.entry(id).or_insert_with(||row.clone());
            }
        }
        let (volume,open_times)=header.ok_or_else(bad)?;Ok(Self {command,volume,open_times,items})
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {pub(crate) counters:Counters,pub(crate) bags:BTreeMap<u16,Bag>,pub(crate) assets:Value,pub(crate) role:Value,pub(crate) now:u32,pub(crate) cursor:u64}
impl Snapshot {
    pub(crate) fn balances(&self,rules:&Rules)->Result<BTreeMap<u32,u64>> {
        let mut result=BTreeMap::<u32,u64>::new();
        if self.bags.keys().copied().collect::<Vec<_>>()!=[10500,10501,10502,10503] {return Err(bad());}
        for bag in self.bags.values() {for row in bag.items.values() {
            let total=result.entry(n(row,"base_id")?).or_default();*total=total.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(bad)?;
        }}
        if !crate::login::gateway::valid_assets(&self.assets) {return Err(bad());}
        for (name,bid) in rules.assets.iter() {if self.assets.get(name).is_some(){result.insert(*bid,u64::from(n(&self.assets,name)?));}}
        Ok(result)
    }
    pub(crate) fn plan(&self,target:u32,options:&Options,rules:&Rules)->Result<Option<Plan>> {
        if !options.writes() {return Ok(None);}
        let Some(free)=self.counters.next(target,options,rules)? else{return Ok(None);};
        if self.counters.select(options,rules)?!=Some(target) {return Err(bad());}
        if !free&&self.balances(rules)?.get(&rules.ticket).copied().unwrap_or(0)==0 {return Ok(None);}
        Ok(Some(Plan {target,free}))
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {pub(crate) target:u32,pub(crate) free:bool}
impl Plan {pub(crate) fn values(&self)->Value {json!({"dun_id":self.target,"num":1})}}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
pub(crate) fn outbound(codec:&Codec,command:u16,wire:&[u8],body:&[u8])->Result<Option<(u32,u32)>> {
    if !crate::transport::needs_signature(command) {return if crate::codec::frame(command,body).map_err(|_|bad())?==wire{Ok(None)}else{Err(bad())};}
    let size=u32::from_be_bytes(wire.get(..4).ok_or_else(bad)?.try_into().map_err(|_|bad())?) as usize;
    let end=size.checked_add(4).filter(|end|*end<=wire.len()).ok_or_else(bad)?;
    if size<2||wire.get(4..6)!=Some(1197u16.to_be_bytes().as_slice()) {return Err(bad());}
    let mut used=0;let value=crate::codec::decode_fields(&codec.schema.send["1197"],wire.get(6..end).ok_or_else(bad)?,&mut used,0).map_err(|_|bad())?;
    let index=n(&value,"idx")?;let time=n(&value,"time")?;
    if used!=end-6||index==0||time==0||value!=crate::transport::signing_fields(command,index,time)
        ||wire.get(end..)!=Some(crate::codec::frame(command,body).map_err(|_|bad())?.as_slice()) {return Err(bad());}Ok(Some((index,time)))
}
pub(crate) const SNAPSHOT_COMMANDS:[u16;12]=[1199,13000,13006,10500,10501,10502,10503,10300,20030,13000,13006,1199];
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read],credits:bool)->Result<Snapshot> {
    if packets.is_empty()||packets.len()>8192||reads.len()!=SNAPSHOT_COMMANDS.len(){return Err(bad());}
    let rules=Rules::bundled()?;let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let mut bytes=0usize;
    for packet in packets {
        if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;
        complete_native_packet(codec,packet).map_err(|_|bad())?;bytes=bytes.checked_add(packet.body.len()).filter(|v|*v<=32*1024*1024).ok_or_else(bad)?;
    }
    cursor=packets[0].sequence-1;let mut time=0;let mut signed=None;let mut first=None;let mut base=None;let mut bags=BTreeMap::new();
    let mut asset=None;let mut selected_role=None;let mut bag_floor=None;
    for (read,command) in reads.iter().zip(SNAPSHOT_COMMANDS) {
        if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())? {return Err(bad());}
        if let Some((next,at))=outbound(codec,command,&read.wire,&read.body)? {
            if signed.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||time>0&&(at<time||u64::from(at)>=u64::from(time)+9){return Err(bad());}signed=Some(next);
        }
        let window=packets.iter().filter(|p|cursor<p.sequence&&p.sequence<=read.through).collect::<Vec<_>>();
        if window.last().is_none_or(|p|p.sequence!=read.through){return Err(bad());}
        for p in &window {
            if matches!(p.command,10102|10310|13005) {return Err(bad());}
            let in_window=match p.command {1199=>command==1199,13000|13006|20030=>p.command==command,
                10500..=10503=>p.command==command,10504=>command==10500,10505=>command==10501,
                10301|10302=>command==10300||credits,_=>true};
            if !in_window {return Err(bad());}
        }
        let required=if command==10300 {vec![10301,10302]}else{vec![command]};
        for expected in required {if window.iter().filter(|p|p.command==expected).count()!=1 {return Err(bad());}}
        let primary=window.iter().find(|p|p.command==command).and_then(|p|p.data.as_ref());
        match command {
            1199=>{let next=n(primary.ok_or_else(bad)?,"time")?;if next==0||next<time||time>0&&crate::spending::server_day(i64::from(next)).ok()!=crate::spending::server_day(i64::from(time)).ok(){return Err(bad());}time=next;},
            13000=>base=Some(primary.ok_or_else(bad)?.clone()),
            13006=>{let quick=primary.ok_or_else(bad)?;let current=Counters::observe(base.as_ref().ok_or_else(bad)?,quick,&rules)?;
                if let Some(old)=&first {if old!=&current{return Err(bad());}}else{first=Some(current);}},
            10500..=10503=>{let ps=window.iter().filter(|p|p.command==command||p.command==10504&&command==10500||p.command==10505&&command==10501).map(|p|(**p).clone()).collect::<Vec<_>>();
                bag_floor=bag_floor.or_else(||ps.first().map(|p|p.sequence));bags.insert(command,Bag::observe(codec,command,&ps)?);},
            10300=>{let actual=window.iter().find(|p|p.command==10301).and_then(|p|p.data.as_ref()).ok_or_else(bad)?;
                if n(actual,"rid")?!=role.rid||actual["srv_id"]!=role.server_id||actual["name"]!=role.name {return Err(bad());}
                selected_role=Some(actual.clone());asset=window.iter().find(|p|p.command==10302).map(|p|(**p).clone());},
            20030=>if n(primary.ok_or_else(bad)?,"is_in_combat")?!=0 {return Err(bad());},
            _=>return Err(bad()),
        }
        cursor=read.through;
    }
    if cursor!=packets.last().ok_or_else(bad)?.sequence {return Err(bad());}
    let selected=if credits {packets.iter().rev().find(|p|p.command==10302).cloned().ok_or_else(bad)?}else{asset.ok_or_else(bad)?};
    if packets.iter().any(|p|p.command==10305&&p.sequence>selected.sequence
        ||matches!(p.command,10510..=10512)&&p.sequence>bag_floor.unwrap_or_default()) {return Err(bad());}
    let selected_role=if credits {packets.iter().rev().find(|p|p.command==10301).and_then(|p|p.data.clone()).ok_or_else(bad)?}else{selected_role.ok_or_else(bad)?};
    if n(&selected_role,"rid")?!=role.rid||selected_role["srv_id"]!=role.server_id||selected_role["name"]!=role.name {return Err(bad());}
    let snapshot=Snapshot {counters:first.ok_or_else(bad)?,bags,assets:selected.data.ok_or_else(bad)?,role:selected_role,now:time,cursor};
    if snapshot.role["lev"]!=snapshot.assets["lev"] {return Err(bad());}snapshot.balances(&rules)?;Ok(snapshot)
}
pub(crate) fn ack(codec:&Codec,plan:&Plan,packet:&Packet)->Result<bool> {
    let value=complete_native_packet(codec,packet).map_err(|_|bad())?;
    if packet.command!=13005||value["dun_id"]!=plan.target||value["num"]!=1 {return Err(bad());}
    match n(value,"code")? {0=>Ok(false),1 if !array(value,"items")?.is_empty()=>Ok(true),_=>Err(bad())}
}
#[path="story_sweep_history.rs"]
mod history;
pub(crate) fn confirmed(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,history:&[Packet])->Result<Value> {
    let rules=Rules::bundled()?;
    if after.counters!=before.counters.advanced(plan.target,&rules)?||after.now<before.now
        ||crate::spending::server_day(i64::from(after.now)).ok()!=crate::spending::server_day(i64::from(before.now)).ok(){return Err(bad());}
    let acks=history.iter().filter(|p|p.command==13005).collect::<Vec<_>>();if acks.len()!=1||!ack(codec,plan,acks[0])?{return Err(bad());}
    let mut delta=BTreeMap::<u32,i64>::new();let data=acks[0].data.as_ref().ok_or_else(bad)?;
    for row in array(data,"items")? {let bid=n(row,"bid")?;let amount=n(row,"num")?;if bid==0||amount==0{return Err(bad());}
        let total=delta.entry(bid).or_default();*total=total.checked_add(i64::from(amount)).ok_or_else(bad)?;}
    let awards=delta.iter().map(|(bid,value)|(*bid,*value as u64)).collect::<BTreeMap<_,_>>();
    history::replay(codec,before,after,plan,history,&awards)?;
    if !plan.free {*delta.entry(rules.ticket).or_default()-=1;}
    let old=before.balances(&rules)?;let new=after.balances(&rules)?;
    for (bid,change) in &delta {
        if *bid==5 {continue;}
        let expected=i128::from(old.get(bid).copied().unwrap_or(0))+i128::from(*change);
        if expected<0||i128::from(new.get(bid).copied().unwrap_or(0))!=expected {return Err(bad());}
    }
    let ticket_delta=delta.get(&rules.ticket).copied().unwrap_or(0);
    if i128::from(new.get(&rules.ticket).copied().unwrap_or(0))!=i128::from(old.get(&rules.ticket).copied().unwrap_or(0))+i128::from(ticket_delta){return Err(bad());}
    for (name,bid) in [("gold",3),("red_gold",4)] {if i128::from(n(&after.assets,name)?)!=i128::from(n(&before.assets,name)?)+i128::from(delta.get(&bid).copied().unwrap_or(0)){return Err(bad());}}
    let award_assets=delta.keys().filter_map(|bid|rules.assets.iter().find(|(_,id)|*id==bid).map(|(name,_)|name)).collect::<Vec<_>>();
    if !award_assets.is_empty() {
        let latest=history.iter().rev().find(|p|p.command==10302).ok_or_else(bad)?;
        let credit=complete_native_packet(codec,latest).map_err(|_|bad())?;
        if latest.sequence<=before.cursor||award_assets.iter().any(|name|credit.get(*name)!=after.assets.get(*name)||credit.get(*name).is_none()){return Err(bad());}
    }
    Ok(json!({"swept":1,"dunId":plan.target,"free":plan.free,"tickets":u32::from(!plan.free),"rewards":data["items"],
        "before":before,"after":after,"beforeBalances":old,"afterBalances":new,"grantsReplay":false}))
}
#[cfg(test)]
#[path="story_sweep_tests.rs"]
mod tests;
