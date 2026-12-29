//! Closed helper accounting. Typed 10980 is an acknowledgement; resources and
//! native counters must independently close before any attempt is terminal.
use super::{Options,NativeReport};
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String {"小助手原始选项、原生次数或独立交付未确认".into()}
fn n(v:&Value,k:&str)->Result<u32> {v.get(k).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
fn rows<'a>(v:&'a Value,k:&str)->Result<&'a Vec<Value>> {v.get(k).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) use crate::usegift::{Read,outbound};
pub(crate) const READ_COMMANDS:[u16;12]=[1199,23606,11320,21300,13523,13518,13300,26500,13030,10500,10300,1199];
pub(crate) fn read_commands(options:&Options,role:&Value)->Result<Vec<u16>> {
    let level=n(role,"lev")?;let guild=n(role,"gid")?;let mut commands=vec![1199];
    if options.values[1..=3].iter().any(|v|*v>0) {commands.push(23606);}
    if options.values[4]>0&&level>=16 {commands.push(11320);}
    if options.values[5]>0&&guild>0 {commands.push(21300);}
    if options.values[6]>0&&guild>0 {commands.push(13523);}
    if (options.values[5]>0||options.values[6]>0)&&guild>0 {commands.push(13518);}
    if options.values[0]>0 {commands.push(13300);}
    if options.values[7]>0&&level>=50 {commands.push(26500);}
    if options.values[8..].iter().any(|v|*v>0)&&level>=15 {commands.push(13030);}
    commands.extend([10500,10300,1199]);Ok(commands)
}
const DUNGEON_TYPES:[u32;5]=[1,4,2,3,5];
#[path="helper_research.rs"]
mod research;
#[path="helper_donation_delivery.rs"]
mod donation_delivery;
fn native<'a>(codec:&Codec,p:&'a Packet)->Result<&'a Value> {
    let bundled=Codec::bundled().map_err(|_|bad())?;
    if codec.schema.recv.get(&p.command.to_string())!=bundled.schema.recv.get(&p.command.to_string()) {return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,p).map_err(|_|bad())
}
fn indexed(value:&Value,field:&str,key:&str)->Result<BTreeMap<u32,Value>> {
    let mut result=BTreeMap::new();
    for row in rows(value,field)? {if result.insert(n(row,key)?,row.clone()).is_some() {return Err(bad());}}
    Ok(result)
}
fn point(value:&Value)->Result<BTreeMap<u32,Value>> {
    let result=indexed(value,"list","id")?;
    if n(value,"camp_type")?>1||result.keys().copied().collect::<Vec<_>>()!=[1,2,3] {return Err(bad());}
    n(value,"ref_time")?;
    for (&id,row) in &result {
        let maximum=if id==1||n(value,"camp_type")?==0 {3}else{10};
        if n(row,"price")?!=[0,20,50][(id-1)as usize]||n(row,"gain")?==0||n(row,"max")?>maximum||n(row,"num")?>n(row,"max")? {return Err(bad());}
    }
    Ok(result)
}
fn dungeon_rules()->Result<Value> {
    let rules:Value=serde_json::from_str(include_str!("stonedun_rules.json")).map_err(|_|bad())?;
    if rules["schema"]!=1||rules["free"]!=2||rules["order"]!=json!([1,4,2,3,5,6]) {return Err(bad());}Ok(rules)
}
fn dungeon_attempts(kind:u32,vip:u32)->Result<Vec<u32>> {
    let rules=dungeon_rules()?;let attempts=rules["types"][kind.to_string()]["attempts"].as_object().ok_or_else(bad)?;
    let mut costs=Vec::new();
    for index in 1..=attempts.len() {
        let row=attempts.get(&index.to_string()).ok_or_else(bad)?;
        if n(row,"vip")?<=vip {costs.push(n(row,"cost")?);}else{break;}
    }Ok(costs)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) role:Value,pub(crate) assets:Value,pub(crate) bag:crate::usegift::Bag,
    point:Value,tower:Value,guildboss:Value,donation:Value,guild:Value,friend:Value,egg:Value,dungeons:Value,pub(crate) now:u32,
}
impl Snapshot {
    pub(crate) fn evidence(&self)->Value {json!(self)}
    pub(crate) fn balance(&self)->Result<u32> {n(&self.assets,"gold")?.checked_add(n(&self.assets,"red_gold")?).ok_or_else(bad)}
    pub(crate) fn plan(&self,options:&Options)->Result<Option<Plan>> {
        if !options.writes() {return Ok(None);}
        let mut cost=BTreeMap::<String,u32>::new();let mut add=|category:&str,amount:u32|->Result<()> {
            if amount>0 {let entry=cost.entry(category.into()).or_default();*entry=entry.checked_add(amount).ok_or_else(bad)?;}Ok(())
        };
        for (index,row) in if self.point.is_null(){BTreeMap::new()}else{point(&self.point)?} {if options.values[index as usize]!=0 {
            add("other",n(&row,"price")?.checked_mul(n(&row,"max")?-n(&row,"num")?).ok_or_else(bad)?)?;
        }}
        for (option,category,state,prices) in [
            (4usize,"tower",&self.tower,&[20u32,30,40][..]),
            (5usize,"guildboss",&self.guildboss,&[20u32,30,40,60][..]),
        ] {
            if options.values[option]==0||state.is_null() {continue;}
            let bought=n(state,"buy_count")? as usize;if bought>prices.len() {return Err(bad());}
            let needed=u32::from(options.values[option]).saturating_sub(n(state,"count")?) as usize;
            add(category,prices[bought..].iter().take(needed).try_fold(0u32,|sum,cost|sum.checked_add(*cost).ok_or_else(bad))?)?;
        }
        let used=if self.dungeons.is_null(){BTreeMap::new()}else{indexed(&self.dungeons,"list","type")?};let vip=n(&self.role,"vip_lev")?;
        for (index,kind) in DUNGEON_TYPES.into_iter().enumerate() {
            if options.values[index+8]==0 {continue;}
            if let Some(row)=used.get(&kind) {
                let costs=dungeon_attempts(kind,vip)?;let consumed=n(row,"day_num")? as usize;
                if consumed>costs.len() {return Err(bad());}
                add("other",costs[consumed..].iter().take(usize::from(options.values[index+8]))
                    .try_fold(0u32,|sum,cost|sum.checked_add(*cost).ok_or_else(bad))?)?;
            }
        }
        let total=cost.values().try_fold(0u32,|sum,v|sum.checked_add(*v).ok_or_else(bad))?;
        if total>self.balance()? {return Err("小助手保存选项的最大原生消费超过可用钻石".into());}
        Ok(Some(Plan {options:options.saved().clone(),body:options.request_body(),cost,total}))
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {options:Value,body:Value,pub(crate) cost:BTreeMap<String,u32>,pub(crate) total:u32}
impl Plan {
    pub(crate) fn values(&self)->Value {self.body.clone()}
    pub(crate) fn command(&self)->u16 {10980}
    pub(crate) fn allowed(&self,before:&Snapshot,options:&Options)->Result<()> {
        if before.plan(options)?.as_ref()!=Some(self) {return Err(bad());}Ok(())
    }
}

/// Selected query windows are original Actor writes, with contiguous input,
/// exact signed index continuity, an independently requested bag, and full tail.
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,options:&Options,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)> {
    let native_role=packets.iter().rev().find(|packet|packet.command==10301).and_then(|p|p.data.as_ref()).ok_or_else(bad)?;
    let commands=read_commands(options,native_role)?;
    if reads.len()!=commands.len()||packets.is_empty()||packets.len()>8192 {return Err(bad());}
    let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let mut bytes=0usize;
    for packet in packets {
        if cursor.checked_add(1)!=Some(packet.sequence) {return Err(bad());}cursor=packet.sequence;
        bytes=bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(bad)?;native(codec,packet)?;
    }
    cursor=packets[0].sequence-1;let mut index:Option<u32>=None;let mut time=0u32;let mut selected=BTreeMap::new();let mut bag=Vec::new();
    for (read,command) in reads.iter().zip(commands) {
        if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())? {return Err(bad());}
        if let Some((next,at))=outbound(codec,command,&read.wire,&read.body)? {
            if index.is_some_and(|old|old.checked_add(1)!=Some(next))||time>0&&(at<time||u64::from(at)>=u64::from(time)+9) {return Err(bad());}index=Some(next);
        }
        let window=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).collect::<Vec<_>>();
        if window.last().is_none_or(|p|p.sequence!=read.through) {return Err(bad());}
        let expected=if command==10300 {vec![10301,10302]}else if command==10500 {vec![10500]}else{vec![command]};
        for code in expected {
            let matches=window.iter().filter(|p|p.command==code).collect::<Vec<_>>();
            if matches.len()!=1 {return Err(bad());}selected.insert(code,(**matches[0]).clone());
        }
        if command==10500 {bag=window.iter().filter(|p|matches!(p.command,10500|10504)).map(|p|(**p).clone()).collect();}
        for packet in &window {
            if READ_COMMANDS.contains(&packet.command)||matches!(packet.command,10301|10302|10504) {
                if !match command {10300=>matches!(packet.command,10301|10302),10500=>matches!(packet.command,10500|10504),_=>packet.command==command} {return Err(bad());}
            }
            if packet.command==10980 {return Err(bad());}
        }
        if command==1199 {
            let next=n(selected[&1199].data.as_ref().ok_or_else(bad)?,"time")?;
            if next==0||next<time||time>0&&crate::spending::server_day(i64::from(next)).ok()!=crate::spending::server_day(i64::from(time)).ok() {return Err(bad());}time=next;
        }
        cursor=read.through;
    }
    if cursor!=packets.last().ok_or_else(bad)?.sequence {return Err(bad());}
    let val=|command|selected.get(&command).and_then(|p|p.data.clone()).ok_or_else(bad);
    let native_role=val(10301)?;if n(&native_role,"rid")?!=role.rid||native_role["srv_id"]!=role.server_id||native_role["name"]!=role.name {return Err(bad());}
    let bag_anchor=selected[&10500].sequence;let asset_anchor=selected[&10302].sequence;
    if packets.iter().any(|p|matches!(p.command,10510..=10512)&&p.sequence>bag_anchor||p.command==10305&&p.sequence>asset_anchor) {return Err(bad());}
    let assets=val(10302)?;if !crate::login::gateway::valid_assets(&assets) {return Err(bad());}
    let optional=|command|selected.get(&command).and_then(|p|p.data.clone()).unwrap_or(Value::Null);
    let snapshot=Snapshot {role:native_role,assets,bag:crate::usegift::Bag::observe(codec,&bag)?,point:optional(23606),tower:optional(11320),guildboss:optional(21300),donation:optional(13523),guild:optional(13518),friend:optional(13300),egg:optional(26500),dungeons:optional(13030),now:time};
    if !snapshot.point.is_null(){point(&snapshot.point)?;}if !snapshot.guildboss.is_null(){crate::guildboss::validate_quota(&snapshot.guildboss)?;}
    if let Some(packet)=selected.get(&13030){crate::stonedun::StonedunState::from_packet(codec,packet,&crate::stonedun::StonedunRules::bundled().map_err(|_|bad())?,None).map_err(|_|bad())?;}
    for (value,field,key) in [(&snapshot.donation,"donate_list","type"),(&snapshot.egg,"sprite_hatchs","id")] {if !value.is_null(){indexed(value,field,key)?;}}
    let empty=Vec::new();let mut friends=BTreeSet::new();for row in if snapshot.friend.is_null(){&empty}else{rows(&snapshot.friend,"friend_list")?} {
        if !friends.insert((n(row,"rid")?,row["srv_id"].as_str().ok_or_else(bad)?)) {return Err(bad());}
    }
    if !snapshot.guild.is_null()&&(n(&snapshot.guild,"gid")?!=n(&snapshot.role,"gid")?||snapshot.guild["gsrv_id"]!=snapshot.role["gsrv_id"]) {return Err(bad());}
    Ok((snapshot,time))
}

fn add(map:&mut BTreeMap<u32,u64>,bid:u32,num:u64)->Result<()> {
    let entry=map.entry(bid).or_default();*entry=entry.checked_add(num).ok_or_else(bad)?;Ok(())
}
fn item_map(bag:&crate::usegift::Bag)->Result<BTreeMap<u32,Value>> {indexed(&bag.evidence(),"item_list","id")}
fn totals(bag:&BTreeMap<u32,Value>)->Result<BTreeMap<u32,u64>> {
    let mut result=BTreeMap::new();for item in bag.values() {add(&mut result,n(item,"base_id")?,u64::from(n(item,"quantity")?))?;}result.retain(|_,num|*num>0);Ok(result)
}
fn bag_debits(old:&BTreeMap<u32,Value>,new:&BTreeMap<u32,Value>,options:&Options,debits:&mut BTreeMap<u32,u64>)->Result<()> {
    for (id,row) in old {
        let previous=n(row,"quantity")?;let next=new.get(id).map(|row|n(row,"quantity")).transpose()?.unwrap_or(0);
        if next<previous {let bid=n(row,"base_id")?;if options.values[7]==0||![10601,10602,10603].contains(&bid) {return Err(bad());}add(debits,bid,u64::from(previous-next))?;}
    }Ok(())
}
fn point_delta(before:&Snapshot,after:&Snapshot,options:&Options,report:&NativeReport)->Result<u32> {
    if before.point.is_null() {return if after.point.is_null()&&report.categories()[1].items.is_empty(){Ok(0)}else{Err(bad())};}
    if before.point["ref_time"]!=after.point["ref_time"]||before.point["camp_type"]!=after.point["camp_type"] {return Err(bad());}
    let old=point(&before.point)?;let new=point(&after.point)?;let mut coin=0u64;let mut diamonds=0u32;
    for id in 1..=3u32 {
        let a=&old[&id];let b=&new[&id];let delta=n(b,"num")?.checked_sub(n(a,"num")?).ok_or_else(bad)?;
        if options.values[id as usize]==0&&delta!=0||delta>n(a,"max")?-n(a,"num")? {return Err(bad());}
        let mut expected=a.clone();expected["num"]=b["num"].clone();if &expected!=b {return Err(bad());}
        coin=coin.checked_add(u64::from(delta)*u64::from(n(a,"gain")?)).ok_or_else(bad)?;
        diamonds=diamonds.checked_add(delta.checked_mul(n(a,"price")?).ok_or_else(bad)?).ok_or_else(bad)?;
    }
    let mut actual=BTreeMap::new();for stack in &report.categories()[1].items {add(&mut actual,stack.bid,u64::from(stack.amount))?;}
    let expected=if coin==0 {BTreeMap::new()}else{BTreeMap::from([(1,coin)])};if actual!=expected {return Err(bad());}Ok(diamonds)
}
fn sweep_delta(old:&Value,new:&Value,selected:u8,prices:&[u32])->Result<u32> {
    if old.is_null(){return if new.is_null(){Ok(0)}else{Err(bad())};}
    let previous=n(old,"buy_count")?;let next=n(new,"buy_count")?;if next<previous||next as usize>prices.len() {return Err(bad());}
    let used=n(old,"count")?.checked_add(next-previous).and_then(|count|count.checked_sub(n(new,"count").ok()?)).ok_or_else(bad)?;
    if used>u32::from(selected)||selected==0&&(old!=new) {return Err(bad());}
    prices[previous as usize..next as usize].iter().try_fold(0u32,|sum,cost|sum.checked_add(*cost).ok_or_else(bad))
}
fn friend_delta(before:&Value,after:&Value,options:&Options,report:&NativeReport)->Result<()> {
    if before.is_null() {return if after.is_null()&&report.categories()[0].items.is_empty(){Ok(())}else{Err(bad())};}
    let collect=|value:&Value|->Result<BTreeMap<(u32,String),Value>> {
        let mut result=BTreeMap::new();for row in rows(value,"friend_list")? {
            let key=(n(row,"rid")?,row["srv_id"].as_str().ok_or_else(bad)?.to_owned());
            if key.0==0||key.1.is_empty()||n(row,"is_present")?>2||n(row,"is_draw")?>2||result.insert(key,row.clone()).is_some(){return Err(bad());}
        }Ok(result)
    };
    let old=collect(before)?;let new=collect(after)?;if old.keys().ne(new.keys())||before["draw_all"]!=after["draw_all"] {return Err(bad());}
    let mut gifts=0u32;let mut draws=0u32;
    for (key,a) in old {
        let b=&new[&key];let present=(n(&a,"is_present")?,n(b,"is_present")?);let draw=(n(&a,"is_draw")?,n(b,"is_draw")?);
        if present.0!=present.1 {if options.values[0]==0||present!=(0,1) {return Err(bad());}gifts+=1;}
        if draw.0!=draw.1 {if options.values[0]==0||draw.0!=1||!matches!(draw.1,0|2) {return Err(bad());}draws+=1;}
    }
    if n(before,"present_count")?.checked_sub(gifts)!=Some(n(after,"present_count")?)
        ||n(before,"draw_count")?.checked_sub(draws)!=Some(n(after,"draw_count")?)
        ||!report.categories()[0].items.is_empty()&&gifts+draws==0 {return Err(bad());}Ok(())
}
/// The type-1 donation contract owns both fixed rewards. An incomplete ACK
/// cannot redefine that expectation or turn an already debited donation idle.
fn donation_expected(count:u32)->Result<(u32,BTreeMap<u32,u64>)> {
    crate::donation::Rules::bundled().map_err(|_|bad())?;
    let rules:Value=serde_json::from_str(include_str!("../../../data/economic-rules.json")).map_err(|_|bad())?;
    let types=rows(&rules["donation"],"types")?;
    let selected=types.iter().filter(|row|row["id"]==1).collect::<Vec<_>>();
    if selected.len()!=1||rules["donation"]["supportedType"]!=1||rules["donation"]["maximumDonationsPerDay"]!=1||count>1 {return Err(bad());}
    let row=selected[0];
    if row["costs"]!=json!([{"id":1,"amount":20000}])||row["rewards"]!=json!([{"id":10,"amount":100},{"id":16,"amount":50}]) {return Err(bad());}
    let mut expected=BTreeMap::new();if count>0 {for reward in rows(row,"rewards")? {add(&mut expected,n(reward,"id")?,u64::from(n(reward,"amount")?)*u64::from(count))?;}}
    Ok((count.checked_mul(n(&row["costs"][0],"amount")?).ok_or_else(bad)?,expected))
}
/// Replay every delta since the original attempt. Gross debit is accumulated
/// across pushes and full replies, so a later refund cannot erase overspending.
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],floor:u64)->Result<Value> {
    let options=Options::parse(Some(&plan.options))?;plan.allowed(before,&options)?;
    if ack.command!=10980||ack.sequence<=floor||after.now<before.now||crate::spending::server_day(i64::from(after.now)).ok()!=crate::spending::server_day(i64::from(before.now)).ok() {return Err(bad());}
    for key in ["rid","srv_id","name","gid","gsrv_id","vip_lev"] {if before.role[key]!=after.role[key] {return Err(bad());}}
    if before.tower["max_tower"]!=after.tower["max_tower"]||before.tower["award_list"]!=after.tower["award_list"] {return Err(bad());}
    let report=NativeReport::validate(native(codec,ack)?,&options)?;
    for (index,state) in [(1,&before.point),(2,&before.tower),(3,&before.guildboss),(4,&before.donation),(5,&before.egg)] {
        if state.is_null()&&!report.categories()[index].items.is_empty(){return Err(bad());}
    }
    if before.dungeons.is_null()&&report.categories()[6..].iter().any(|row|!row.items.is_empty()){return Err(bad());}
    friend_delta(&before.friend,&after.friend,&options,&report)?;
    let mut costs=BTreeMap::<String,u32>::new();let mut add_cost=|key:&str,n:u32|->Result<()> {if n>0 {let value=costs.entry(key.into()).or_default();*value=value.checked_add(n).ok_or_else(bad)?;}Ok(())};
    add_cost("other",point_delta(before,after,&options,&report)?)?;
    add_cost("tower",sweep_delta(&before.tower,&after.tower,options.values[4],&[20,30,40])?)?;
    add_cost("guildboss",sweep_delta(&before.guildboss,&after.guildboss,options.values[5],&[20,30,40,60])?)?;
    let old=if before.dungeons.is_null(){BTreeMap::new()}else{indexed(&before.dungeons,"list","type")?};let new=if after.dungeons.is_null(){BTreeMap::new()}else{indexed(&after.dungeons,"list","type")?};
    if old.keys().ne(new.keys())||before.dungeons["pass_list"]!=after.dungeons["pass_list"] {return Err(bad());}
    for (&kind,row) in &old {
        let a=n(row,"day_num")? as usize;let b=n(&new[&kind],"day_num")? as usize;
        let selected=DUNGEON_TYPES.iter().position(|k|*k==kind).map(|index|options.values[index+8]).unwrap_or(0);
        let attempts=dungeon_attempts(kind,n(&before.role,"vip_lev")?)?;
        if b<a||b>attempts.len()||b-a>usize::from(selected) {return Err(bad());}
        add_cost("other",attempts[a..b].iter().try_fold(0u32,|sum,cost|sum.checked_add(*cost).ok_or_else(bad))?)?;
    }
    if costs.iter().any(|(key,cost)|plan.cost.get(key).copied().unwrap_or(0)<*cost) {return Err(bad());}
    let old_donate=if before.donation.is_null(){BTreeMap::new()}else{indexed(&before.donation,"donate_list","type")?};let new_donate=if after.donation.is_null(){BTreeMap::new()}else{indexed(&after.donation,"donate_list","type")?};
    let count=|map:&BTreeMap<u32,Value>,id|map.get(&id).map_or(Ok(0),|row|n(row,"num"));
    let donations=count(&new_donate,1)?.checked_sub(count(&old_donate,1)?).ok_or_else(bad)?;
    if donations>u32::from(options.values[6])||[2,3].iter().any(|id|old_donate.get(id)!=new_donate.get(id)) {return Err(bad());}
    let (coin_cost,donation_rewards)=donation_expected(donations)?;
    let mut awards=BTreeMap::new();for row in report.categories() {for stack in &row.items {add(&mut awards,stack.bid,u64::from(stack.amount))?;}}
    let donation_delivery=donation_delivery::observe(before,after,&report,&donation_rewards,&awards,donations)?;
    let unresolved_donation=donation_delivery.unresolved;
    let delivered_awards=&donation_delivery.replay_awards;
    let labels:BTreeMap<String,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
    let mut wallet_awards=BTreeMap::<String,u64>::new();let mut bag_awards=BTreeMap::new();
    for (bid,amount) in delivered_awards {
        if let Some(key)=labels.get(&bid.to_string()).filter(|key|before.assets.get(*key).is_some()) {let entry=wallet_awards.entry(key.clone()).or_default();*entry=entry.checked_add(*amount).ok_or_else(bad)?;}
        else if *bid==16 {if u64::from(n(&after.guild,"exp")?.checked_sub(n(&before.guild,"exp")?).ok_or_else(bad)?)!=*amount {return Err(bad());}}
        else {bag_awards.insert(*bid,*amount);}
    }
    let expected_diamonds=costs.values().try_fold(0u64,|sum,cost|sum.checked_add(u64::from(*cost)).ok_or_else(bad))?;
    let mut wallet=before.assets.clone();let mut guild_exp=if before.guild.is_null(){None}else{Some(n(&before.guild,"exp")?)};let mut guild_credit=0u64;
    let expected_guild_exp=delivered_awards.get(&16).copied().unwrap_or(0);
    let mut bag=item_map(&before.bag)?;let mut bag_window=None;let mut item_debits=BTreeMap::<u32,u64>::new();let mut gross_diamonds=0u64;let mut gross_coin=0u64;let mut credit=BTreeMap::<String,u64>::new();let mut acknowledgements=0;let mut cursor=floor;
    for packet in history {
        if cursor.checked_add(1)!=Some(packet.sequence) {return Err(bad());}cursor=packet.sequence;let value=native(codec,packet)?;
        if !matches!(packet.command,10500|10504) {if let Some(old)=bag_window.take(){bag_debits(&old,&bag,&options,&mut item_debits)?;}}
        if packet.command==10980 {acknowledgements+=1;if packet.sequence!=ack.sequence||packet.body!=ack.body {return Err(bad());}}
        let mut asset=|key:&str,next:&Value|->Result<()> {
            let old=u64::from(n(&wallet,key)?);let next=next.as_u64().filter(|n|*n<=u32::MAX.into()).ok_or_else(bad)?;
            if next<old {match key {"gold"|"red_gold"=>gross_diamonds=gross_diamonds.checked_add(old-next).ok_or_else(bad)?,"coin"=>gross_coin=gross_coin.checked_add(old-next).ok_or_else(bad)?,_=>return Err(bad())}}
            else if next>old {let got=credit.entry(key.into()).or_default();*got=got.checked_add(next-old).ok_or_else(bad)?;}
            if gross_diamonds>expected_diamonds||gross_coin>u64::from(coin_cost) {return Err(bad());}wallet[key]=json!(next);Ok(())
        };
        match packet.command {
            13518=>{
                if value["gid"]!=before.guild["gid"]||value["gsrv_id"]!=before.guild["gsrv_id"] {return Err(bad());}
                let next=n(value,"exp")?;let old=guild_exp.ok_or_else(bad)?;
                guild_credit=guild_credit.checked_add(u64::from(next.checked_sub(old).ok_or_else(bad)?)).ok_or_else(bad)?;
                if guild_credit>expected_guild_exp {return Err(bad());}guild_exp=Some(next);
            },
            10302=>for(key,next)in value.as_object().ok_or_else(bad)? {asset(key,next)?;},
            10305=>{let mut seen=BTreeSet::new();for row in rows(value,"assets")? {let label=n(row,"label")?;if !seen.insert(label) {return Err(bad());}asset(labels.get(&label.to_string()).ok_or_else(bad)?,&row["val"])?;}},
            10500=>{
                if bag_window.is_some(){return Err(bad());}bag_window=Some(bag.clone());bag=indexed(value,"item_list","id")?;
            },
            10504=>{for row in rows(value,"item_list")? {let id=n(row,"id")?;if bag.get(&id).is_some_and(|old|old!=row) {return Err(bad());}bag.insert(id,row.clone());}},
            10510..=10512=>{
                let mut seen=BTreeSet::new();for row in rows(value,"item_list")? {
                    if n(row,"storage")?!=1 {return Err(bad());}let id=n(row,"id")?;if !seen.insert(id) {return Err(bad());}
                    if packet.command==10511 {let old=bag.get(&id).ok_or_else(bad)?;if row["pos"]!=old["pos"] {return Err(bad());}let bid=n(old,"base_id")?;
                        if options.values[7]==0||![10601,10602,10603].contains(&bid) {return Err(bad());}add(&mut item_debits,bid,u64::from(n(old,"quantity")?))?;bag.remove(&id);}
                    else {let next=serde_json::to_value(crate::dispatch_execute::bag::update_instance(row).map_err(|_|bad())?).map_err(|_|bad())?;
                        if let Some(old)=bag.get(&id) {let previous=n(old,"quantity")?;let new=n(&next,"quantity")?;
                            if new<previous {let bid=n(old,"base_id")?;if options.values[7]==0||![10601,10602,10603].contains(&bid) {return Err(bad());}add(&mut item_debits,bid,u64::from(previous-new))?;}
                        }bag.insert(id,next);}
                }
            },
            _=>{},
        }
    }
    if let Some(old)=bag_window.take(){bag_debits(&old,&bag,&options,&mut item_debits)?;}
    if acknowledgements!=1||gross_diamonds>expected_diamonds||gross_coin>u64::from(coin_cost)||wallet!=after.assets {return Err(bad());}
    if guild_exp.is_some_and(|observed|after.guild["exp"].as_u64()!=Some(u64::from(observed)))
        ||guild_credit!=expected_guild_exp {return Err(bad());}
    // A complete wallet may combine costs and gains without an intermediate
    // push. Native counters establish the debit; every observed gross movement
    // still stays inside those independently derived costs and reward amounts.
    for (key,value) in before.assets.as_object().ok_or_else(bad)? {
        if matches!(key.as_str(),"gold"|"red_gold") {continue;}
        let previous=value.as_u64().ok_or_else(bad)?;let award=wallet_awards.get(key).copied().unwrap_or(0);
        let expected=previous.checked_add(award).and_then(|v|v.checked_sub(if key=="coin" {u64::from(coin_cost)}else{0})).ok_or_else(bad)?;
        if after.assets[key].as_u64()!=Some(expected) {return Err(bad());}
    }
    let diamond_awards=wallet_awards.get("gold").copied().unwrap_or(0).checked_add(wallet_awards.get("red_gold").copied().unwrap_or(0)).ok_or_else(bad)?;
    if u64::from(after.balance()?)!=u64::from(before.balance()?).checked_add(diamond_awards).and_then(|v|v.checked_sub(expected_diamonds)).ok_or_else(bad)?
        ||credit.iter().any(|(key,amount)|*amount>wallet_awards.get(key).copied().unwrap_or(0)) {return Err(bad());}
    let research=research::observe(before,after,&options,&report)?;
    let egg_spent=research.spent;
    if item_debits!=egg_spent {return Err(bad());}
    let old_bag=item_map(&before.bag)?;let new_bag=item_map(&after.bag)?;let mut expected=totals(&old_bag)?;
    for (bid,amount) in &bag_awards {add(&mut expected,*bid,*amount)?;}
    for (bid,amount) in &egg_spent {let value=expected.get_mut(bid).ok_or_else(bad)?;*value=value.checked_sub(*amount).ok_or_else(bad)?;}
    expected.retain(|_,n|*n>0);if expected!=totals(&new_bag)? {return Err(bad());}
    let affected=bag_awards.keys().chain(egg_spent.keys()).copied().collect::<BTreeSet<_>>();
    let unchanged=|map:&BTreeMap<u32,Value>|map.iter().filter(|(_,row)|!affected.contains(&n(row,"base_id").unwrap_or(0))&&n(row,"quantity").unwrap_or(0)>0).map(|(id,row)|(*id,row.clone())).collect::<BTreeMap<_,_>>();
    if unchanged(&old_bag)!=unchanged(&new_bag)||before.bag.evidence()["volume"]!=after.bag.evidence()["volume"]||before.bag.evidence()["open_times"]!=after.bag.evidence()["open_times"] {return Err(bad());}
    // Every observed instance must agree with the complete final bag, including
    // pushes after the selected 10302. Never truncate history at a wallet frame.
    if totals(&bag)?!=totals(&new_bag)? {return Err(bad());}
    let confirmed_categories=report.categories().iter().enumerate().filter(|(index,row)|row.productive()&&(!unresolved_donation||*index!=4)).map(|(index,_)|index).collect::<Vec<_>>();
    Ok(json!({"categories":report.evidence()["categories"],"productiveCategories":confirmed_categories.len(),"confirmedCategories":confirmed_categories,
        "failedCategories":report.failed_categories().map(|row|row.name).collect::<Vec<_>>(),"diamondSpent":expected_diamonds,
        "costByCategory":costs,"coinSpent":coin_cost,"fixedDonationRewards":donation_rewards,"awards":awards,"eggsStarted":egg_spent,
        "actualDonationRewards":donation_delivery.actual,"actualDeliveredAwards":delivered_awards,
        "researchClaimed":research.claimed,"researchNaturallyMatured":research.matured,
        "researchStarted":research.started,
        "partial":unresolved_donation,"unresolvedCategories":if unresolved_donation{vec![4]}else{vec![]},
        "before":before,"after":after,"grantsReplay":false}))
}
