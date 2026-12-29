//! Actual registered Element owner: challenge, sweep, optional count purchase.
//! Values and packets are observations; only the original transport Actor mints a sender.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
pub(crate) use crate::login::service::element_service::DailyElementFacts;
type Result<T>=std::result::Result<T,String>;
fn bad()->String {"陣營秘境原生状态、规则或交付证据无效".into()}
fn n(v:&Value,k:&str)->Result<u32> {v.get(k).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)}
fn array<'a>(v:&'a Value,k:&str)->Result<&'a Vec<Value>> {v.get(k).and_then(Value::as_array).ok_or_else(bad)}
fn exact_native<'a>(codec:&Codec,p:&'a Packet)->Result<&'a Value> {
    let bundled=Codec::bundled().map_err(|_|bad())?;
    if codec.schema.recv.get(&p.command.to_string())!=bundled.schema.recv.get(&p.command.to_string()) {return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,p).map_err(|_|bad())
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {saved:Value,derived:Option<Value>,pub(crate) dry:bool,pub(crate) challenge:bool,
    pub(crate) sweep:bool,pub(crate) buy_count:bool,pub(crate) skip:bool,pub(crate) max_fight:u32,
    pub(crate) max_sweep:u32,pub(crate) max_challenge:u32,pub(crate) temple:u32,pub(crate) buy_limit:u32}
impl Options {
    pub(crate) fn parse(saved:Option<&Value>)->Result<Self> {Self::replay(saved.unwrap_or(&Value::Null),None)}
    pub(crate) fn replay(saved:&Value,derived:Option<&Value>)->Result<Self> {
        let empty=serde_json::Map::new();let original=if saved.is_null(){&empty}else{saved.as_object().ok_or_else(bad)?};
        let mut effective=original.clone();
        if let Some(value)=derived {
            let target=value.as_object().ok_or_else(bad)?;
            let rules=Rules::bundled()?;
            for (key,value) in rules.value["dailyOverlay"].as_object().ok_or_else(bad)? {
                if target.get(key)!=Some(value){return Err(bad());}effective.insert(key.clone(),value.clone());
            }
            // Hidden settings, skip_animation, false, zero, empty lists and unknown fields remain original.
            if &effective!=target {return Err(bad());}
        }
        let flag=|k:&str,d:bool|effective.get(k).map_or(Ok(d),|v|v.as_bool().ok_or_else(bad));
        let count=|k:&str,d:u32,m:u32|effective.get(k).map_or(Ok(d),|v|v.as_u64().and_then(|x|u32::try_from(x).ok()).filter(|x|*x<=m).ok_or_else(bad));
        Ok(Self {saved:saved.clone(),derived:derived.cloned(),dry:flag("dry_run",false)?,challenge:flag("challenge",true)?,
            sweep:flag("sweep",false)?,buy_count:flag("buy_count",false)?,skip:flag("skip_animation",true)?,
            max_fight:count("max_fight",10,20)?,max_sweep:count("max_sweep",10,20)?,max_challenge:count("max_challenge",5,5)?,
            temple:count("temple",0,5)?,buy_limit:count("buy_limit",0,8)?})
    }
    pub(crate) fn complete_daily(saved:&Value)->Result<Self>{
        let mut derived=if saved.is_null(){json!({})}else{saved.clone()};
        if !derived.is_object(){return Err(bad());}
        for(key,value)in Rules::bundled()?.value["dailyOverlay"].as_object().ok_or_else(bad)?{derived[key]=value.clone();}
        Self::replay(saved,Some(&derived))
    }
    pub(crate) fn writes(&self)->bool {!self.dry&&self.max_challenge>0&&((self.challenge&&self.max_fight>0)||(self.sweep&&self.max_sweep>0))}
    pub(crate) fn saved(&self)->&Value {&self.saved}
    pub(crate) fn derived(&self)->Option<&Value> {self.derived.as_ref()}
}
#[derive(Clone)]
pub(crate) struct Rules {value:std::sync::Arc<Value>}
impl Rules {
    pub(crate) fn bundled()->Result<Self> {
        static RULES:std::sync::OnceLock<Result<Rules>>=std::sync::OnceLock::new();
        RULES.get_or_init(||{let raw=crate::embedded_json::gunzip_bytes(include_bytes!("../../../data/gz/element-native-rules.json.gz")).map_err(|_|bad())?;Self::parse(serde_json::from_slice(&raw).map_err(|_|bad())?)}).clone()
    }
    fn parse(value:Value)->Result<Self> {
        if value["schema"]!=1||value["joinLevel"]!=90||value["combatType"]!=25
            ||value["temples"].as_object().is_none_or(|v|v.len()!=5)||value["groups"].as_object().is_none_or(|v|v.len()!=20)
            ||value["formation6"].as_object().is_none_or(|v|v.len()!=6)||value["partnerCamp"].as_object().is_none_or(|v|v.is_empty()) {return Err(bad());}
        for t in 1..=5 {let row=&value["temples"][t.to_string()];if n(row,"type")?!=t||array(row,"group")?.len()!=4||array(row,"open_day")?.is_empty(){return Err(bad());}}
        for (group,rows) in value["groups"].as_object().ok_or_else(bad)? {let group:u32=group.parse().map_err(|_|bad())?;
            if rows.as_object().is_none_or(|v|v.len()!=12){return Err(bad());}
            for i in 1..=12 {let row=&rows[i.to_string()];if n(row,"group")?!=group||n(row,"id")?!=i {return Err(bad());}
                limits(row)?;for key in ["first_reward","auto_reward"] {rewards(row.get(key).ok_or_else(bad)?)?;}}
        }for(key,camp)in value["partnerCamp"].as_object().ok_or_else(bad)?{if key.parse::<u32>().ok().is_none_or(|n|n==0)||camp.as_u64().is_none_or(|n|!(1..=5).contains(&n)){return Err(bad());}}Ok(Self {value:std::sync::Arc::new(value)})
    }
    fn stage(&self,group:u32,stage:u32)->Result<&Value> {let v=&self.value["groups"][group.to_string()][stage.to_string()];if v.is_null(){Err(bad())}else{Ok(v)}}
    fn camp(&self,bid:u32)->Result<u32> {if bid==0{return Err(bad());}let value=&self.value["partnerCamp"][bid.to_string()];if value.is_null(){return Ok(0);}value.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|(1..=5).contains(n)).ok_or_else(bad)}
    fn formation(&self,id:u32)->Option<&Value> {let v=&self.value["formation6"][id.to_string()];(!v.is_null()).then_some(v)}
}
fn limits(v:&Value)->Result<Vec<(u32,u32)>> {
    let mut seen=BTreeSet::new();let mut total=0u32;let mut out=Vec::new();
    for row in array(v,"limit")? {let row=row.as_array().ok_or_else(bad)?;if row.len()!=2{return Err(bad());}
        let c=row[0].as_u64().filter(|c|(1..=5).contains(c)).ok_or_else(bad)? as u32;
        let count=row[1].as_u64().filter(|c|(1..=6).contains(c)).ok_or_else(bad)? as u32;
        if !seen.insert(c){return Err(bad());}total+=count;out.push((c,count));}
    if total>6{return Err(bad());}Ok(out)
}
fn rewards(v:&Value)->Result<BTreeMap<u32,u64>> {
    let mut out=BTreeMap::new();for row in v.as_array().ok_or_else(bad)? {let row=row.as_array().ok_or_else(bad)?;
        if row.len()!=2{return Err(bad());}let bid=row[0].as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).ok_or_else(bad)?;
        let qty=row[1].as_u64().filter(|n|*n>0).ok_or_else(bad)?;if out.insert(bid,qty).is_some(){return Err(bad());}}
    if out.is_empty(){return Err(bad());}Ok(out)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hero {pub(crate) id:u32,pub(crate) bid:u32,pub(crate) power:u32,pub(crate) star:u32,pub(crate) lev:u32,pub(crate) camp:u32}
#[cfg(test)]
pub(crate) fn select_team(heroes:&[Hero],requirements:&[(u32,u32)])->Result<Vec<Hero>> {
    select_available_team(heroes,requirements,None)
}
fn select_available_team(heroes:&[Hero],requirements:&[(u32,u32)],roster:Option<&BTreeMap<u32,Value>>)->Result<Vec<Hero>> {
    let mut blocked=BTreeMap::new();
    if let Some(roster)=roster {
        for hero in heroes {
            let other=n(roster.get(&hero.id).ok_or_else(bad)?,"sp_bind")?;
            if other!=0 && roster.get(&other).is_some_and(|v|v["sp_bind"]==hero.id) {
                blocked.insert(hero.id,other);
            }
        }
    }
    let available=|id:&u32,ids:&BTreeSet<u32>| !ids.contains(id) && !blocked.get(id).is_some_and(|other|ids.contains(other));
    let mut ordered=heroes.to_vec();ordered.sort_by_key(|h|(std::cmp::Reverse(h.power),std::cmp::Reverse(h.star),std::cmp::Reverse(h.lev)));
    let mut ids=BTreeSet::new();let mut bids=BTreeSet::new();let mut selected=Vec::new();let mut seen=BTreeSet::new();let mut required=0;
    for (camp,count) in requirements {if !(1..=5).contains(camp)||*count==0||!seen.insert(*camp){return Err(bad());}required+=count;
        let mut got=0;for hero in &ordered {if hero.camp==*camp&&hero.power>0&&!bids.contains(&hero.bid)&&available(&hero.id,&ids){
            selected.push(hero.clone());bids.insert(hero.bid);ids.insert(hero.id);got+=1;if got==*count{break;}}}
        if got!=*count{return Err("指定阵营的不同种类伙伴不足，未发挑战".into());}}
    if required>6{return Err(bad());}
    for hero in ordered {if selected.len()==6{break;}if hero.power>0&&!bids.contains(&hero.bid)&&available(&hero.id,&ids){bids.insert(hero.bid);ids.insert(hero.id);selected.push(hero);}}
    if selected.len()!=6{return Err("陣營秘境无法补满六人队，未发挑战".into());}Ok(selected)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag {volume:u32,open_times:u32,items:BTreeMap<u32,Value>}
impl Bag {
    fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self> {
        let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();
        for packet in packets {let value=exact_native(codec,packet)?;
            if packet.command==command {if header.is_some(){return Err(bad());}header=Some((n(value,"volume")?,n(value,"open_times")?));}
            else if !matches!((command,packet.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(packet.body.to_vec()){return Err(bad());}
            let mut ids=BTreeSet::new();for row in array(value,"item_list")? {let id=n(row,"id")?;if id==0||n(row,"base_id")?==0||!ids.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}
                n(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}}
        let (volume,open_times)=header.ok_or_else(bad)?;Ok(Self {volume,open_times,items})
    }
    fn totals(&self)->Result<BTreeMap<u32,u64>> {let mut out=BTreeMap::<u32,u64>::new();for row in self.items.values(){let total=out.entry(n(row,"base_id")?).or_default();*total=total.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(bad)?;}out.retain(|_,n|*n>0);Ok(out)}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {pub(crate) element:Value,pub(crate) assets:Value,pub(crate) role:Value,
    bags:BTreeMap<u16,Bag>,heroes:Vec<Hero>,roster:BTreeMap<u32,Value>,roster_header:Value,formations:BTreeMap<u32,Value>,pub(crate) time:u32}
impl Snapshot {
    pub(crate) fn evidence(&self)->Value {serde_json::to_value(self).expect("serializable native snapshot")}
    pub(crate) fn balance(&self,_:&Plan)->Result<u32> {n(&self.assets,"gold")}
    fn target<'a>(&self,rules:&'a Rules,options:&Options,progress:&Progress)->Result<Option<(Value,&'a Value,bool)>> {
        validate_element(&self.element,rules)?;
        let mut opened=array(&self.element,"list")?.iter().filter(|row|n(row,"endtime").is_ok_and(|v|v>self.time)
            &&rules.value["temples"][row["type"].to_string()]["open_day"].as_array().is_some_and(|days|days.contains(&self.element["day"]))
            &&(options.temple==0||row["type"]==options.temple)&&!progress.finished.contains(&n(row,"type").unwrap_or(0))).collect::<Vec<_>>();
        opened.sort_by_key(|r|(n(r,"endtime").unwrap_or(0),n(r,"type").unwrap_or(0)));
        for row in opened {let temple=n(row,"type")?;if !progress.visited.contains(&temple)&&progress.visited.len()>=options.max_challenge as usize{return Ok(None);}
            let cleared=n(row,"boss_id")?;let stage=rules.stage(n(row,"group")?,cleared.saturating_add(1)).ok();
            let fight=options.challenge&&progress.fights<options.max_fight&&stage.is_some();
            let sweep=options.sweep&&progress.sweeps<options.max_sweep&&cleared>=10;
            if fight||sweep {return Ok(Some(((*row).clone(),if fight{stage.ok_or_else(bad)?}else{rules.stage(n(row,"group")?,cleared)?},fight)));}}
        Ok(None)
    }
    pub(crate) fn plan(&self,options:&Options,progress:&Progress)->Result<Option<Plan>> {
        self.plan_for_record(options,progress,true)
    }
    // Preserve replay of completed v1/v2 plans that did not know about SP pairs.
    pub(crate) fn plan_for_record(&self,options:&Options,progress:&Progress,check_binds:bool)->Result<Option<Plan>> {
        if !options.writes(){return Ok(None);}let rules=Rules::bundled()?;if n(&self.role,"lev")?<90{return Ok(None);}
        let Some((target,stage,fight))=self.target(&rules,options,progress)? else{return Ok(None);};
        let temple=n(&target,"type")?;let mut plan=Plan {phase:if fight{Phase::Fight}else{Phase::Sweep},temple,
            boss:if fight{n(&target,"boss_id")?+1}else{n(&target,"boss_id")?},group:n(&target,"group")?,expires:n(&target,"endtime")?,
            cost:0,privileged:false,request:Value::Null,rewards:rewards(stage.get(if fight{"first_reward"}else{"auto_reward"}).ok_or_else(bad)?)?,progress:progress.clone()};
        if n(&self.element,"num")?==0&&(!options.buy_count||progress.bought>=options.buy_limit){return Ok(None);}
        if fight {if n(stage,"limit_dun_id")?>n(&target,"boss_id")?{return Err(bad());}
            let picked=select_available_team(&self.heroes,&limits(stage)?,check_binds.then_some(&self.roster))?;let saved=self.formations.get(&temple).ok_or_else(bad)?;
            let mut ft=n(saved,"formation_type")?;if rules.formation(ft).is_none(){ft=11;}
            let formation=rules.formation(ft).ok_or_else(bad)?;let positions=array(formation,"pos_list")?;if positions.len()!=6{return Err(bad());}
            plan.request=json!({"type":temple,"boss_id":plan.boss,"formation_type":ft,"hallows_id":n(saved,"hallows_id")?,
                "pos_info":positions.iter().zip(&picked).map(|(p,h)|Ok(json!({"pos":p.as_array().and_then(|v|v.first()).and_then(Value::as_u64).ok_or_else(bad)?,"id":h.id}))).collect::<Result<Vec<_>>>()?});
        }else{plan.request=json!({"type":temple,"boss_id":plan.boss});}
        if n(&self.element,"num")?==0 {
            if !options.buy_count||progress.bought>=options.buy_limit{return Ok(None);}let normal=n(&self.element,"buy_num")?+1;
            if let Some(row)=rules.value["buy"].get(normal.to_string()) {if n(row,"vip")?>n(&self.role,"vip_lev")?{return Ok(None);}plan.cost=n(row,"cost")?;}
            else {let next=n(&self.element,"pr_buy_num")?+1;let Some(cost)=rules.value["privilegeCost"].get(next.to_string()).and_then(Value::as_u64)else{return Ok(None);};
                // Original owner tries this native privilege branch. Server rejection remains explicit; no client entitlement is invented.
                plan.cost=u32::try_from(cost).map_err(|_|bad())?;plan.privileged=true;}
            if plan.cost==0||n(&self.assets,"gold")?<plan.cost{return Err(bad());}plan.phase=Phase::Buy;plan.rewards.clear();plan.request=json!({});return Ok(Some(plan));
        }
        Ok(Some(plan))
    }
}
fn validate_element(value:&Value,rules:&Rules)->Result<()> {
    if !(1..=7).contains(&n(value,"day")?) {return Err(bad());}for key in ["num","buy_num","pr_buy_num","refresh_time"]{n(value,key)?;}
    let mut types=BTreeSet::new();for row in array(value,"list")? {let t=n(row,"type")?;if !(1..=5).contains(&t)||!types.insert(t){return Err(bad());}
        let group=n(row,"group")?;let boss=n(row,"boss_id")?;let end=n(row,"endtime")?;
        if group==0&&boss==0&&end==0 {continue;}if !array(&rules.value["temples"][t.to_string()],"group")?.contains(&json!(group))||boss>12{return Err(bad());}}
    if types!=BTreeSet::from([1,2,3,4,5]){return Err(bad());}Ok(())
}
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {pub(crate) fights:u32,pub(crate) sweeps:u32,pub(crate) bought:u32,pub(crate) visited:BTreeSet<u32>,pub(crate) finished:BTreeSet<u32>}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase {Fight,Sweep,Buy}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {pub(crate) phase:Phase,pub(crate) temple:u32,pub(crate) boss:u32,pub(crate) group:u32,pub(crate) expires:u32,
    pub(crate) cost:u32,pub(crate) privileged:bool,request:Value,pub(crate) rewards:BTreeMap<u32,u64>,pub(crate) progress:Progress}
impl Plan {
    pub(crate) fn command(&self)->u16 {match self.phase {Phase::Fight=>25001,Phase::Sweep=>25002,Phase::Buy=>25003}}
    pub(crate) fn values(&self)->Value {self.request.clone()}
    pub(crate) fn category(&self)->&'static str {"other"}
    pub(crate) fn clock_valid(&self,now:i64)->bool {now>=0&&now<i64::from(self.expires)}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub(crate) preceding:Vec<ReadPart>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadPart {pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
impl Read {
    pub(crate) fn into_part(self)->Result<ReadPart>{
        if !self.preceding.is_empty(){return Err(bad());}
        Ok(ReadPart{command:self.command,floor:self.floor,through:self.through,body:self.body,wire:self.wire})
    }
}
#[path="element_snapshot_reads.rs"]
mod snapshot_reads;
pub(crate) fn outbound(codec:&Codec,command:u16,wire:&[u8],body:&[u8])->Result<Option<(u32,u32)>> {crate::usegift::outbound(codec,command,wire,body)}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)> {
    let fallback=reads.len()==17;
    let commands:Vec<u16>=if fallback {vec![1199,25000,10500,10501,10502,10503,11025,1199,11000,11211,11211,11211,11211,11211,20030,10300,1199]}
        else{vec![1199,25000,10500,10501,10502,10503,11025,11211,11211,11211,11211,11211,20030,10300,1199]};
    if packets.is_empty()||packets.len()>8192||reads.len()!=commands.len(){return Err(bad());}
    let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let floor=cursor;let mut bytes=0usize;
    for packet in packets {if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}exact_native(codec,packet)?;cursor=packet.sequence;bytes=bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(bad)?;}
    cursor=floor;let mut index=None;let mut time=0u32;let mut element=None;let mut assets=None;let mut role_data=None;
    let mut bags=BTreeMap::new();let mut heroes=Vec::new();let mut hero_order=Vec::new();let mut roster=BTreeMap::new();let mut roster_header=Value::Null;let mut formations=BTreeMap::new();let rules=Rules::bundled()?;
    let ordered=snapshot_reads::ordered(reads,&commands,fallback)?;
    for part in ordered {
        let read=part.read;let command=part.command;
        let values=if command==11211{json!({"type":formations.len()as u32+12})}else{json!({})};
        if read.command!=command||read.floor!=cursor||read.through<cursor||read.through==cursor&&!part.absent_primary||read.body!=codec.encode(command,&values).map_err(|_|bad())?.as_slice(){return Err(bad());}
        if let Some((next,signed_at))=outbound(codec,command,&read.wire,&read.body)? {
            let absent_refresh=part.absent_refresh;
            if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||time>0&&(signed_at<time||!absent_refresh&&signed_at>=time.checked_add(9).ok_or_else(bad)?){
                #[cfg(all(test,windows))] eprintln!("[element-wire-replay] command={command} previous_index={index:?} next_index={next} signed_at={signed_at} last_native_time={time} absent_refresh={absent_refresh}");
                return Err(bad());}
            if absent_refresh {
                let primary=&reads[6];let(_,sent)=outbound(codec,11025,&primary.wire,&primary.body)?.ok_or_else(bad)?;
                if primary.floor!=primary.through||read.floor!=primary.through||signed_at<sent.checked_add(10).ok_or_else(bad)?{return Err(bad());}
            }index=Some(next);
        }
        let rows=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).collect::<Vec<_>>();if !rows.is_empty()&&rows.last().is_none_or(|p|p.sequence!=read.through)||rows.is_empty()&&!part.absent_primary{return Err(bad());}
        let related=|c:u16|match command {10300=>matches!(c,10301|10302),10500=>matches!(c,10500|10504),10501=>matches!(c,10501|10505),_=>c==command};
        for packet in &rows {if matches!(packet.command,1199|25000|10500..=10505|11025|11000|11211|20030|10301|10302)&&!related(packet.command){return Err(bad());}
            if matches!(packet.command,10102|10310){return Err(bad());}}
        let selected=rows.iter().filter(|p|related(p.command)).map(|p|(*p).clone()).collect::<Vec<_>>();
        match command {
            1199=>{if selected.len()!=1{return Err(bad());}let now=n(exact_native(codec,&selected[0])?,"time")?;if now<time{return Err(bad());}time=now;},
            25000=>{if selected.len()!=1{return Err(bad());}let value=exact_native(codec,&selected[0])?.clone();validate_element(&value,&rules)?;if part.revalidate&&element.as_ref()!=Some(&value){return Err(bad());}element=Some(value);},
            10500..=10503=>{let value=Bag::observe(codec,command,&selected)?;
                if part.revalidate&&bags.get(&command)!=Some(&value){return Err(bad());}bags.insert(command,value);},
            11025 if fallback=>{if !selected.is_empty()||read.floor!=read.through{return Err(bad());}},
            11025|11000=>{if selected.is_empty(){return Err(bad());}
                for packet in selected {let value=exact_native(codec,&packet)?;roster_header=json!({"sort_type":n(value,"sort_type")?,"num":n(value,"num")?,"buy_num":n(value,"buy_num")?});let mut group_ids=BTreeSet::new();
                    for row in array(value,"partners")? {let id=n(row,"partner_id")?;if id==0||!group_ids.insert(id)||n(row,"bid")?==0{return Err(bad());}
                        if !roster.contains_key(&id){hero_order.push(id);}roster.insert(id,row.clone());}}
                for id in &hero_order{let row=roster.get(id).ok_or_else(bad)?;let bid=n(row,"bid")?;heroes.push(Hero{id:*id,bid,camp:rules.camp(bid)?,power:n(row,"power")?,star:n(row,"star")?,lev:n(row,"lev")?});}},
            11211=>{if selected.len()!=1{return Err(bad());}let value=exact_native(codec,&selected[0])?;let t=n(value,"type")?.checked_sub(11).filter(|t|(1..=5).contains(t)).ok_or_else(bad)?;
                if t!=formations.len()as u32+1||formations.insert(t,value.clone()).is_some(){return Err(bad());}},
            20030=>{if selected.len()!=1||n(exact_native(codec,&selected[0])?,"is_in_combat")?!=0{return Err("已有战斗未结束，未发陣營秘境操作".into());}},
            10300=>{if selected.len()!=2{return Err(bad());}for p in selected {let value=exact_native(codec,&p)?;if p.command==10301{if !crate::login::gateway::valid_role_base(value)||value["rid"]!=role.rid||value["srv_id"]!=role.server_id{return Err(bad());}role_data=Some(value.clone());}else{if !crate::login::gateway::valid_assets(value){return Err(bad());}assets=Some(value.clone());}}},
            _=>return Err(bad()),
        }cursor=read.through;
    }
    if cursor!=packets.last().ok_or_else(bad)?.sequence||time==0{return Err(bad());}
    Ok((Snapshot{element:element.ok_or_else(bad)?,assets:assets.ok_or_else(bad)?,role:role_data.ok_or_else(bad)?,bags,heroes,roster,roster_header,formations,time},time))
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control {pub(crate) trigger:u64,pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
fn battle(codec:&Codec,plan:&Plan,history:&[Packet],controls:&[Control],skip:bool,rid:u32,server:&str)->Result<(u32,BTreeMap<u32,u64>)> {
    let controls=controls.iter().filter(|c|c.trigger>0).collect::<Vec<_>>();
    let mut initialized=None;let mut pending=BTreeMap::<u16,u64>::new();let mut result=None;let mut next=0;let mut skipped=false;
    for packet in history {let value=exact_native(codec,packet)?;
        if matches!(packet.command,20001|20028|20062){let sent=pending.remove(&packet.command).ok_or_else(bad)?;if packet.sequence<=sent||n(value,"code")?!=1{return Err(bad());}continue;}
        if !matches!(packet.command,20013|20027|20020|20002|20004|20006){continue;}
        if plan.phase!=Phase::Fight||n(value,"combat_type")?!=25||result.is_some(){return Err(bad());}
        let command=match packet.command {
            20013|20027|20020=>{if initialized.replace(packet.sequence).is_some()&&skip{return Err(bad());}
                let mine=array(value,"objects")?.iter().filter(|row|row["group"]==1&&row["owner_id"]==rid&&row["owner_srv_id"]==server).map(|row|n(row,"object_id")).collect::<Result<BTreeSet<_>>>()?;
                let wanted=array(&plan.request,"pos_info")?.iter().map(|row|n(row,"id")).collect::<Result<BTreeSet<_>>>()?;
                if !wanted.is_subset(&mine){return Err(bad());}Some(if packet.command==20013{20028}else{20001})},
            20002=>{if initialized.is_none(){return Err(bad());}if skip {if skipped{None}else{skipped=true;Some(20062)}}else{Some(20019)}},
            20004=>{if initialized.is_none(){return Err(bad());}if skip{None}else{Some(20005)}},
            20006=>{if initialized.is_none()||!pending.is_empty(){return Err(bad());}let r=n(value,"result")?;if r>2{return Err(bad());}
                let mut rewards=BTreeMap::<u32,u64>::new();for row in array(value,"item_rewards")? {let amount=u64::from(n(row,"num")?);if amount==0||n(row,"is_bind")?>1{return Err(bad());}let total=rewards.entry(n(row,"bid")?).or_default();*total=total.checked_add(amount).ok_or_else(bad)?;}
                result=Some((r,rewards));None},_=>None};
        if let Some(command)=command {let c=controls.get(next).ok_or_else(bad)?;if c.trigger!=packet.sequence||c.command!=command||c.floor<packet.sequence||c.body!=codec.encode(command,&json!({})).map_err(|_|bad())?{return Err(bad());}
            outbound(codec,command,&c.wire,&c.body)?;if matches!(command,20001|20028|20062)&&pending.insert(command,c.floor).is_some(){return Err(bad());}next+=1;}
    }
    if next!=controls.len(){return Err(bad());}result.ok_or_else(bad)
}
fn pushed_item(codec:&Codec,command:u16,value:&Value)->Result<Value>{
    let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|f|f.name=="item_list").ok_or_else(bad)?.fields;
    let mut item=serde_json::Map::new();for field in fields{item.insert(field.name.clone(),value.get(&field.name).ok_or_else(bad)?.clone());}
    for(key,value)in value.as_object().ok_or_else(bad)?{if key=="storage"||item.contains_key(key){continue;}
        if !matches!(key.as_str(),"gemstones"|"holy_eqm_attr")||value.as_array().is_none_or(|rows|!rows.is_empty()){return Err(bad());}}
    Ok(Value::Object(item))
}
fn credit_bag(old:&Bag,new:&Bag,mut gain:impl FnMut(u32,u64)->Result<()>)->Result<()>{
    if old.volume!=new.volume||old.open_times!=new.open_times{return Err(bad());}
    for(id,row)in &old.items{let next=new.items.get(id).ok_or_else(bad)?;let prior=n(row,"quantity")?;let quantity=n(next,"quantity")?;
        if quantity<prior{return Err(bad());}let mut expected=row.clone();expected["quantity"]=json!(quantity);if next!=&expected{return Err(bad());}gain(n(row,"base_id")?,u64::from(quantity-prior))?;}
    for(id,row)in &new.items{if !old.items.contains_key(id){gain(n(row,"base_id")?,u64::from(n(row,"quantity")?))?;}}Ok(())
}
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],floor:u64,controls:&[Control],skip:bool,after_reads:&[Read],before_reads:&[Read])->Result<Value> {
    if ack.command!=plan.command()||ack.sequence<=floor||history.is_empty(){return Err(bad());}let mut cursor=floor;let mut acks=0;
    for p in history{if cursor.checked_add(1)!=Some(p.sequence){return Err(bad());}exact_native(codec,p)?;cursor=p.sequence;if p.command==plan.command(){acks+=1;if p.sequence!=ack.sequence||p.body!=ack.body{return Err(bad());}}}
    if acks!=1||after.time<before.time||crate::spending::server_day(i64::from(before.time)).ok()!=crate::spending::server_day(i64::from(after.time)).ok(){return Err(bad());}
    let code=n(exact_native(codec,ack)?,"code")?;if code>1{return Err(bad());}
    let (result,got)=if code==1&&plan.phase==Phase::Fight {battle(codec,plan,history,controls,skip,n(&before.role,"rid")?,before.role["srv_id"].as_str().ok_or_else(bad)?)?}
        else {if controls.iter().any(|c|c.trigger>0)||history.iter().any(|p|matches!(p.command,20001|20028|20062|20013|20027|20020|20002|20004|20006)){return Err(bad());}(1,BTreeMap::new())};
    let previous=before_reads.iter().rev().find_map(|r|outbound(codec,r.command,&r.wire,&r.body).ok().flatten()).ok_or_else(bad)?.0.checked_add(1).ok_or_else(bad)?;
    let mut previous=Some(previous);let mut old_floor=floor;
    for control in controls {
        if control.floor<old_floor||control.through<control.floor||control.through>cursor||control.trigger>0&&control.through!=control.floor{return Err(bad());}
        if control.trigger==0&&!matches!(control.command,1199|25000|10500..=10503|11025|11000|11211|20030|10300){return Err(bad());}
        if let Some((index,at))=outbound(codec,control.command,&control.wire,&control.body)?{if previous.is_some_and(|old:u32|old.checked_add(1)!=Some(index))||at<before.time||at>=after.time.checked_add(9).ok_or_else(bad)?{return Err(bad());}previous=Some(index);}
        old_floor=control.floor;
    }
    for read in snapshot_reads::all(after_reads) {if controls.iter().filter(|c|c.trigger==0&&c.command==read.command&&c.floor==read.floor&&c.through==read.through&&c.body.as_slice()==read.body&&c.wire.as_slice()==read.wire).count()!=1{return Err(bad());}}
    let loss=plan.phase==Phase::Fight&&code==1&&result!=1;let rejected=code==0;let mut expected=before.element.clone();let done=if loss||rejected{0}else{1};
    if !rejected&&!loss {if plan.phase==Phase::Buy {expected["num"]=json!(n(&before.element,"num")?.checked_add(1).ok_or_else(bad)?);let key=if plan.privileged{"pr_buy_num"}else{"buy_num"};expected[key]=json!(n(&before.element,key)?+1);}
        else {expected["num"]=json!(n(&before.element,"num")?.checked_sub(1).ok_or_else(bad)?);if plan.phase==Phase::Fight {for row in expected["list"].as_array_mut().ok_or_else(bad)? {if row["type"]==plan.temple{row["boss_id"]=json!(plan.boss);}}}}}
    if expected!=after.element||before.formations!=after.formations||before.roster!=after.roster||before.roster_header!=after.roster_header||before.role!=after.role{return Err(bad());}
    let expected_rewards=if rejected||loss||plan.phase==Phase::Buy{BTreeMap::new()}else{plan.rewards.clone()};
    if plan.phase==Phase::Fight&&code==1&&got!=expected_rewards{return Err(bad());}
    if before.bags.keys().collect::<Vec<_>>()!=after.bags.keys().collect::<Vec<_>>(){return Err(bad());}
    for (command,old) in &before.bags {let new=after.bags.get(command).ok_or_else(bad)?;if old.volume!=new.volume||old.open_times!=new.open_times{return Err(bad());}
        if *command!=10500 {if old!=new{return Err(bad());}continue;}
        let mut totals=old.totals()?;for (bid,amount) in &expected_rewards{let q=totals.entry(*bid).or_default();*q=q.checked_add(*amount).ok_or_else(bad)?;}
        if totals!=new.totals()?{return Err(bad());}
        for (id,row) in &old.items {let Some(next)=new.items.get(id)else{return Err(bad());};let mut expected=row.clone();let quantity=n(next,"quantity")?;
            if quantity<n(row,"quantity")?{return Err(bad());}if expected_rewards.contains_key(&n(row,"base_id")?){expected["quantity"]=json!(quantity);}if next!=&expected{return Err(bad());}}
        for (id,row) in &new.items {if !old.items.contains_key(id)&&!expected_rewards.contains_key(&n(row,"base_id")?){return Err(bad());}}
    }
    let spent=if plan.phase==Phase::Buy&&!rejected{plan.cost}else{0};let mut assets=before.assets.clone();assets["gold"]=json!(n(&before.assets,"gold")?.checked_sub(spent).ok_or_else(bad)?);
    if assets!=after.assets{return Err(bad());}
    // Pinned Element rewards are ordinary materials. Replay all full bags
    // and every asset/item update in native order; no transient debit/refund
    // or changed instance metadata can disappear in a final equal snapshot.
    let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
    let mut pushed=before.bags.clone();let mut wallet=before.assets.clone();let mut gross=0u64;let mut gained=BTreeMap::<u32,u64>::new();
    let mut gain=|bid:u32,qty:u64|->Result<()>{let total=gained.entry(bid).or_default();*total=total.checked_add(qty).ok_or_else(bad)?;
        if *total>expected_rewards.get(&bid).copied().unwrap_or(0){return Err(bad());}Ok(())};
    for(position,p)in history.iter().enumerate(){let value=exact_native(codec,p)?;match p.command{
        10301=>if value!=&after.role{return Err(bad());},
        10302|10305=>{
            let updates=if p.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(k,v)|(k.clone(),v.clone())).collect::<Vec<_>>()}
            else{let mut seen=BTreeSet::new();array(value,"assets")?.iter().map(|row|{let label=n(row,"label")?;if !seen.insert(label){return Err(bad());}
                Ok((labels.get(&label).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<Vec<_>>>()?};
            for(key,next)in updates{let prior=n(&wallet,&key)?;let amount=next.as_u64().and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)?;
                if key=="gold"{if amount>prior{return Err(bad());}gross=gross.checked_add(u64::from(prior-amount)).ok_or_else(bad)?;if gross>u64::from(spent){return Err(bad());}}
                else if amount!=prior{return Err(bad());}wallet[&key]=next;}
        },
        10510|10512=>{let mut ids=BTreeSet::new();for row in array(value,"item_list")?{
            if n(row,"storage")?!=1{return Err(bad());}crate::dispatch_execute::bag::update_instance(row).map_err(|_|bad())?;
            let item=pushed_item(codec,10500,row)?;let id=n(&item,"id")?;if id==0||!ids.insert(id){return Err(bad());}let bag=pushed.get_mut(&10500).ok_or_else(bad)?;
            if let Some(old)=bag.items.get(&id){let quantity=n(&item,"quantity")?;let prior=n(old,"quantity")?;if quantity<prior{return Err(bad());}
                let mut expected=old.clone();expected["quantity"]=json!(quantity);if item!=expected{return Err(bad());}gain(n(old,"base_id")?,u64::from(quantity-prior))?;}
            else{if n(&item,"quantity")?==0{return Err(bad());}gain(n(&item,"base_id")?,u64::from(n(&item,"quantity")?))?;}bag.items.insert(id,item);
        }},
        10500..=10503=>{
            let end=history.iter().enumerate().skip(position+1).find(|(_,next)|matches!(next.command,10500..=10503)).map_or(history.len(),|(index,_)|index);
            let selected=history[position..end].iter().filter(|next|next.command==p.command||p.command==10500&&next.command==10504||p.command==10501&&next.command==10505).cloned().collect::<Vec<_>>();
            let next=Bag::observe(codec,p.command,&selected)?;let old=pushed.get(&p.command).ok_or_else(bad)?;credit_bag(old,&next,|bid,qty|gain(bid,qty))?;pushed.insert(p.command,next);
        },
        10511|10350|10351|10102|10310=>return Err(bad()),
        25004=>{for key in ["num","buy_num","pr_buy_num","refresh_time"]{if value.get(key)!=after.element.get(key){return Err(bad());}}},
        25005=>{let row=array(&after.element,"list")?.iter().find(|r|r["type"]==value["type"]).ok_or_else(bad)?;for key in ["group","boss_id"]{if row.get(key)!=value.get(key){return Err(bad());}}},_=>{},
    }}
    if wallet!=after.assets||gross!=u64::from(spent){return Err(bad());}
    for(command,old)in &pushed{credit_bag(old,after.bags.get(command).ok_or_else(bad)?,|bid,qty|gain(bid,qty))?;}
    for(bid,qty)in &expected_rewards{if gained.get(bid).copied().unwrap_or(0)!=*qty{return Err(bad());}}
    Ok(json!({"command":plan.command(),"phase":plan.phase,"temple":plan.temple,"boss_id":plan.boss,"remaining":after.element["num"],"done":done,"fights":if plan.phase==Phase::Fight{done}else{0},"sweeps":if plan.phase==Phase::Sweep{done}else{0},
        "bought":if plan.phase==Phase::Buy{done}else{0},"rejected":rejected,"actualLoss":loss,"partial":false,"diamondSpent":spent,"goldSpent":spent,"redGoldSpent":0,
        "rewards":expected_rewards,"before":before,"after":after,"nativeSettlement":true,"grantsReplay":false}))
}

#[cfg(test)]
#[path="element_domain_tests.rs"]
mod tests;


/// Validate only the exact observed combat25 trigger and original empty-body
/// control wire. This proof records evidence and grants no send authority.
pub(crate) fn validate_owned_control(codec:&Codec,before:&Snapshot,plan:&Plan,control:&Control,packet:&Packet,skip:bool)->Result<()> {
    let value=exact_native(codec,packet)?;
    let expected=match packet.command {
        20013=>20028,20027|20020=>20001,20002=>if skip{20062}else{20019},
        20004 if !skip=>20005,_=>return Err(bad()),
    };
    if plan.phase!=Phase::Fight||value["combat_type"]!=25||control.command!=expected
        ||control.trigger!=packet.sequence||control.floor<packet.sequence||control.through!=control.floor
        ||control.body!=codec.encode(expected,&json!({})).map_err(|_|bad())? {return Err(bad());}
    outbound(codec,expected,&control.wire,&control.body)?;
    if matches!(packet.command,20013|20020|20027) {
        let mine=array(value,"objects")?.iter().filter(|row|row["group"]==1&&row["owner_id"]==before.role["rid"]&&row["owner_srv_id"]==before.role["srv_id"])
            .map(|row|n(row,"object_id")).collect::<Result<BTreeSet<_>>>()?;
        let wanted=array(&plan.request,"pos_info")?.iter().map(|row|n(row,"id")).collect::<Result<BTreeSet<_>>>()?;
        if !wanted.is_subset(&mine){return Err(bad());}
    }
    Ok(())
}
