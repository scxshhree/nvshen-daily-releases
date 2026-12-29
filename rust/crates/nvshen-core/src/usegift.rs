//! The original39158 token choice and exact inventory-delivery semantics.
use crate::{codec::Codec,economic_resources::complete_native_packet,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T> = std::result::Result<T,String>;
fn bad()->String {"自選禮包原生配置、背包或交付证据无效".into()}
fn uint(value:&Value,key:&str)->Result<u32> {
    value.get(key).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Options {saved:Value,pub(crate) use_gift:bool,pub(crate) dry:bool,
    pub(crate) maximum:u32,pub(crate) sub:u32,pub(crate) group:u32,pub(crate) bids:Vec<u32>}
impl Options {
    pub(crate) fn parse(saved:Option<&Value>)->Result<Self> {
        let saved=saved.cloned().unwrap_or(Value::Null);
        let empty=serde_json::Map::new();
        let object=if saved.is_null() {&empty}else{saved.as_object().ok_or_else(bad)?};
        let flag=|key:&str,default:bool|object.get(key).map_or(Ok(default),|value|value.as_bool().ok_or_else(bad));
        let count=|key:&str,default:u32|object.get(key).map_or(Ok(default),|value|
            value.as_u64().and_then(|v|u32::try_from(v).ok()).ok_or_else(bad));
        let maximum=count("max_use",1)?;if maximum>10 {return Err(bad());}
        let bids=match object.get("bids") {None=>vec![39158],Some(value)=>{
            let rows=value.as_array().ok_or_else(bad)?;let mut bids=Vec::new();let mut seen=BTreeSet::new();
            for value in rows {let bid=value.as_u64().filter(|bid|*bid==39158).ok_or_else(bad)? as u32;
                if !seen.insert(bid) {return Err(bad());}bids.push(bid);}bids
        }};
        let use_gift=flag("use",false)?;let dry=flag("dry_run",true)?;
        let sub=count("sub_bid",0)?;let group=count("sort_id",1)?;
        Ok(Self {saved,use_gift,dry,maximum,sub,group,bids})
    }
    pub(crate) fn writes(&self)->bool {self.use_gift&&!self.dry&&self.maximum>0&&!self.bids.is_empty()}
    pub(crate) fn saved(&self)->&Value {&self.saved}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reward {id:u32,pub(crate) bid:u32,pub(crate) num:u32,bind:u8,career:u32,sex:u8,
    min_lev:u32,max_lev:u32,auto_open:u8,sort_id:u32}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Gift {id:u32,name:String,choices:Vec<Reward>}
#[derive(Clone)]
pub(crate) struct Rules {gift:Gift}
#[cfg(test)]
thread_local! {static TEST_RULES:std::cell::RefCell<Option<Value>>=const {std::cell::RefCell::new(None)};}
#[cfg(test)]
pub(crate) fn set_test_rules(value:Option<Value>) {TEST_RULES.with(|slot|*slot.borrow_mut()=value);}
impl Rules {
    pub(crate) fn parse(value:&Value)->Result<Self> {
        if value["schema"]!=1||value["gifts"].as_object().is_none_or(|map|map.len()!=1||!map.contains_key("39158")) {return Err(bad());}
        let gift:Gift=serde_json::from_value(value["gifts"]["39158"].clone()).map_err(|_|bad())?;
        if gift.id!=39158||gift.name.is_empty()||gift.choices.is_empty() {return Err(bad());}
        let mut seen=BTreeSet::new();
        for row in &gift.choices {
            if row.id!=39158||!matches!(row.bid,17210|17211)||!seen.insert(row.bid)||row.num==0||row.sort_id==0
                ||row.min_lev==0||row.max_lev==0||row.min_lev>row.max_lev||row.career!=0||row.sex!=2
                ||row.bind>1||row.auto_open!=1 {return Err(bad());}
        }
        Ok(Self {gift})
    }
    pub(crate) fn bundled()->Result<Self> {
        #[cfg(test)]
        if let Some(value)=TEST_RULES.with(|slot|slot.borrow().clone()) {return Self::parse(&value);}
        let value=serde_json::from_str(include_str!("../../../data/usegift-rules.json")).map_err(|_|bad())?;
        Self::parse(&value)
    }
    pub(crate) fn rewards(&self,sub:u32,group:u32,level:u32)->Result<Vec<Reward>> {
        let mut rows=self.gift.choices.iter().filter(|row|row.sort_id==group&&row.min_lev<=level&&level<=row.max_lev).cloned().collect::<Vec<_>>();
        if rows.is_empty()||!rows.iter().any(|row|row.bid==sub) {return Err("自選禮包奖励与分组不匹配或未达到等级，未使用".into());}
        rows.sort_by_key(|row|row.bid);Ok(rows)
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag {volume:u32,open_times:u8,items:BTreeMap<u32,Value>}
impl Bag {
    pub(crate) fn observe(codec:&Codec,packets:&[Packet])->Result<Self> {
        let mut header=None;let mut items=BTreeMap::new();let mut through=0;let mut bytes=0usize;let mut supplements=BTreeSet::new();
        for packet in packets {
            if packet.sequence<=through {return Err(bad());}through=packet.sequence;
            if !matches!(packet.command,10500|10504) {return Err(bad());}
            bytes=bytes.checked_add(packet.body.len()).filter(|n|*n<=8*1024*1024).ok_or_else(bad)?;
            let value=complete_native_packet(codec,packet).map_err(|_|bad())?;
            if packet.command==10500 {
                if header.is_some()||value.as_object().is_none_or(|map|map.len()!=3) {return Err(bad());}
                header=Some((uint(value,"volume")?,u8::try_from(uint(value,"open_times")?).map_err(|_|bad())?));
            }else if header.is_none()||value.as_object().is_none_or(|map|map.len()!=1)||!supplements.insert(packet.body.to_vec()) {return Err(bad());}
            let rows=value["item_list"].as_array().ok_or_else(bad)?;let mut page_ids=BTreeSet::new();
            for row in rows {
                let id=uint(row,"id")?;let bid=uint(row,"base_id")?;uint(row,"quantity")?;
                if id==0||bid==0||!page_ids.insert(id)||items.get(&id).is_some_and(|old|old!=row) {return Err(bad());}
                items.entry(id).or_insert_with(||row.clone());
            }
        }
        if packets.len()>1024 {return Err(bad());}
        let (volume,open_times)=header.ok_or_else(bad)?;Ok(Self {volume,open_times,items})
    }
    pub(crate) fn available(&self,options:&Options)->Result<u64> {
        self.items.values().filter(|row|options.bids.contains(&uint(row,"base_id").unwrap_or_default()))
            .try_fold(0u64,|sum,row|sum.checked_add(u64::from(uint(row,"quantity")?)).ok_or_else(bad))
    }
    fn target(&self,options:&Options)->Result<Option<u32>> {
        for (id,row) in &self.items {if options.bids.contains(&uint(row,"base_id")?)&&uint(row,"quantity")?>0 {return Ok(Some(*id));}}
        Ok(None)
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"volume":self.volume,"open_times":self.open_times,"item_list":self.items.values().collect::<Vec<_>>()})
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {pub(crate) bag:Bag,pub(crate) assets:Value}
impl Snapshot {
    pub(crate) fn observe(codec:&Codec,bag:&[Packet],assets:&Packet)->Result<Self> {
        let value=complete_native_packet(codec,assets).map_err(|_|bad())?;
        if assets.command!=10302||!crate::login::gateway::valid_assets(value)||uint(value,"lev")?==0 {return Err(bad());}
        uint(value,"gold")?;uint(value,"coin")?;
        Ok(Self {bag:Bag::observe(codec,bag)?,assets:value.clone()})
    }
    pub(crate) fn plan(&self,options:&Options,rules:&Rules)->Result<Option<Plan>> {
        if !options.writes() {return Ok(None);}
        let Some(instance)=self.bag.target(options)? else{return Ok(None);};
        if options.sub==0||options.group==0 {return Err("请明确选择奖励及对应分组；未发送空选项或消耗礼包".into());}
        let rewards=rules.rewards(options.sub,options.group,uint(&self.assets,"lev")?)?;
        Ok(Some(Plan {instance,group:options.group,rewards}))
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {pub(crate) instance:u32,group:u32,pub(crate) rewards:Vec<Reward>}
impl Plan {
    pub(crate) fn values(&self)->Value {
        let mut args=self.rewards.iter().map(|row|json!({"name":1,"value":row.bid,"str":""})).collect::<Vec<_>>();
        args.push(json!({"name":2,"value":self.group,"str":""}));
        json!({"id":self.instance,"quantity":1,"args":args})
    }
}
pub(crate) fn confirmed(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<Value> {
    let old=&before.bag;let new=&after.bag;let target=old.items.get(&plan.instance).ok_or_else(bad)?;
    let quantity=uint(target,"quantity")?.checked_sub(1).ok_or_else(bad)?;
    let mut expected_target=target.clone();expected_target["quantity"]=json!(quantity);
    if old.volume!=new.volume||old.open_times!=new.open_times
        ||if quantity>0 {new.items.get(&plan.instance)!=Some(&expected_target)}
          else {new.items.get(&plan.instance).is_some_and(|row|row!=&expected_target)} {return Err(bad());}
    let outputs=plan.rewards.iter().map(|row|row.bid).collect::<BTreeSet<_>>();
    if outputs.contains(&uint(target,"base_id")?) {return Err(bad());}
    let totals=|bag:&Bag|->Result<BTreeMap<u32,u64>> {
        let mut totals=BTreeMap::<u32,u64>::new();
        for row in bag.items.values() {let bid=uint(row,"base_id")?;let total=totals.entry(bid).or_default();
            *total=total.checked_add(u64::from(uint(row,"quantity")?)).ok_or_else(bad)?;}
        totals.retain(|_,quantity|*quantity>0);Ok(totals)
    };
    let mut expected=totals(old)?;let gift=expected.get_mut(&39158).ok_or_else(bad)?;
    *gift=gift.checked_sub(1).ok_or_else(bad)?;
    for row in &plan.rewards {let total=expected.entry(row.bid).or_default();*total=total.checked_add(u64::from(row.num)).ok_or_else(bad)?;}
    expected.retain(|_,quantity|*quantity>0);
    let unrelated=|bag:&Bag|bag.items.iter().filter(|(id,row)|**id!=plan.instance
        &&!outputs.contains(&uint(row,"base_id").unwrap_or_default())&&uint(row,"quantity").unwrap_or_default()>0)
        .map(|(id,row)|(*id,row.clone())).collect::<BTreeMap<_,_>>();
    if expected!=totals(new)?||unrelated(old)!=unrelated(new)
        ||uint(&after.assets,"gold")?<uint(&before.assets,"gold")?
        ||uint(&after.assets,"coin")?<uint(&before.assets,"coin")?
        ||uint(&after.assets,"lev")?!=uint(&before.assets,"lev")? {return Err(bad());}
    Ok(json!({"used":1,"instance":plan.instance,"quantity":1,"rewards":plan.rewards,
        "before":before,"after":after,"grantsReplay":false}))
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,
    pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
pub(crate) fn outbound(codec:&Codec,command:u16,wire:&[u8],body:&[u8])->Result<Option<(u32,u32)>> {
    if !crate::transport::needs_signature(command) {
        return if crate::codec::frame(command,body).map_err(|_|bad())?==wire {Ok(None)}else{Err(bad())};
    }
    let size=u32::from_be_bytes(wire.get(..4).ok_or_else(bad)?.try_into().map_err(|_|bad())?) as usize;
    let end=size.checked_add(4).filter(|end|*end<=wire.len()).ok_or_else(bad)?;
    if size<2||wire.get(4..6)!=Some(1197u16.to_be_bytes().as_slice()) {return Err(bad());}
    let mut used=0;let value=crate::codec::decode_fields(&codec.schema.send["1197"],wire.get(6..end).ok_or_else(bad)?,&mut used,0).map_err(|_|bad())?;
    let index=uint(&value,"idx")?;let time=uint(&value,"time")?;
    if used!=end-6||index==0||time==0||value!=crate::transport::signing_fields(command,index,time)
        ||wire.get(end..)!=Some(crate::codec::frame(command,body).map_err(|_|bad())?.as_slice()) {return Err(bad());}
    Ok(Some((index,time)))
}
pub(crate) fn native_snapshot(codec:&Codec,role:&crate::login::gateway::Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)> {
    let commands=[1199,10500,10300,1199];
    if reads.len()!=4||packets.is_empty() {return Err(bad());}
    let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;
    for packet in packets {if Some(packet.sequence)!=cursor.checked_add(1) {return Err(bad());}
        complete_native_packet(codec,packet).map_err(|_|bad())?;cursor=packet.sequence;}
    cursor=packets[0].sequence-1;
    let mut time=0u32;let mut index=None;let mut bag:Vec<Packet>=Vec::new();let mut assets:Option<Packet>=None;
    for (read,command) in reads.iter().zip(commands) {
        if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())? {return Err(bad());}
        if let Some((next,signed_at))=outbound(codec,command,&read.wire,&read.body)? {
            if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||time>0&&(signed_at<time||u64::from(signed_at)>=u64::from(time)+9) {return Err(bad());}
            index=Some(next);
        }
        let rows=packets.iter().filter(|packet|packet.sequence>cursor&&packet.sequence<=read.through).collect::<Vec<_>>();
        if rows.last().is_none_or(|packet|packet.sequence!=read.through) {return Err(bad());}
        for packet in &rows {
            if matches!(packet.command,1199|10102|10301|10302|10500|10504)
                &&!match command {1199=>packet.command==1199,10300=>matches!(packet.command,10301|10302),10500=>matches!(packet.command,10500|10504),_=>false} {return Err(bad());}
        }
        if command==1199 {
            let clocks=rows.iter().filter(|packet|packet.command==1199).collect::<Vec<_>>();
            if clocks.len()!=1 {return Err(bad());}let next=uint(clocks[0].data.as_ref().ok_or_else(bad)?,"time")?;
            if next==0||next<time||time>0&&crate::spending::server_day(i64::from(next)).ok()!=crate::spending::server_day(i64::from(time)).ok() {return Err(bad());}time=next;
        }else if command==10500 {bag=rows.into_iter().filter(|packet|matches!(packet.command,10500|10504)).cloned().collect();}
        else {
            let roles=rows.iter().filter(|packet|packet.command==10301).collect::<Vec<_>>();
            let wallets=rows.iter().filter(|packet|packet.command==10302).collect::<Vec<_>>();
            if roles.len()!=1||wallets.len()!=1 {return Err(bad());}
            let observed:crate::login::gateway::Role=serde_json::from_value(roles[0].data.clone().ok_or_else(bad)?).map_err(|_|bad())?;
            if observed.rid!=role.rid||observed.server_id!=role.server_id||observed.name!=role.name {return Err(bad());}
            assets=Some((**wallets[0]).clone());
        }
        cursor=read.through;
    }
    if cursor!=packets.last().ok_or_else(bad)?.sequence {return Err(bad());}
    let bag_anchor=bag.iter().find(|packet|packet.command==10500).ok_or_else(bad)?.sequence;
    let asset=assets.ok_or_else(bad)?;
    if packets.iter().any(|packet|matches!(packet.command,10510..=10512)&&packet.sequence>bag_anchor
        ||packet.command==10305&&packet.sequence>asset.sequence) {return Err(bad());}
    Ok((Snapshot::observe(codec,&bag,&asset)?,time))
}

#[cfg(test)]
#[path="usegift_domain_tests.rs"]
mod tests;
