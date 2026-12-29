//! Complete original Guildbox preferences and four independently confirmed actions.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String {"公會寶箱原始状态、参数或资源未确认".into()}
pub(crate) fn n(v:&Value,k:&str)->Result<u32> {v.get(k).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {saved:Value,pub(crate) claim_war:bool,pub(crate) claim_voyage:bool,pub(crate) add_buff:bool,pub(crate) buy_count:bool,pub(crate) dry:bool}
impl Options {
    pub(crate) fn parse(value:Option<&Value>)->Result<Self> {
        let saved=value.cloned().unwrap_or_else(||json!({}));let empty=serde_json::Map::new();let row=if saved.is_null(){&empty}else{saved.as_object().ok_or_else(bad)?};
        let flag=|key,default|row.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
        Ok(Self {claim_war:flag("claim_war",true)?,claim_voyage:flag("claim_voyage",true)?,add_buff:flag("add_buff",false)?,
            buy_count:flag("buy_count",false)?,dry:flag("dry_run",false)?,saved})
    }
    pub(crate) fn saved(&self)->&Value {&self.saved}
    pub(crate) fn writes(&self)->bool {!self.dry&&(self.claim_war||self.claim_voyage||self.add_buff||self.buy_count)}
    pub(crate) fn enabled(&self,phase:Phase)->bool {!self.dry&&match phase {Phase::War=>self.claim_war,Phase::Buff=>self.add_buff,Phase::Buy=>self.buy_count,Phase::Voyage=>self.claim_voyage}}
}
pub(crate) fn rules()->Result<Value> {
    let value:Value=serde_json::from_str(include_str!("../../../data/guildbox-native-rules.json")).map_err(|_|bad())?;
    if value["schema"]!=1||value["nativeAsset15"]!="red_gold_or_gold"||value["buff"]!=json!({"item":10020,"quantity":1,"diamondCost":20,"maximumLevel":10,"diamondKinds":["gold","red_gold"]})
        ||value["buyType"]!=0||value["commands"]!=json!({"war":24221,"buff":21305,"buy":21312,"voyage":23806}) {return Err(bad());}
    for (step,cost) in [(1,20),(2,30),(3,40),(4,60)] {if value["buy"][step.to_string()]!=json!({"asset":15,"cost":cost,"vip":0}) {return Err(bad());}}
    Ok(value)
}
pub(crate) fn native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value> {
    let bundled=Codec::bundled().map_err(|_|bad())?;
    if codec.schema.recv.get(&packet.command.to_string())!=bundled.schema.recv.get(&packet.command.to_string()) {return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|bad())
}
pub(crate) use crate::usegift::{Read,outbound};
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {pub(crate) role:Value,pub(crate) war:Value,pub(crate) dispatch:Value,pub(crate) quota:Value,pub(crate) bag:crate::usegift::Bag,pub(crate) assets:Value,pub(crate) now:u32}
impl Snapshot {
    pub(crate) fn evidence(&self)->Value {json!(self)}
    pub(crate) fn item_total(&self)->Result<u32> {
        self.bag.evidence()["item_list"].as_array().ok_or_else(bad)?.iter().filter(|r|r["base_id"]==10020)
            .try_fold(0u32,|sum,r|sum.checked_add(n(r,"quantity")?).ok_or_else(bad))
    }
    pub(crate) fn plan(&self,options:&Options,phase:Phase)->Result<Option<Plan>> {
        rules()?;if options.dry {return Ok(None);}
        let plan=match phase {
            Phase::War if options.claim_war=>{
                let state=war(&self.war)?;let owner=(n(&self.role,"rid")?,self.role["srv_id"].as_str().ok_or_else(bad)?);
                if state["status"]!=1||n(&state,"end_time")?<=self.now||state["guild_war_box"].as_array().ok_or_else(bad)?.iter().any(|row|row["rid"]==owner.0&&row["sid"]==owner.1) {return Ok(None);}
                let selected=state["guild_war_box"].as_array().ok_or_else(bad)?.iter().filter(|row|row["rid"]==0).map(|row|n(row,"order")).collect::<Result<Vec<_>>>()?.into_iter().min();
                let Some(order)=selected else{return Ok(None);};let mut plan=Plan::new(phase,false,0,0);plan.order=Some(u16::try_from(order).map_err(|_|bad())?);plan.expiry=Some(n(&state,"end_time")?);plan
            },
            Phase::Buff if options.add_buff&&n(&self.quota,"buff_lev")?<10=>{
                let item=self.item_total()?>0;Plan::new(phase,item,if item {0}else{20},0)
            },
            Phase::Buy if options.buy_count&&n(&self.quota,"count")?==0=>{
                let step=n(&self.quota,"buy_count")?.checked_add(1).ok_or_else(bad)?;
                let costs=[20,30,40,60];let cost=*costs.get(step.checked_sub(1).ok_or_else(bad)? as usize).ok_or("普通挑战次数已达配置上限")?;
                Plan::new(phase,false,cost,step)
            },
            Phase::Voyage if options.claim_voyage=>{
                let state=crate::free_rewards::dispatch_claim_native::State::parse(self.dispatch.clone())?;state.check_maturation(i64::from(self.now))?;
                let orders=state.finished().into_iter().collect::<Vec<_>>();if orders.is_empty(){return Ok(None);}
                let mut plan=Plan::new(phase,false,0,0);plan.orders=orders;plan.expiry=state.order_list.iter().filter(|r|r.status==2).map(|r|r.end_time).min();plan
            },
            _=>return Ok(None),
        };
        if plan.cost>0&&self.balance(&plan)?<plan.cost {return Err("公会副本消费余额不足，未发送".into());}
        Ok(Some(plan))
    }
    pub(crate) fn balance(&self,plan:&Plan)->Result<u32> {
        let _=plan;let gold=n(&self.assets,"gold")?;gold.checked_add(n(&self.assets,"red_gold")?).ok_or_else(bad)
    }
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase {War,Buff,Buy,Voyage}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {pub(crate) phase:Phase,pub(crate) item:bool,pub(crate) cost:u32,pub(crate) step:u32,pub(crate) order:Option<u16>,pub(crate) orders:Vec<u32>,pub(crate) expiry:Option<u32>}
impl Plan {
    fn new(phase:Phase,item:bool,cost:u32,step:u32)->Self {Self {phase,item,cost,step,order:None,orders:vec![],expiry:None}}
    pub(crate) fn command(&self)->u16 {match self.phase {Phase::War=>24221,Phase::Buff=>21305,Phase::Buy=>21312,Phase::Voyage=>23806}}
    pub(crate) fn values(&self)->Value {match self.phase {Phase::War=>json!({"order":self.order}),Phase::Buy=>json!({"type":0}),_=>json!({})}}
    pub(crate) fn reward(&self)->bool {matches!(self.phase,Phase::War|Phase::Voyage)}
    pub(crate) fn clock_valid(&self,now:i64)->bool {self.expiry.is_none_or(|expiry|now<i64::from(expiry))}
    pub(crate) fn category(&self)->&'static str {if self.phase==Phase::Buff {"other"}else{"guildboss"}}
    pub(crate) fn allowed(&self,before:&Snapshot,options:&Options)->Result<()> {
        if before.plan(options,self.phase)?.as_ref()!=Some(self) {return Err(bad());}Ok(())
    }
}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)> {
    let commands=[1199,24220,21300,23800,10500,10300,1199];if reads.len()!=commands.len()||packets.is_empty()||packets.len()>8192 {return Err(bad());}
    let bundled=Codec::bundled().map_err(|_|bad())?;let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;
    for p in packets {if cursor.checked_add(1)!=Some(p.sequence) {return Err(bad());}native(codec,p)?;cursor=p.sequence;}
    cursor=packets[0].sequence-1;let mut index=None;let mut now=0;let mut bag=Vec::new();let mut quota=None;let mut quota_sequence=0;let mut wallet=None;let mut observed_role=None;let mut war_state=None;let mut dispatch=None;let mut war_at=0;let mut dispatch_at=0;
    for (read,command) in reads.iter().zip(commands) {
        if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())?
            ||codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(bad());}
        if let Some((next,time))=outbound(codec,command,&read.wire,&read.body)? {
            if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||now>0&&(time<now||u64::from(time)>=u64::from(now)+9) {return Err(bad());}index=Some(next);
        }
        let rows=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).collect::<Vec<_>>();
        if rows.len()!=usize::try_from(read.through-cursor).map_err(|_|bad())? {return Err(bad());}
        let expected=match command {10300=>vec![10301,10302],10500=>vec![10500,10504],_=>vec![command]};
        for packet in &rows {if matches!(packet.command,1199|21300|24220|23800|10301|10302|10500|10504|21305|21312|24221|23806)
            &&!expected.contains(&packet.command)&&!(matches!(packet.command,21300|24220|23800)&&command==1199&&quota_sequence==0&&war_at==0) {return Err(bad());}}
        for expected_command in expected.iter().filter(|c|**c!=10504) {
            if rows.iter().filter(|p|p.command==*expected_command).count()!=1 {return Err(bad());}
        }
        let one=|c|rows.iter().find(|p|p.command==c).and_then(|p|p.data.as_ref()).cloned().ok_or_else(bad);
        match command {
            1199=>{let time=n(&one(1199)?,"time")?;if time==0||time<now||now>0&&crate::spending::server_day(i64::from(time)).ok()!=crate::spending::server_day(i64::from(now)).ok() {return Err(bad());}now=time;},
            21300=>{let value=one(21300)?;crate::guildboss::validate_quota(&value)?;if n(&value,"buff_lev")?>10 {return Err(bad());}n(&value,"buff_end_time")?;quota_sequence=rows.iter().find(|p|p.command==21300).ok_or_else(bad)?.sequence;quota=Some(value);},
            24220=>{war_state=Some(war(&one(24220)?)?);war_at=rows.iter().find(|p|p.command==24220).ok_or_else(bad)?.sequence;},
            23800=>{let state=crate::free_rewards::dispatch_claim_native::State::parse(one(23800)?)?;dispatch=Some(serde_json::to_value(state).map_err(|_|bad())?);dispatch_at=rows.iter().find(|p|p.command==23800).ok_or_else(bad)?.sequence;},
            10500=>bag=rows.into_iter().filter(|p|matches!(p.command,10500|10504)).cloned().collect(),
            10300=>{let r=one(10301)?;if n(&r,"rid")?!=role.rid||r["srv_id"]!=role.server_id||r["name"]!=role.name
                ||n(&r,"gid")?==0||r["gsrv_id"].as_str().is_none_or(|s|s.trim().is_empty()) {return Err(bad());}
                let value=one(10302)?;if !crate::login::gateway::valid_assets(&value) {return Err(bad());}observed_role=Some(r);wallet=Some(value);},
            _=>return Err(bad()),
        }cursor=read.through;
    }
    if packets.last().map(|p|p.sequence)!=Some(cursor) {return Err(bad());}
    let anchor=|c|packets.iter().find(|p|p.command==c).map(|p|p.sequence).ok_or_else(bad);
    if packets.iter().any(|p|matches!(p.command,10510..=10512)&&p.sequence>anchor(10500).unwrap_or(0)
        ||p.command==10305&&p.sequence>anchor(10302).unwrap_or(0)
        ||p.command==21300&&p.sequence>quota_sequence||p.command==24223&&p.sequence>war_at||p.command==23801&&p.sequence>dispatch_at) {return Err(bad());}
    Ok((Snapshot {role:observed_role.ok_or_else(bad)?,war:war_state.ok_or_else(bad)?,dispatch:dispatch.ok_or_else(bad)?,quota:quota.ok_or_else(bad)?,bag:crate::usegift::Bag::observe(codec,&bag)?,assets:wallet.ok_or_else(bad)?,now},now))
}
pub(crate) fn confirmed(before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Value)->Result<Value> {
    if before.role["rid"]!=after.role["rid"]||before.role["srv_id"]!=after.role["srv_id"]||before.role["name"]!=after.role["name"]
        ||before.role["gid"]!=after.role["gid"]||before.role["gsrv_id"]!=after.role["gsrv_id"]||after.now<before.now
        ||crate::spending::server_day(i64::from(before.now)).ok()!=crate::spending::server_day(i64::from(after.now)).ok()
        {return Err(bad());}
    if plan.reward() {return reward_confirmed(before,after,plan,ack);}
    if before.war!=after.war||before.dispatch!=after.dispatch {return Err(bad());}
    if ack["code"]!=1 {
        if ack["code"]!=0||plan.phase==Phase::Buy&&(ack["type"]!=0||ack["count"]!=before.quota["count"]||ack["buy_count"]!=before.quota["buy_count"]) {return Err(bad());}
        let mut expected=before.clone();expected.now=after.now;
        if &expected!=after {return Err(bad());}
        return Ok(json!({"phase":plan.phase,"command":plan.command(),"done":0,"rejected":true,"partial":false,"goldSpent":0,"redGoldSpent":0,"diamondSpent":0,
            "buffItemsSpent":0,"before":before,"after":after,"grantsReplay":false}));
    }
    let mut quota=before.quota.clone();let mut assets=before.assets.clone();
    let gold=n(&before.assets,"gold")?.checked_sub(n(&after.assets,"gold")?).ok_or_else(bad)?;
    let red=n(&before.assets,"red_gold")?.checked_sub(n(&after.assets,"red_gold")?).ok_or_else(bad)?;
    match plan.phase {
        Phase::Buff=>{
            if n(&after.quota,"buff_lev")?!=n(&before.quota,"buff_lev")?.checked_add(1).ok_or_else(bad)?
                ||n(&after.quota,"buff_end_time")?<=after.now {return Err(bad());}
            quota["buff_lev"]=after.quota["buff_lev"].clone();quota["buff_end_time"]=after.quota["buff_end_time"].clone();
            if plan.item {if gold!=0||red!=0||!one_buff_item(&before.bag.evidence(),&after.bag.evidence())? {return Err(bad());}}
            else if gold.checked_add(red)!=Some(20)||before.bag!=after.bag {return Err(bad());}
        },
        Phase::Buy=>{
            if ack["type"]!=0||ack["count"]!=1||ack["buy_count"]!=plan.step||after.quota["count"]!=1||after.quota["buy_count"]!=plan.step
                ||before.bag!=after.bag||gold.checked_add(red)!=Some(plan.cost) {return Err(bad());}
            quota["count"]=json!(1);quota["buy_count"]=json!(plan.step);
        },
        _=>return Err(bad()),
    }
    assets["gold"]=after.assets["gold"].clone();assets["red_gold"]=after.assets["red_gold"].clone();
    if quota!=after.quota||assets!=after.assets {return Err(bad());}
    Ok(json!({"phase":plan.phase,"command":plan.command(),"done":1,"partial":false,"goldSpent":gold,"redGoldSpent":red,
        "diamondSpent":gold+red,"buffItemsSpent":u32::from(plan.item),"before":before,"after":after,"grantsReplay":false}))
}
fn war(value:&Value)->Result<Value> {
    let mut value=value.clone();if n(&value,"result")?>1||n(&value,"status")?>1 {return Err(bad());}n(&value,"end_time")?;
    let rows=value["guild_war_box"].as_array_mut().ok_or_else(bad)?;if rows.len()>4096 {return Err(bad());}
    let mut orders=BTreeSet::new();let mut owners=BTreeSet::new();
    for row in rows.iter() {let order=n(row,"order")?;let rid=n(row,"rid")?;let sid=row["sid"].as_str().ok_or_else(bad)?;
        if order==0||order>65535||!orders.insert(order)||sid.len()>256||sid.chars().any(char::is_control)
            ||rid>0&&(sid.trim().is_empty()||!owners.insert((rid,sid))) {return Err(bad());}n(row,"item_id")?;n(row,"item_num")?;
    }rows.sort_by_key(|row|row["order"].as_u64());Ok(value)
}
fn reward_confirmed(before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Value)->Result<Value> {
    let flag=if plan.phase==Phase::War {"result"}else{"flag"};
    if ack[flag]==0 {
        let mut expected=before.clone();expected.now=after.now;
        if expected!=*after||plan.phase==Phase::Voyage&&ack["order_list"].as_array().is_none_or(|r|!r.is_empty()) {return Err(bad());}
        return Ok(json!({"phase":plan.phase,"command":plan.command(),"done":0,"rejected":true,"partial":false,"goldSpent":0,"redGoldSpent":0,"diamondSpent":0,"buffItemsSpent":0,"before":before,"after":after,"grantsReplay":false}));
    }
    if ack[flag]!=1||before.quota!=after.quota {return Err(bad());}
    let (done,partial,claimed)=if plan.phase==Phase::War {
        let old=war(&before.war)?;let new=war(&after.war)?;let order=plan.order.ok_or_else(bad)?;
        if before.dispatch!=after.dispatch||old["end_time"]!=new["end_time"]||old["result"]!=new["result"] {return Err(bad());}
        let row=new["guild_war_box"].as_array().ok_or_else(bad)?.iter().find(|r|r["order"]==order).ok_or_else(bad)?;
        if row["rid"]!=before.role["rid"]||row["sid"]!=before.role["srv_id"]||n(row,"item_id")?==0||n(row,"item_num")?==0 {return Err(bad());}
        (1,false,vec![])
    }else{
        if before.war!=after.war {return Err(bad());}let old=crate::free_rewards::dispatch_claim_native::State::parse(before.dispatch.clone())?;
        let new=crate::free_rewards::dispatch_claim_native::State::parse(after.dispatch.clone())?;let mut claimed=BTreeSet::new();
        for row in ack["order_list"].as_array().ok_or_else(bad)? {let id=n(row,"order_id")?;if !claimed.insert(id)||!plan.orders.contains(&id) {return Err(bad());}}
        if claimed.is_empty()||old.without(&claimed)?!=new {return Err(bad());}(claimed.len()as u32,claimed.len()!=plan.orders.len(),claimed.into_iter().collect::<Vec<_>>())
    };
    for(key,value)in before.assets.as_object().ok_or_else(bad)? {if after.assets.get(key).and_then(Value::as_u64).ok_or_else(bad)?<value.as_u64().ok_or_else(bad)? {return Err(bad());}}
    if !reward_bag(&before.bag.evidence(),&after.bag.evidence())? {return Err(bad());}
    Ok(json!({"phase":plan.phase,"command":plan.command(),"done":done,"partial":partial,"claimedOrders":claimed,"claimSettled":true,"actualIncomeProven":false,
        "goldSpent":0,"redGoldSpent":0,"diamondSpent":0,"buffItemsSpent":0,"before":before,"after":after,"grantsReplay":false}))
}
fn reward_bag(before:&Value,after:&Value)->Result<bool> {
    if before["volume"]!=after["volume"]||before["open_times"]!=after["open_times"] {return Ok(false);}
    let current=after["item_list"].as_array().ok_or_else(bad)?;
    for old in before["item_list"].as_array().ok_or_else(bad)? {let Some(new)=current.iter().find(|r|r["id"]==old["id"])else{if n(old,"quantity")?==0 {continue;}return Ok(false);};
        let count=n(new,"quantity")?;if count<n(old,"quantity")? {return Ok(false);}let mut expected=old.clone();expected["quantity"]=json!(count);if &expected!=new {return Ok(false);}}
    Ok(true)
}
fn one_buff_item(before:&Value,after:&Value)->Result<bool> {
    if before["volume"]!=after["volume"]||before["open_times"]!=after["open_times"] {return Ok(false);}
    let items=|v:&Value|->Result<BTreeMap<u32,Value>> {v["item_list"].as_array().ok_or_else(bad)?.iter().map(|r|Ok((n(r,"id")?,r.clone()))).collect()};
    let old=items(before)?;let mut new=items(after)?;let mut decremented=BTreeSet::new();
    for (id,row) in old {
        if n(&row,"base_id")?!=10020 {if new.remove(&id).as_ref()!=Some(&row) {return Ok(false);}continue;}
        let quantity=n(&row,"quantity")?;let fresh=new.remove(&id);
        if fresh.as_ref()==Some(&row) {continue;}
        if quantity==0 {return Ok(false);}let mut expected=row.clone();expected["quantity"]=json!(quantity-1);
        if fresh.as_ref()!=Some(&expected)&&!(quantity==1&&fresh.is_none()) {return Ok(false);}decremented.insert(id);
    }
    Ok(new.is_empty()&&decremented.len()==1)
}

/// Raw delivery replay rejects transient extra debits, returns and unrelated
/// resource changes even when the final net amount happens to match the price.
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],floor:u64)->Result<Value> {
    let facts=confirmed(before,after,plan,native(codec,ack)?)?;
    let mut cursor=floor;let mut acks=0;let mut wallet=before.assets.clone();let mut debit=0u64;let mut item_debit=0u64;
    let labels:BTreeMap<String,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
    let map=|v:&Value|->Result<BTreeMap<u32,Value>> {v["item_list"].as_array().ok_or_else(bad)?.iter().map(|r|Ok((n(r,"id")?,r.clone()))).collect()};
    let mut bag=map(&before.bag.evidence())?;
    for packet in history {
        if cursor.checked_add(1)!=Some(packet.sequence) {return Err(bad());}cursor=packet.sequence;let value=native(codec,packet)?;
        if packet.command==plan.command() {acks+=1;if packet.sequence!=ack.sequence||packet.body!=ack.body {return Err(bad());}}
        let mut asset=|key:&str,next:&Value|->Result<()> {
            let old=wallet.get(key).and_then(Value::as_u64).ok_or_else(bad)?;let next=next.as_u64().ok_or_else(bad)?;
            if next!=old {
                if plan.reward() {if next<old {return Err(bad());}wallet[key]=json!(next);return Ok(());}
                if !["gold","red_gold"].contains(&key)||next>old {return Err(bad());}
                debit=debit.checked_add(old-next).ok_or_else(bad)?;if debit>u64::from(plan.cost) {return Err(bad());}
                wallet[key]=json!(next);
            }Ok(())
        };
        match packet.command {
            21300=>{crate::guildboss::validate_quota(value)?;if value!=&after.quota {return Err(bad());}},
            24220=>{if war(value)?!=after.war {return Err(bad());}},
            23800=>{if serde_json::to_value(crate::free_rewards::dispatch_claim_native::State::parse(value.clone())?).map_err(|_|bad())?!=after.dispatch {return Err(bad());}},
            24223=>{if plan.phase!=Phase::War||after.war["guild_war_box"].as_array().ok_or_else(bad)?.iter().all(|row|row!=value) {return Err(bad());}},
            23801=>return Err(bad()),
            10301=>{if value!=&after.role {return Err(bad());}},
            10302=>{for(key,next)in value.as_object().ok_or_else(bad)? {asset(key,next)?;}},
            10305=>{let mut seen=BTreeSet::new();for row in value["assets"].as_array().ok_or_else(bad)? {
                let label=n(row,"label")?;if !seen.insert(label) {return Err(bad());}let key=labels.get(&label.to_string()).ok_or_else(bad)?;asset(key,&row["val"])?;
            }},
            10510..=10512=>{
                let mut seen=BTreeSet::new();for update in value["item_list"].as_array().ok_or_else(bad)? {
                    if n(update,"storage")?!=1 {return Err(bad());}let id=n(update,"id")?;if !seen.insert(id) {return Err(bad());}
                    let old=bag.get(&id).cloned();
                    if plan.reward() {
                        if packet.command==10511 {return Err(bad());}let next=serde_json::to_value(crate::dispatch_execute::bag::update_instance(update).map_err(|_|bad())?).map_err(|_|bad())?;
                        if let Some(old)=&old {let mut expected=old.clone();if n(&next,"quantity")?<n(old,"quantity")? {return Err(bad());}expected["quantity"]=next["quantity"].clone();if expected!=next {return Err(bad());}}
                        else if packet.command!=10510||n(&next,"quantity")?==0 {return Err(bad());}
                        bag.insert(id,next);continue;
                    }
                    let old=old.ok_or_else(bad)?;
                    if packet.command==10511 {if update["pos"]!=old["pos"] {return Err(bad());}observe_item(&old,None,plan,&mut item_debit)?;bag.remove(&id);}
                    else {let parsed=crate::dispatch_execute::bag::update_instance(update).map_err(|_|bad())?;
                        let next=serde_json::to_value(parsed).map_err(|_|bad())?;observe_item(&old,Some(&next),plan,&mut item_debit)?;bag.insert(id,next);}
                }
            },
            _=>{},
        }
    }
    if acks!=1||wallet!=after.assets||debit!=facts["diamondSpent"].as_u64().ok_or_else(bad)? {return Err(bad());}
    let mut final_bag=map(&after.bag.evidence())?;
    if plan.reward() {if !reward_bag(&json!({"volume":before.bag.evidence()["volume"],"open_times":before.bag.evidence()["open_times"],"item_list":bag.values().collect::<Vec<_>>()}),&after.bag.evidence())? {return Err(bad());}return Ok(facts);}
    for(id,old)in bag {let next=final_bag.remove(&id);observe_item(&old,next.as_ref(),plan,&mut item_debit)?;}
    if !final_bag.is_empty()||item_debit!=facts["buffItemsSpent"].as_u64().ok_or_else(bad)? {return Err(bad());}
    Ok(facts)
}
fn observe_item(old:&Value,next:Option<&Value>,plan:&Plan,debit:&mut u64)->Result<()> {
    if next==Some(old) {return Ok(());}
    if !plan.item||n(old,"base_id")?!=10020 {return Err(bad());}
    let previous=n(old,"quantity")?;let count=next.map(|v|n(v,"quantity")).transpose()?.unwrap_or(0);
    if count>previous {return Err(bad());}let mut expected=old.clone();expected["quantity"]=json!(count);
    if next.is_some_and(|v|v!=&expected) {return Err(bad());}
    *debit=debit.checked_add(u64::from(previous-count)).ok_or_else(bad)?;if *debit>1 {return Err(bad());}Ok(())
}

#[cfg(test)]
#[path="guildbox_domain_tests.rs"]
mod tests;
