//! Original daily cumulative cross-arena participation and free chest rules.
//! Pure parsed facts never grant native socket or receipt authority.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Serialize,Deserialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
pub(crate) fn bad()->String{"跨服竞技原生来源、战斗或独立交付未确认；原记录保留".into()}
pub(crate) fn n(v:&Value,key:&str)->Result<u32>{v.get(key).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
pub(crate) fn list<'a>(v:&'a Value,key:&str)->Result<&'a Vec<Value>>{v.get(key).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) fn native<'a>(codec:&Codec,p:&'a Packet)->Result<&'a Value>{
    let pinned=Codec::bundled().map_err(|_|bad())?;let key=p.command.to_string();
    if codec.schema.recv.get(&key)!=pinned.schema.recv.get(&key){return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,p).map_err(|_|bad())
}
#[path="crossarena_resources.rs"]pub(crate) mod resources;
#[path="crossarena_battle.rs"]pub(crate) mod battle;
pub(crate) const TICKET:u32=10103;pub(crate) const TICKET_COST:u32=3;pub(crate) const MAX_ACTIONS:u32=15;
pub(crate) const TIERS:[u32;3]=[1,3,5];
fn rules()->Result<()>{let raw:Value=serde_json::from_str(include_str!("../../../data/crossarena-rules.json")).map_err(|_|bad())?;
    if raw["schema"]!=1||raw["ticket"]!=TICKET||raw["cost"]!=TICKET_COST||raw["skipAfter"]!=10||raw["minimumLevel"]!=105||raw["maximumActions"]!=MAX_ACTIONS||raw["weekdays"]!=json!([2,4,6])||raw["awards"]!=json!({"1":[[30,100]],"3":[[30,200]],"5":[[30,200],[10403,1]]})||raw["sources"].as_object().is_none_or(|m|m.len()!=2||m.values().any(|v|v.as_str().is_none_or(|s|s.len()!=64||!s.bytes().all(|b|b.is_ascii_hexdigit())))){return Err(bad());}Ok(())}
pub(crate) fn awards(tier:u32)->Result<BTreeMap<u32,u64>>{match tier{
    1=>Ok(BTreeMap::from([(30,100)])),3=>Ok(BTreeMap::from([(30,200)])),5=>Ok(BTreeMap::from([(30,200),(10403,1)])),_=>Err(bad())}}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Options{pub(crate) times:u32,pub(crate) dry:bool,raw:Value}
impl Options{
    pub(crate) fn parse(raw:Option<&Value>)->Result<Self>{rules()?;let raw=raw.cloned().unwrap_or(Value::Null);
        let empty=matches!(&raw,Value::Null|Value::Bool(false))||raw==json!(0)||raw==json!("")||raw==json!([])||raw==json!({});
        let map=if empty{None}else{Some(raw.as_object().ok_or_else(bad)?)};
        let times=map.and_then(|m|m.get("times")).map_or(Ok(5),|v|v.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|(1..=5).contains(n)).ok_or_else(bad))?;
        let dry=map.and_then(|m|m.get("dry_run")).map_or(Ok(false),|v|v.as_bool().ok_or_else(bad))?;Ok(Self{times,dry,raw})
    }
    pub(crate) fn saved(&self)->&Value{&self.raw}
    pub(crate) fn writes(&self)->bool{!self.dry}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read{pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct Control{pub(crate) command:u16,pub(crate) token:u64,pub(crate) floor:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
pub(crate) fn query_values(command:u16)->Result<Value>{match command{25605=>Ok(json!({"type":1})),20060=>Ok(json!({"combat_type":28})),1199|10300|10500..=10503|25600|25601|25607|25610=>Ok(json!({})),_=>Err(bad())}}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub(crate) struct Progress{pub(crate) had:u32,pub(crate) claimed:BTreeSet<u32>}
impl Progress{
    pub(crate) fn parse(value:&Value)->Result<Self>{let had=n(value,"had_combat_num")?;if had>65535{return Err(bad());}let mut claimed=BTreeSet::new();
        for row in list(value,"num_list")?{let num=n(row,"num")?;if !TIERS.contains(&num)||num>had||!claimed.insert(num){return Err(bad());}}
        Ok(Self{had,claimed})
    }
    pub(crate) fn continues(&self,old:&Self)->bool{self.had>=old.had&&self.claimed.is_superset(&old.claimed)}
    pub(crate) fn next_chest(&self)->Option<u32>{TIERS.into_iter().find(|t|*t<=self.had&&!self.claimed.contains(t))}
    pub(crate) fn satisfied(&self,want:u32)->bool{self.had>=want&&TIERS.iter().filter(|t|**t<=want).all(|t|self.claimed.contains(t))}
}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub(crate) struct Info{pub(crate) raw:Value,pub(crate) start:u32,pub(crate) end:u32,pub(crate) season:u32,pub(crate) score:u32}
impl Info{
    pub(crate) fn parse(v:&Value,now:u32)->Result<Self>{for (key,max)in[("rank",65535),("max_rank",65535),("can_combat_num",255),("buy_combat_num",255),("is_auto",1)]{if n(v,key)?>max{return Err(bad());}}
        let(start,end)=(n(v,"start_time")?,n(v,"end_time")?);if start==0||start>=end||now<start||now>=end||v["ref_time"].as_i64().is_none_or(|n|i32::try_from(n).is_err()){return Err(bad());}
        Ok(Self{raw:v.clone(),start,end,season:n(v,"season_combat_num")?,score:n(v,"score")?})
    }
    pub(crate) fn same_season(&self,old:&Self)->bool{self.start==old.start&&self.end==old.end&&self.raw["buy_combat_num"]==old.raw["buy_combat_num"]}
}
pub(crate) fn formation(v:&Value)->Result<()> {
    if n(v,"type")?!=1{return Err(bad());}let mut orders=BTreeSet::new();let mut ids=BTreeSet::new();let mut populated=0;
    for team in list(v,"formations")?{let order=n(team,"order")?;if !(1..=3).contains(&order)||!orders.insert(order)||n(team,"formation_type")?>255||n(team,"is_hidden")?>1{return Err(bad());}n(team,"hallows_id")?;
        let mut slots=BTreeSet::new();let rows=list(team,"pos_info")?;for row in rows{let(pos,id)=(n(row,"pos")?,n(row,"id")?);if !(1..=6).contains(&pos)||id==0||!slots.insert(pos)||!ids.insert(id){return Err(bad());}}
        if !rows.is_empty(){if n(team,"formation_type")?==0{return Err(bad());}populated+=1;}
    }if populated<2{return Err("跨服竞技至少需要两支已保存队伍，请先在游戏中布阵".into());}Ok(())
}
pub(crate) fn opponents(v:&Value)->Result<Vec<Value>>{if n(v,"type")?!=0{return Err(bad());}let mut ids=BTreeSet::new();let mut indices=BTreeSet::new();let mut out=vec![];
    for row in list(v,"f_list")?{let rid=n(row,"rid")?;let idx=n(row,"idx")?;let srv=row["srv_id"].as_str().ok_or_else(bad)?;let name=row["name"].as_str().ok_or_else(bad)?;
        if rid==0||!(1..=255).contains(&idx)||name.is_empty()||!ids.insert((rid,srv.to_owned()))||!indices.insert(idx){return Err(bad());}n(row,"power")?;n(row,"score")?;out.push(row.clone());}Ok(out)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="kind",deny_unknown_fields)]
pub(crate) enum Plan{Challenge{target:Value,is_auto:u8,had:u32},Resume{status_floor:u64,resume_sequence:u64,had:u32,target:String},Chest{tier:u32,had:u32}}
impl Plan{
    pub(crate) fn command(&self)->u16{match self{Self::Challenge{..}=>25606,Self::Chest{..}=>25608,Self::Resume{..}=>20028}}
    pub(crate) fn values(&self)->Value{match self{Self::Challenge{target,is_auto,..}=>json!({"rid":target["rid"],"srv_id":target["srv_id"],"is_auto":is_auto}),Self::Chest{tier,..}=>json!({"num":tier}),Self::Resume{..}=>json!({})}}
    pub(crate) fn had(&self)->u32{match self{Self::Challenge{had,..}|Self::Resume{had,..}|Self::Chest{had,..}=>*had}}
    pub(crate) fn debit(&self)->u64{if matches!(self,Self::Challenge{..}){u64::from(TICKET_COST)}else{0}}
    pub(crate) fn reward(&self)->Result<BTreeMap<u32,u64>>{match self{Self::Chest{tier,..}=>awards(*tier),_=>Ok(BTreeMap::new())}}
}
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub(crate) struct Snapshot{pub(crate) role:Value,pub(crate) now:u32,pub(crate) info:Info,pub(crate) progress:Progress,pub(crate) resources:resources::Resources,pub(crate) form:Option<Value>,pub(crate) pool:Option<Value>,pub(crate) busy:Option<Value>,pub(crate) cursor:u64}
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
    let now=n(value(1199)?,"time")?;if now==0||n(value(25610)?,"code")?!=1{return Err(bad());}
    let info=Info::parse(value(25600)?,now)?;let progress=Progress::parse(value(25607)?)?;
    let bag_floor=reads.iter().find(|r|r.command==10500).ok_or_else(bad)?.floor;
    let resources_through=reads.iter().rev().find(|r|r.command==10300).ok_or_else(bad)?.through;
    if packets.iter().any(|p|bag_floor<p.sequence&&p.sequence<=resources_through&&matches!(p.command,10305|10510..=10512)){return Err("跨服竞技资源采集期间有推送变化，未使用混合基线".into());}
    let resources=resources::Resources::capture(codec,value(10302)?,&bag_windows)?;
    let form=selected.get(&25605).map(|p|p.data.clone().ok_or_else(bad)).transpose()?;if let Some(v)=&form{formation(v)?;}
    let pool=selected.get(&25601).map(|p|p.data.clone().ok_or_else(bad)).transpose()?;if let Some(v)=&pool{opponents(v)?;}
    let busy=selected.get(&20060).map(|p|p.data.clone().ok_or_else(bad)).transpose()?;if let Some(v)=&busy{if n(v,"combat_type")?!=28||n(v,"type")?>1{return Err(bad());}}
    Ok(Snapshot{role:observed.clone(),now,info,progress,resources,form,pool,busy,cursor})
}
impl Snapshot{
    pub(crate) fn select_chest(&self)->Option<Plan>{self.progress.next_chest().map(|tier|Plan::Chest{tier,had:self.progress.had})}
    pub(crate) fn select_challenge(&self,options:&Options,mut allowed:impl FnMut(&Value)->Result<bool>)->Result<Option<Plan>>{
        if self.progress.had>=options.times{return Ok(None);}if self.role["lev"].as_u64().is_none_or(|v|v<105)||self.resources.main_tickets()?<u64::from(TICKET_COST){return Err("跨服竞技等级或现有挑战券不足，未购买".into());}
        if self.busy.as_ref().is_none_or(|v|v["type"]!=0){return Err(bad());}formation(self.form.as_ref().ok_or_else(bad)?)?;
        for target in opponents(self.pool.as_ref().ok_or_else(bad)?)?{if allowed(&target)?{return Ok(Some(Plan::Challenge{target,is_auto:u8::from(self.info.season>=10),had:self.progress.had}));}}
        Err("跨服竞技没有允许挑战的当前对手，未刷新或购买".into())
    }
}
