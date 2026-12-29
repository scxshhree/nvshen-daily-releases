//! 跨服天梯: existing attempts, protected opponents and independent settlement.
//! Source: bot/cross_ladder.py, LadderController and SkyLadderData; no buy/refresh.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Serialize,Deserialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
pub(crate) fn bad()->String{"跨服天梯原生来源、战斗或独立交付未确认；原记录保留".into()}
pub(crate) fn n(v:&Value,key:&str)->Result<u32>{v.get(key).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
pub(crate) fn list<'a>(v:&'a Value,key:&str)->Result<&'a Vec<Value>>{v.get(key).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) fn native<'a>(codec:&Codec,p:&'a Packet)->Result<&'a Value>{
    let pinned=Codec::bundled().map_err(|_|bad())?;let key=p.command.to_string();
    if codec.schema.recv.get(&key)!=pinned.schema.recv.get(&key){return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,p).map_err(|_|bad())
}
#[path="crossladder_resources.rs"]pub(crate) mod resources;
#[path="crossladder_battle.rs"]pub(crate) mod battle;
pub(crate) const MAX_ACTIONS:u32=20;
// SkyLadderData.data_const.win_reward / lose_reward. The reply and actual
// resource changes must independently agree with this native rule.
pub(crate) fn awards(result:u32)->Result<BTreeMap<u32,u64>>{match result{
    1=>Ok(BTreeMap::from([(21,50),(1,30000)])),2=>Ok(BTreeMap::from([(21,30),(1,18000)])),_=>Err(bad())}}
#[derive(Clone,Debug,PartialEq,Eq)]pub(crate) struct Options{pub(crate) times:u32,pub(crate) dry:bool,raw:Value}
impl Options{
    pub(crate) fn parse(raw:Option<&Value>)->Result<Self>{let raw=raw.cloned().unwrap_or(Value::Null);
        let empty=matches!(&raw,Value::Null|Value::Bool(false))||raw==json!(0)||raw==json!("")||raw==json!([])||raw==json!({});
        let map=if empty{None}else{Some(raw.as_object().ok_or_else(bad)?)};
        let times=map.and_then(|m|m.get("times")).map_or(Ok(10),|v|v.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|(1..=20).contains(n)).ok_or_else(bad))?;
        let dry=map.and_then(|m|m.get("dry_run")).map_or(Ok(false),|v|v.as_bool().ok_or_else(bad))?;Ok(Self{times,dry,raw})
    }
    pub(crate) fn saved(&self)->&Value{&self.raw}pub(crate) fn writes(&self)->bool{!self.dry}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct Read{pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct Control{pub(crate) command:u16,pub(crate) token:u64,pub(crate) floor:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
pub(crate) fn query_values(command:u16)->Result<Value>{match command{20060=>Ok(json!({"combat_type":18})),1199|10300|10500..=10503|24300|24301|24312=>Ok(json!({})),_=>Err(bad())}}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]pub(crate) struct Info{pub(crate) raw:Value,pub(crate) rank:u32,pub(crate) can:u32}
impl Info{
    pub(crate) fn parse(v:&Value)->Result<Self>{for(key,max)in[("rank",65535),("best_rank",65535),("can_combat_num",255),("buy_combat_num",255)]{if n(v,key)?>max{return Err(bad());}}
        for key in ["ref_time","combat_time"]{if v[key].as_i64().is_none_or(|n|i32::try_from(n).is_err()){return Err(bad());}}
        Ok(Self{raw:v.clone(),rank:n(v,"rank")?,can:n(v,"can_combat_num")?})
    }
    pub(crate) fn same_season(&self,old:&Self)->bool{self.raw["combat_time"]==old.raw["combat_time"]&&self.raw["buy_combat_num"]==old.raw["buy_combat_num"]}
}
pub(crate) fn opponents(v:&Value)->Result<Vec<Value>>{if n(v,"type")?!=0{return Err(bad());}let mut ids=BTreeMap::new();let mut indices=BTreeSet::new();let mut out=vec![];
    for row in list(v,"f_list")?{let rid=n(row,"rid")?;let idx=n(row,"idx")?;let srv=row["srv_id"].as_str().filter(|v|!v.is_empty()).ok_or_else(bad)?;
        if rid==0||!(1..=255).contains(&idx)||row["name"].as_str().is_none_or(|v|v.is_empty())||!indices.insert(idx){return Err(bad());}n(row,"power")?;n(row,"rank")?;
        let mut canonical=row.clone();canonical.as_object_mut().ok_or_else(bad)?.remove("idx");
        if let Some(previous)=ids.insert((rid,srv.to_owned()),canonical.clone()){if previous!=canonical{return Err(bad());}continue;}out.push(row.clone());
    }Ok(out)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(tag="kind",deny_unknown_fields)]
pub(crate) enum Plan{Challenge{target:Value,remaining:u32},Resume{status_floor:u64,resume_sequence:u64,remaining:u32,target:Value}}
impl Plan{
    pub(crate) fn command(&self)->u16{match self{Self::Challenge{..}=>24303,Self::Resume{..}=>20028}}
    pub(crate) fn values(&self)->Value{match self{Self::Challenge{target,..}=>json!({"rid":target["rid"],"srv_id":target["srv_id"]}),Self::Resume{..}=>json!({})}}
    pub(crate) fn remaining(&self)->u32{match self{Self::Challenge{remaining,..}|Self::Resume{remaining,..}=>*remaining}}
    pub(crate) fn target(&self)->&Value{match self{Self::Challenge{target,..}|Self::Resume{target,..}=>target}}
}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub(crate) struct Snapshot{pub(crate) role:Value,pub(crate) now:u32,pub(crate) info:Info,pub(crate) resources:resources::Resources,pub(crate) pool:Option<Value>,pub(crate) busy:Option<Value>,pub(crate) cursor:u64}
pub(crate) fn snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<Snapshot>{
    if packets.is_empty()||packets.len()>16384||reads.is_empty()||reads.len()>128{return Err(bad());}
    let mut seq=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let mut size=0usize;
    for p in packets{if p.sequence!=seq+1{return Err(bad());}seq=p.sequence;size=size.checked_add(p.body.len()+6).filter(|n|*n<=64*1024*1024).ok_or_else(bad)?;native(codec,p)?;}
    let mut selected=BTreeMap::<u16,Packet>::new();let mut cursor=packets[0].sequence-1;let mut bag_windows=vec![];let mut signed_index:Option<u32>=None;let mut clock=0u32;
    for read in reads{if read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(read.command,&query_values(read.command)?).map_err(|_|bad())?{return Err(bad());}
        if let Some((index,time))=crate::usegift::outbound(codec,read.command,&read.wire,&read.body)?{
            if signed_index.is_some_and(|old|old.checked_add(1)!=Some(index))||clock>0&&(time<clock||u64::from(time)>=u64::from(clock)+9){return Err(bad());}signed_index=Some(index);
        }
        let window=packets.iter().filter(|p|read.floor<p.sequence&&p.sequence<=read.through).cloned().collect::<Vec<_>>();if window.last().is_none_or(|p|p.sequence!=read.through){return Err(bad());}
        let required=if read.command==10300{vec![10301,10302]}else{vec![read.command]};
        for code in required{let hits=window.iter().filter(|p|p.command==code).collect::<Vec<_>>();if hits.len()!=1{return Err(bad());}selected.insert(code,hits[0].clone());}
        if read.command==1199{let next=n(selected[&1199].data.as_ref().ok_or_else(bad)?,"time")?;if next==0||next<clock||clock>0&&crate::spending::server_day(i64::from(next)).ok()!=crate::spending::server_day(i64::from(clock)).ok(){return Err(bad());}clock=next;}
        if(10500..=10503).contains(&read.command){bag_windows.push((read.command,window.clone()));}
        cursor=read.through;
    }
    if cursor!=seq{return Err(bad());}let value=|c|selected.get(&c).and_then(|p|p.data.as_ref()).ok_or_else(bad);
    let observed=value(10301)?;if observed["rid"]!=role.rid||observed["srv_id"]!=role.server_id||observed["name"]!=role.name{return Err(bad());}
    let now=n(value(1199)?,"time")?;if now==0||n(value(24312)?,"code")?!=1{return Err(bad());}
    let info=Info::parse(value(24300)?)?;
    let bag_floor=reads.iter().find(|r|r.command==10500).ok_or_else(bad)?.floor;
    let resources_through=reads.iter().rev().find(|r|r.command==10300).ok_or_else(bad)?.through;
    if packets.iter().any(|p|bag_floor<p.sequence&&p.sequence<=resources_through&&matches!(p.command,10305|10510..=10512)){return Err("跨服天梯资源采集期间有推送变化，未使用混合基线".into());}
    let resources=resources::Resources::capture(codec,value(10302)?,&bag_windows)?;
    
    let pool=selected.get(&24301).map(|p|p.data.clone().ok_or_else(bad)).transpose()?;if let Some(v)=&pool{opponents(v)?;}
    let busy=selected.get(&20060).map(|p|p.data.clone().ok_or_else(bad)).transpose()?;if let Some(v)=&busy{if n(v,"combat_type")?!=18||n(v,"type")?>1{return Err(bad());}}
    Ok(Snapshot{role:observed.clone(),now,info,resources,pool,busy,cursor})
}
impl Snapshot{
    pub(crate) fn select_challenge(&self,attempted:&BTreeSet<(u32,String)>,mut allowed:impl FnMut(&Value)->Result<bool>)->Result<Option<Plan>>{
        if self.info.can==0{return Ok(None);}if n(&self.role,"lev")?<40{return Err(bad());}if self.busy.as_ref().is_none_or(|v|v["type"]!=0){return Err(bad());}
        let mut pool=opponents(self.pool.as_ref().ok_or_else(bad)?)?;
        pool.retain(|r|n(r,"rank").is_ok_and(|n|n>0&&(self.info.rank==0||n<self.info.rank))&&n(r,"power").is_ok_and(|n|n>0));
        pool.sort_by_key(|r|(n(r,"power").unwrap_or(u32::MAX),n(r,"rank").unwrap_or(u32::MAX),n(r,"idx").unwrap_or(u32::MAX)));
        for target in pool{let key=(n(&target,"rid")?,target["srv_id"].as_str().ok_or_else(bad)?.into());
            if key==(n(&self.role,"rid")?,self.role["srv_id"].as_str().ok_or_else(bad)?.into())||attempted.contains(&key){continue;}
            if allowed(&target)?{return Ok(Some(Plan::Challenge{target,remaining:self.info.can}));}
        }Ok(None)
    }
}
pub(crate) fn resumed_target(role:&Role,value:&Value)->Result<Value>{
    if n(value,"combat_type")?!=18||value["actor_role_name"]!=role.name{return Err(bad());}
    let target=value["target_role_name"].as_str().filter(|s|!s.is_empty()).ok_or_else(bad)?;let objects=list(value,"objects")?;
    if !objects.iter().any(|v|v["owner_id"]==role.rid&&v["owner_srv_id"]==role.server_id&&v["group"]==1){return Err(bad());}
    let mut identities=BTreeSet::new();for row in objects.iter().filter(|v|v["group"]==2){let rid=n(row,"owner_id")?;let srv=row["owner_srv_id"].as_str().filter(|s|!s.is_empty()).ok_or_else(bad)?;if rid>0{identities.insert((rid,srv.to_owned()));}}
    if identities.len()!=1{return Err(bad());}let(rid,srv)=identities.into_iter().next().ok_or_else(bad)?;
    if rid==role.rid&&srv==role.server_id{return Err(bad());}Ok(json!({"rid":rid,"srv_id":srv,"name":target}))
}
