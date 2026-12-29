//! Actual 310xx BOSS-secret rules. Pure observations/proposals grant no sender.
#[path="bossrealm_push.rs"]
pub(crate) mod push;
use crate::{codec::Codec,economic_resources::complete_native_packet,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"BOSS秘境原生状态、身份或保存设置未确认".into()}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub(crate) struct Rules{schema:u8,join_level:u32,free_count:u8,battle_type:u16,realms:BTreeMap<u8,RealmRule>,source_hashes:BTreeMap<String,String>,formations:Value,schema_fields:Value}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct RealmRule{id:u8,name:String,group:u16,open_days:Vec<u8>,boss:u32,power:u64,kill_reward:Vec<(u32,u64)>}
#[cfg(all(test,windows))]
#[path="bossrealm_cost_r3.rs"]
pub(crate) mod cost_r3;
impl Rules{
    pub(crate) fn bundled()->Result<Self>{
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("rules.bundled.inclusive");

        
        #[cfg(all(test,windows))]
        let boss_parse_r3=crate::bossrealm::cost_r3::span("rules.parse_json");
let value:Self=serde_json::from_str(include_str!("../../../data/bossrealm-native-rules.json")).map_err(|_|bad())?;
        #[cfg(all(test,windows))]
        drop(boss_parse_r3);
value.validate()?;Ok(value)
    }
    fn validate(&self)->Result<()>{
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("rules.validate.inclusive");

        if self.schema!=1||self.join_level!=120||self.free_count!=2||self.battle_type!=111||self.realms.keys().copied().collect::<Vec<_>>()!=[1,2,3]||self.source_hashes.len()<4||self.source_hashes.values().any(|h|h.len()!=64||!h.bytes().all(|b|b.is_ascii_hexdigit())){return Err(bad());}
        let mut days=Vec::new();for(id,row)in &self.realms{
            if row.id!=*id||row.group!=u16::from(*id)||row.name.is_empty()||row.boss!=88800+u32::from(*id)||row.power==0||row.open_days.is_empty()||row.open_days.iter().any(|d|!(1..=7).contains(d))||row.kill_reward.is_empty()||row.kill_reward.iter().any(|(id,count)|![1,3].contains(id)||*count==0){return Err(bad());}
            let reward_ids=row.kill_reward.iter().map(|r|r.0).collect::<BTreeSet<_>>();if reward_ids.len()!=row.kill_reward.len(){return Err(bad());}days.extend(row.open_days.iter().copied());
        }days.sort_unstable();if days!=[1,2,3,4,5,6,7]{return Err(bad());}Ok(())
    }
    pub(crate) fn join_level(&self)->u32{self.join_level}
}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options{saved:Value,derived:Option<Value>,pub(crate) skip:bool,pub(crate) dry:bool,pub(crate) challenge:bool,pub(crate) claim:bool,pub(crate) max_fights:u8,pub(crate) realm:u8}
impl Options{
    pub(crate) fn parse(value:&Value)->Result<Self>{
        let empty=serde_json::Map::new();let row=if value.is_null(){&empty}else{value.as_object().ok_or_else(bad)?};
        let flag=|key:&str,default|row.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
        let count=|key:&str,default,maximum|row.get(key).map_or(Ok(default),|v|v.as_u64().filter(|n|*n<=maximum).ok_or_else(bad));
        Ok(Self{saved:value.clone(),derived:None,skip:false,dry:flag("dry_run",false)?,challenge:flag("challenge",true)?,claim:flag("claim",true)?,max_fights:count("max_fights",2,2)?as u8,realm:count("realm",0,3)?as u8})
    }
    pub(crate) fn saved(&self)->&Value{&self.saved}
    pub(crate) fn derived(&self)->Option<&Value>{self.derived.as_ref()}
    pub(crate) fn replay(saved:&Value,derived:Option<&Value>)->Result<Self>{
        let mut out;if let Some(target)=derived{
            let mut expected=if saved.is_null(){json!({})}else{saved.clone()};let object=expected.as_object_mut().ok_or_else(bad)?;
            for(key,value)in json!({"dry_run":false,"challenge":true,"claim":true,"max_fights":2,"realm":0}).as_object().ok_or_else(bad)?{object.insert(key.clone(),value.clone());}
            if target!=&expected{return Err(bad());}out=Self::parse(target)?;out.saved=saved.clone();out.derived=Some(target.clone());
        }else{out=Self::parse(saved)?;}Ok(out)
    }
    pub(crate) fn complete_daily(saved:&Value)->Result<Self>{let mut derived=if saved.is_null(){json!({})}else{saved.clone()};let object=derived.as_object_mut().ok_or_else(bad)?;for(key,value)in json!({"dry_run":false,"challenge":true,"claim":true,"max_fights":2,"realm":0}).as_object().ok_or_else(bad)?{object.insert(key.clone(),value.clone());}Self::replay(saved,Some(&derived))}
    pub(crate) fn writes(&self)->bool{!self.dry&&(self.claim||self.challenge&&self.max_fights>0)}
}
#[derive(Clone,Debug,PartialEq,Eq,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Realm{pub(crate) id:u8,pub(crate) group:u16,pub(crate) boss_id:u32,pub(crate) hp:u32,pub(crate) max_hp:u32,pub(crate) status:u32,pub(crate) endtime:u32}
#[derive(Clone,Debug,PartialEq,Eq,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State{pub(crate) day:u8,pub(crate) num:u8,pub(crate) buy_num:u8,pub(crate) list:Vec<Realm>}
pub(crate) fn native<'a>(codec:&Codec,packet:&'a Packet,command:u16)->Result<&'a Value>{
    if packet.command!=command||codec.schema.recv.get(&command.to_string())!=Codec::bundled().map_err(|_|bad())?.schema.recv.get(&command.to_string()){return Err(bad());}complete_native_packet(codec,packet).map_err(|error|error.to_string())
}
impl State{
    pub(crate) fn parse(codec:&Codec,packet:&Packet,rules:&Rules)->Result<Self>{
        let mut value:Self=serde_json::from_value(native(codec,packet,31000)?.clone()).map_err(|_|bad())?;rules.validate()?;
        if !(1..=7).contains(&value.day)||value.num>rules.free_count||value.buy_num>2||value.list.len()!=3{return Err(bad());}
        let mut ids=BTreeSet::new();for row in &value.list{let rule=rules.realms.get(&row.id).ok_or_else(bad)?;
            if !ids.insert(row.id)||row.group!=rule.group||row.boss_id!=rule.boss||row.max_hp==0||row.hp>row.max_hp||![1,2,3].contains(&row.status)||[2,3].contains(&row.status)&&row.hp!=0{return Err(bad());}}
        value.list.sort_by_key(|r|r.id);Ok(value)
    }
    pub(crate) fn ready_claims(&self)->Vec<u8>{self.list.iter().filter(|r|r.status==2&&r.hp==0&&r.endtime>0).map(|r|r.id).collect()}
    pub(crate) fn fight_target(&self,rules:&Rules,wanted:u8)->Option<&Realm>{self.list.iter().find(|row|(wanted==0||row.id==wanted)&&rules.realms.get(&row.id).is_some_and(|rule|rule.open_days.contains(&self.day))&&row.endtime>0&&row.hp>0&&row.status==1)}
    pub(crate) fn same_state(&self,after:&Self,elapsed:u64)->bool{
        if self.list.len()!=after.list.len(){return false;}let mut expected=self.clone();for(old,new)in expected.list.iter_mut().zip(&after.list){if old.id!=new.id||old.endtime<new.endtime||u64::from(old.endtime-new.endtime)>elapsed.saturating_add(3){return false;}old.endtime=new.endtime;}expected==*after
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case",deny_unknown_fields)]
pub(crate) enum Action{Fight{realm:u8,group:u16},Claim{realm:u8}}
impl Action{
    pub(crate) fn command(&self)->u16{match self{Self::Fight{..}=>31001,Self::Claim{..}=>31004}}
    pub(crate) fn values(&self)->Value{json!({"id":match self{Self::Fight{group,..}=>u64::from(*group),Self::Claim{realm}=>u64::from(*realm)}})}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) enum Next{Preview,ConfiguredNoAction,Claim(Action),Fight(Action),NoEligibleTarget,CountLimit}
pub(crate) fn next(state:&State,rules:&Rules,options:&Options,confirmed_fights:u8)->Result<Next>{
    rules.validate()?;if confirmed_fights>options.max_fights{return Err(bad());}if options.dry{return Ok(Next::Preview);}
    if options.claim{if let Some(id)=state.ready_claims().first(){return Ok(Next::Claim(Action::Claim{realm:*id}));}}
    if !options.challenge||options.max_fights==0{return Ok(Next::ConfiguredNoAction);}
    if confirmed_fights==options.max_fights||state.num==0{return Ok(Next::CountLimit);}
    Ok(state.fight_target(rules,options.realm).map_or(Next::NoEligibleTarget,|row|Next::Fight(Action::Fight{realm:row.id,group:row.group})))
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Money{pub(crate) level:u32,pub(crate) coin:u64,pub(crate) gold:u64,pub(crate) red_gold:u64}
impl Money{
    pub(crate) fn parse(codec:&Codec,packet:&Packet)->Result<Self>{let value=native(codec,packet,10302)?;
        let number=|key:&str|value.get(key).and_then(Value::as_u64).ok_or_else(bad);Ok(Self{level:u32::try_from(number("lev")?).map_err(|_|bad())?,coin:number("coin")?,gold:number("gold")?,red_gold:number("red_gold")?})}
}
pub(crate) fn ack(codec:&Codec,packet:&Packet,action:Action)->Result<bool>{let value=native(codec,packet,action.command())?;
    match value["code"].as_u64(){Some(1)=>Ok(true),Some(0)=>Ok(false),_=>Err(bad())}
}
pub(crate) fn verify_fight(codec:&Codec,before:&State,after:&State,action:Action,settlement:&Packet,money_before:&Money,money_after:&Money,idle:&Packet,rules:&Rules,elapsed:u64)->Result<u32>{
    let Action::Fight{realm,group}=action else{return Err(bad());};let target=before.fight_target(rules,realm).ok_or_else(bad)?;
    if before.num==0||target.group!=group||money_before.level<rules.join_level{return Err(bad());}
    let result=native(codec,settlement,31005)?;if result["combat_type"]!=111||result["result"].as_u64().is_none_or(|n|n>2){return Err(bad());}
    let damage=result["all_dps"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)?;
    let mut expected=before.clone();expected.num-=1;let row=expected.list.iter_mut().find(|r|r.id==realm).ok_or_else(bad)?;row.hp=row.hp.saturating_sub(damage);row.status=if row.hp==0{2}else{1};
    if !expected.same_state(after,elapsed)||money_after.gold<money_before.gold||money_after.red_gold<money_before.red_gold||native(codec,idle,20030)?["is_in_combat"]!=0{return Err(bad());}Ok(damage)
}
pub(crate) fn verify_claim(before:&State,after:&State,action:Action,money_before:&Money,money_after:&Money,rules:&Rules,elapsed:u64)->Result<()>{
    let Action::Claim{realm}=action else{return Err(bad());};if !before.ready_claims().contains(&realm){return Err(bad());}
    let rule=rules.realms.get(&realm).ok_or_else(bad)?;let reward=|id|rule.kill_reward.iter().find(|r|r.0==id).map_or(0,|r|r.1);
    let mut expected=before.clone();expected.list.iter_mut().find(|r|r.id==realm).ok_or_else(bad)?.status=3;
    if !expected.same_state(after,elapsed)||money_after.gold<money_before.gold.checked_add(reward(3)).ok_or_else(bad)?||money_after.coin<money_before.coin.checked_add(reward(1)).ok_or_else(bad)?||money_after.red_gold<money_before.red_gold{return Err(bad());}Ok(())
}

// Full native captures and durable replay for the registered BOSS-secret flow.
pub(crate) use crate::login::service::bossrealm_service::DailyBossrealmFacts;
use crate::login::gateway::Role;
fn n(value:&Value,key:&str)->Result<u32>{value.get(key).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)}
fn array<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>>{value.get(key).and_then(Value::as_array).ok_or_else(bad)}
fn exact_native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value>{native(codec,packet,packet.command)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read{pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>,
    #[serde(default,skip_serializing_if="Option::is_none")]pub(crate) push:Option<push::Witness>}
pub(crate) fn outbound(codec:&Codec,command:u16,wire:&[u8],body:&[u8])->Result<Option<(u32,u32)>>{crate::usegift::outbound(codec,command,wire,body)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag{volume:u32,open_times:u32,items:BTreeMap<u32,Value>}
impl Bag{
    fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self>{
        let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();
        for packet in packets{let value=exact_native(codec,packet)?;
            if packet.command==command{if header.is_some(){return Err(bad());}header=Some((n(value,"volume")?,n(value,"open_times")?));}
            else if !matches!((command,packet.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(packet.body.to_vec()){return Err(bad());}
            let mut ids=BTreeSet::new();for row in array(value,"item_list")?{let id=n(row,"id")?;
                if id==0||n(row,"base_id")?==0||!ids.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}
                n(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}
        }let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{volume,open_times,items})
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot{pub(crate) state:State,pub(crate) assets:Value,pub(crate) role:Value,bags:BTreeMap<u16,Bag>,
    roster:BTreeMap<u32,Value>,roster_header:Value,pub(crate) formation:Value,pub(crate) time:u32,pub(crate) cursor:u64}
impl Snapshot{
    pub(crate) fn evidence(&self)->Value{serde_json::to_value(self).expect("serializable original native snapshot")}
    pub(crate) fn balance(&self,_:&Plan)->Result<u32>{n(&self.assets,"gold")}
    pub(crate) fn plan(&self,options:&Options,progress:&Progress)->Result<Option<Plan>>{
        let rules=Rules::bundled()?;
        if progress.fights>u32::from(options.max_fights)||progress.claims>3||progress.bought!=0{return Err(bad());}
        let action=match next(&self.state,&rules,options,progress.fights as u8)?{
            Next::Claim(action)|Next::Fight(action)=>action,_=>return Ok(None),
        };
        let(phase,realm)=match action{Action::Fight{realm,..}=>(Phase::Fight,realm),Action::Claim{realm}=>(Phase::Claim,realm)};
        if phase==Phase::Fight{if n(&self.assets,"lev")?<rules.join_level{return Ok(None);}self.team(&rules)?;}
        let row=self.state.list.iter().find(|row|row.id==realm).ok_or_else(bad)?;
        let expires=self.time.checked_add(row.endtime).ok_or_else(bad)?;
        Ok(Some(Plan{phase,temple:u32::from(realm),boss:row.boss_id,group:u32::from(row.group),expires,cost:0,
            action,progress:progress.clone()}))
    }
    fn team(&self,rules:&Rules)->Result<BTreeSet<u32>>{
        if n(&self.formation,"type")?!=0{return Err(bad());}let ft=n(&self.formation,"formation_type")?;
        let config=rules.formations.get(ft.to_string()).ok_or_else(bad)?;
        let allowed=array(config,"pos_list")?.iter().map(|row|n(row,"order")).collect::<Result<BTreeSet<_>>>()?;
        let mut positions=BTreeSet::new();let mut ids=BTreeSet::new();let mut bids=BTreeSet::new();
        for row in array(&self.formation,"pos_info")?{let pos=n(row,"pos")?;let id=n(row,"id")?;let hero=self.roster.get(&id).ok_or_else(bad)?;
            if !allowed.contains(&pos)||!positions.insert(pos)||!ids.insert(id)||n(hero,"power")?==0||!bids.insert(n(hero,"bid")?){return Err(bad());}}
        if ids.is_empty(){return Err(bad());}Ok(ids)
    }
}
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress{pub(crate) fights:u32,pub(crate) claims:u32,pub(crate) bought:u32,pub(crate) visited:BTreeSet<u32>}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase{Fight,Claim}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan{pub(crate) phase:Phase,pub(crate) temple:u32,pub(crate) boss:u32,pub(crate) group:u32,pub(crate) expires:u32,
    pub(crate) cost:u32,pub(crate) action:Action,pub(crate) progress:Progress}
impl Plan{
    pub(crate) fn command(&self)->u16{self.action.command()}
    pub(crate) fn values(&self)->Value{self.action.values()}
    pub(crate) fn category(&self)->&'static str{"other"}
    pub(crate) fn clock_valid(&self,now:i64)->bool{now>=0&&now<i64::from(self.expires)}
}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)>{
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("domain.native_snapshot.inclusive");

    // Retain exact old canonical snapshots. New snapshots establish roster
    // availability first, then collect fresh state under fixed native refreshes.
    let witness=reads.last().and_then(|r|r.push.as_ref());
    if reads.iter().rev().skip(1).any(|r|r.push.is_some()){return Err(bad());}
    let (fallback,primary_ordinal,commands)=if witness.is_some(){match reads.len(){
        16=>(false,1,vec![1199,11025,1199,31000,10500,10501,1199,10502,10503,1199,11211,20030,1199,31000,11211,1199]),
        18=>(true,1,vec![1199,11025,1199,11000,1199,31000,10500,10501,1199,10502,10503,1199,11211,20030,1199,31000,11211,1199]),
        _=>return Err(bad()),
    }}else{match reads.len(){
        13=>(false,6,vec![1199,31000,10500,10501,10502,10503,11025,11211,20030,10300,31000,11211,1199]),
        15=>(true,6,vec![1199,31000,10500,10501,10502,10503,11025,1199,11000,11211,20030,10300,31000,11211,1199]),
        16=>(false,1,vec![1199,11025,1199,31000,10500,10501,10502,10503,1199,11211,20030,10300,1199,31000,11211,1199]),
        18=>(true,1,vec![1199,11025,1199,11000,1199,31000,10500,10501,10502,10503,1199,11211,20030,10300,1199,31000,11211,1199]),
        17=>(false,1,vec![1199,11025,1199,31000,10500,10501,1199,10502,10503,1199,11211,20030,10300,1199,31000,11211,1199]),
        19=>(true,1,vec![1199,11025,1199,11000,1199,31000,10500,10501,1199,10502,10503,1199,11211,20030,10300,1199,31000,11211,1199]),
        _=>return Err(bad()),
    }};
    if packets.is_empty()||packets.len()>8192||reads.len()!=commands.len(){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.0",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-5"));return Err(bad());}
    let rules=Rules::bundled()?;let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let floor=cursor;let mut bytes=0usize;
    for packet in packets{if cursor.checked_add(1)!=Some(packet.sequence){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.1",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-7"));return Err(bad());}exact_native(codec,packet)?;
        cursor=packet.sequence;bytes=bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(bad)?;}
    cursor=floor;let mut index=None;let mut time=0;let mut start_time=0;let mut state=None;let mut bags=BTreeMap::new();
    let mut assets=None;let mut base=None;let mut roster=BTreeMap::new();let mut header=Value::Null;let mut formation=None;let mut states=Vec::<State>::new();
    for(ordinal,(read,command))in reads.iter().zip(commands).enumerate(){
        let values=if command==11211{json!({"type":0})}else{json!({})};
        let empty_primary=fallback&&command==11025;
        if read.command!=command||read.floor!=cursor||read.through<cursor||read.through==cursor&&!empty_primary||read.body!=codec.encode(command,&values).map_err(|_|bad())?{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.2",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-14"));return Err(bad());}
        if let Some((next,signed_at))=outbound(codec,command,&read.wire,&read.body)?{
            let refresh=fallback&&ordinal==primary_ordinal+1;
            if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||time>0&&(signed_at<time||!refresh&&signed_at>=time.checked_add(9).ok_or_else(bad)?){#[cfg(all(test,windows))]crate::bossrealm::cost_r3::note("legacy.domain.3",format_args!("BOSS_SNAPSHOT_R2 wire ordinal={} command={} previous_index={:?} next_index={} sampled={} signed={} refresh={}",ordinal,command,index,next,time,signed_at,refresh));#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.4",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-17"));return Err(bad());}
            if refresh{let primary=&reads[primary_ordinal];let(_,at)=outbound(codec,11025,&primary.wire,&primary.body)?.ok_or_else(bad)?;
                if primary.floor!=primary.through||signed_at<at.checked_add(10).ok_or_else(bad)?{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.5",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-19"));return Err(bad());}}
            index=Some(next);
        }
        let rows=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).collect::<Vec<_>>();
        if rows.is_empty()&&!empty_primary||!rows.is_empty()&&rows.last().is_none_or(|p|p.sequence!=read.through){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.6",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-23"));return Err(bad());}
        let related=|c|match command{10300=>matches!(c,10301|10302),10500=>matches!(c,10500|10504),10501=>matches!(c,10501|10505),_=>c==command};
        for packet in &rows{if matches!(packet.command,1199|31000|11025|11000|11211|20030|10301|10302|10500..=10505)&&!related(packet.command)&&!(witness.is_some()&&matches!(packet.command,10301|10302))
            ||matches!(packet.command,10102|10310)||witness.is_some()&&packet.command==10344{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.7",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-26"));return Err(bad());}}
        let selected=rows.iter().filter(|p|related(p.command)).map(|p|(*p).clone()).collect::<Vec<_>>();
        match command{
            1199=>{if selected.len()!=1{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.8",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-29"));return Err(bad());}let at=n(exact_native(codec,&selected[0])?,"time")?;if at<time{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.9",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-29"));return Err(bad());}time=at;if start_time==0{start_time=time;}},
            31000=>{if selected.len()!=1{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.10",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-30"));return Err(bad());}let next=State::parse(codec,&selected[0],&rules)?;
                // The terminal native1199 has not been replayed yet. Retain each
                // typed state and compare its countdown only after that original
                // clock packet and all signed read windows have been validated.
                #[cfg(all(test,windows))]
                if let Some(old)=&state{if !State::same_state(old,&next,u64::from(time-start_time)){crate::bossrealm::cost_r3::count("legacy.countdown.premature");}}
                states.push(next.clone());state=Some(next);},
            10500..=10503=>{bags.insert(command,Bag::observe(codec,command,&selected)?);},
            11025 if fallback=>{if !selected.is_empty()||read.floor!=read.through{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.12",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-38"));return Err(bad());}},
            11025|11000=>{if selected.is_empty(){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.13",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-39"));return Err(bad());}for packet in selected{let value=exact_native(codec,&packet)?;
                header=json!({"sort_type":n(value,"sort_type")?,"num":n(value,"num")?,"buy_num":n(value,"buy_num")?});let mut ids=BTreeSet::new();
                for row in array(value,"partners")?{let id=n(row,"partner_id")?;if id==0||n(row,"bid")?==0||!ids.insert(id){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.14",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-41"));return Err(bad());}roster.insert(id,row.clone());}}},
            11211=>{if selected.len()!=1{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.15",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-42"));return Err(bad());}let value=exact_native(codec,&selected[0])?.clone();
                if value["type"]!=0||formation.as_ref().is_some_and(|old|old!=&value){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.16",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-43"));return Err(bad());}formation=Some(value);},
            20030=>{if selected.len()!=1||n(exact_native(codec,&selected[0])?,"is_in_combat")?!=0{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.17",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-44"));return Err(bad());}},
            10300=>{if selected.len()!=2{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.18",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-45"));return Err(bad());}for packet in selected{let value=exact_native(codec,&packet)?;
                if packet.command==10301{if !crate::login::gateway::valid_role_base(value)||value["rid"]!=role.rid||value["srv_id"]!=role.server_id||value["name"]!=role.name{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.19",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-46"));return Err(bad());}base=Some(value.clone());}
                else{if !crate::login::gateway::valid_assets(value){#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.20",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-47"));return Err(bad());}assets=Some(value.clone());}}},
            _=>return Err(bad()),
        }cursor=read.through;
    }
    if time==0||cursor!=packets.last().ok_or_else(bad)?.sequence{#[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.21",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-51"));return Err(bad());}
    if let Some(witness)=witness{
        witness.agrees_with(codec,packets)?;
        let (identity,wallet)=witness.replay(codec,role,cursor)?;
        base=Some(identity);assets=Some(wallet);
    }
    for pair in states.windows(2){if !pair[0].same_state(&pair[1],u64::from(time-start_time)){
        #[cfg(all(test,windows))]
        crate::bossrealm::cost_r3::note("legacy.domain.22",format_args!("BOSS_SNAPSHOT_COUNTDOWN terminal_elapsed={} mismatch old={:?} next={:?}",time-start_time,pair[0],pair[1]));
        #[cfg(all(test,windows))] crate::bossrealm::cost_r3::note("legacy.domain.23",format_args!("BOSS_SNAPSHOT_R2 stage=domain-line-55"));return Err(bad());}}
    #[cfg(all(test,windows))]
    crate::bossrealm::cost_r3::count("legacy.countdown.complete");
    Ok((Snapshot{state:state.ok_or_else(bad)?,assets:assets.ok_or_else(bad)?,role:base.ok_or_else(bad)?,bags,roster,roster_header:header,
        formation:formation.ok_or_else(bad)?,time,cursor},time))
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control{pub(crate) trigger:u64,pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
fn native_rewards(value:&Value)->Result<BTreeMap<u32,u64>>{
    let mut rewards=BTreeMap::<u32,u64>::new();for row in array(value,"item_rewards")?{let id=n(row,"bid")?;let count=n(row,"num")?;
        if id==0||count==0||n(row,"is_bind")?>1{return Err(bad());}let total=rewards.entry(id).or_default();*total=total.checked_add(u64::from(count)).ok_or_else(bad)?;}
    Ok(rewards)
}
fn battle(codec:&Codec,before:&Snapshot,history:&[Packet],controls:&[Control])->Result<(Packet,BTreeMap<u32,u64>)>{
    let team=before.team(&Rules::bundled()?)?;let mut initialized=None;let mut pending=BTreeMap::new();let mut control_cursor=0;let mut settlement=None;
    let actions=controls.iter().filter(|control|control.trigger>0).collect::<Vec<_>>();
    for packet in history{let value=exact_native(codec,packet)?;
        if matches!(packet.command,20001|20028){let floor=pending.remove(&packet.command).ok_or_else(bad)?;
            if packet.sequence<=floor||value["code"]!=1{return Err(bad());}continue;}
        if !matches!(packet.command,10957|20013|20027|20020|20002|20004|20006|31005){continue;}
        if packet.command!=10957&&value["combat_type"]!=111||settlement.is_some(){return Err(bad());}
        let command=match packet.command{
            20013|20027|20020=>{if !pending.is_empty(){return Err(bad());}initialized=Some(packet.sequence);
                let owned=array(value,"objects")?.iter().filter(|row|row["group"]==1&&row["owner_id"]==before.role["rid"]&&row["owner_srv_id"]==before.role["srv_id"])
                    .map(|row|n(row,"object_id")).collect::<Result<BTreeSet<_>>>()?;
                if !team.is_subset(&owned){return Err(bad());}Some(if packet.command==20013{20028}else{20001})},
            10957=>Some(10958),
            20002=>{if initialized.is_none(){return Err(bad());}Some(20019)},
            20004=>{if initialized.is_none(){return Err(bad());}Some(20005)},
            31005=>{if initialized.is_none()||!pending.is_empty(){return Err(bad());}settlement=Some(packet.clone());None},
            20006=>None,_=>None,
        };
        if let Some(command)=command{let control=actions.get(control_cursor).ok_or_else(bad)?;
            if control.trigger!=packet.sequence||control.command!=command||control.floor<packet.sequence||control.body!=control_body(codec,command)?{return Err(bad());}
            outbound(codec,command,&control.wire,&control.body)?;
            if matches!(command,20001|20028)&&pending.insert(command,control.floor).is_some(){return Err(bad());}control_cursor+=1;
        }
    }
    if actions.len()!=control_cursor{return Err(bad());}let settlement=settlement.ok_or_else(bad)?;
    let rewards=native_rewards(exact_native(codec,&settlement)?)?;Ok((settlement,rewards))
}
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack_packet:&Packet,history:&[Packet],floor:u64,controls:&[Control],skip:bool,after_reads:&[Read],before_reads:&[Read])->Result<Value>{
        #[cfg(all(test,windows))]
        let mut failure_r4=crate::bossrealm::cost_r3::failure_phase_r4("domain.delivered",ack_packet.command);

    if skip||plan.cost!=0||floor!=before.cursor||ack_packet.command!=plan.command()||history.is_empty(){return Err(bad());}
    match (before_reads.last().and_then(|r|r.push.as_ref()),after_reads.last().and_then(|r|r.push.as_ref())){
        (Some(pre),Some(post)) if pre.nonce_text()==post.nonce_text()=>{
            post.continues(pre)?;
            if history.iter().any(|p|matches!(p.command,10344|10310|10102)){return Err(bad());}
            post.agrees_with(codec,history)?;
        },
        (None,None)=>{},
        _=>return Err(bad()),
    }
    
        #[cfg(all(test,windows))]
        failure_r4.phase("history-continuity-and-raw");
let mut cursor=floor;let mut count=0;for packet in history{if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;exact_native(codec,packet)?;
        if packet.command==plan.command(){count+=1;if packet.sequence!=ack_packet.sequence||packet.body!=ack_packet.body{return Err(bad());}}}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("ack-count-cursor-and-native-day");
if count!=1||cursor!=after.cursor||after.time<before.time||crate::spending::server_day(i64::from(before.time)).ok()!=crate::spending::server_day(i64::from(after.time)).ok(){return Err(bad());}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("immutable-role-formation-roster");
if before.role!=after.role||before.formation!=after.formation||before.roster!=after.roster||before.roster_header!=after.roster_header{return Err(bad());}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("typed-ack-and-rules");
let accepted=ack(codec,ack_packet,plan.action)?;let rules=Rules::bundled()?;
    
        #[cfg(all(test,windows))]
        failure_r4.phase("asset-money-projection");
let elapsed=u64::from(after.time-before.time);let original_money=Money::parse(codec,&asset_packet(codec,&before.assets,1)?)?;let actual_money=Money::parse(codec,&asset_packet(codec,&after.assets,2)?)?;
    let mut damage=0;let mut rewards=BTreeMap::new();
    
        #[cfg(all(test,windows))]
        failure_r4.phase("state-and-reward-outcome");
if !accepted{if !before.state.same_state(&after.state,elapsed)||controls.iter().any(|c|c.trigger>0)||history.iter().any(|p|matches!(p.command,20013|20027|20020|20002|20004|31005)){return Err(bad());}}
    else{match plan.action{
        Action::Fight{..}=>{let(settlement,earned)=battle(codec,before,history,controls)?;let idle=history.iter().rev().find(|p|p.command==20030).ok_or_else(bad)?;
            damage=verify_fight(codec,&before.state,&after.state,plan.action,&settlement,&original_money,&actual_money,idle,&rules,elapsed)?;rewards=earned;},
        Action::Claim{realm}=>{if controls.iter().any(|c|c.trigger>0)||history.iter().any(|p|matches!(p.command,20013|20027|20020|20002|20004|31005)){return Err(bad());}
            verify_claim(&before.state,&after.state,plan.action,&original_money,&actual_money,&rules,elapsed)?;
            rewards=rules.realms.get(&realm).ok_or_else(bad)?.kill_reward.iter().copied().collect();},
    }}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("outbound-control-order-and-time");
let mut index=Some(before_reads.iter().rev().find_map(|read|outbound(codec,read.command,&read.wire,&read.body).ok().flatten()).ok_or_else(bad)?.0.checked_add(1).ok_or_else(bad)?);
    let mut previous_floor=floor;
    for control in controls{if control.floor<previous_floor||control.through<control.floor||control.through>cursor||control.trigger>0&&control.floor!=control.through{return Err(bad());}
        if control.trigger==0&&!matches!(control.command,1199|31000|10500..=10503|11025|11000|11211|20030|10300){return Err(bad());}
        if let Some((next,at))=outbound(codec,control.command,&control.wire,&control.body)?{
            if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||at<before.time||at>after.time{return Err(bad());}index=Some(next);}
        previous_floor=control.floor;
    }
    
        #[cfg(all(test,windows))]
        failure_r4.phase("exact-after-read-to-control-binding");
for read in after_reads{if controls.iter().filter(|control|control.trigger==0&&control.command==read.command&&control.floor==read.floor&&control.through==read.through&&control.body==read.body&&control.wire==read.wire).count()!=1{return Err(bad());}}
    
        #[cfg(all(test,windows))]
        failure_r4.phase("gross-resource-replay");
replay_resources(codec,before,after,ack_packet,history,&rewards)?;
    
        #[cfg(all(test,windows))]
        failure_r4.phase("return-success");

        #[cfg(all(test,windows))]
        failure_r4.success();
Ok(json!({"command":plan.command(),"phase":plan.phase,"temple":plan.temple,"realm":plan.temple,"boss_id":plan.boss,"done":u32::from(accepted),
        "fights":u32::from(accepted&&plan.phase==Phase::Fight),"claims":u32::from(accepted&&plan.phase==Phase::Claim),"damage":damage,
        "bought":0,"rejected":!accepted,"actualLoss":false,"partial":false,"diamondSpent":0,"goldSpent":0,"redGoldSpent":0,
        "rewards":rewards,"before":before,"after":after,"nativeSettlement":true,"grantsReplay":false}))
}
fn asset_packet(codec:&Codec,value:&Value,sequence:u64)->Result<Packet>{let body=crate::codec::encode_fields(&codec.schema.recv["10302"],value,0).map_err(|_|bad())?;
    Ok(Packet{sequence,command:10302,body:body.into(),data:Some(value.clone()),tail:Vec::new().into()})}
pub(crate) fn readonly_snapshot(codec:&Codec,packets:&[Packet],reads:&[Read])->Result<(State,u32)>{
    if reads.len()!=2||reads.iter().any(|r|r.push.is_some())||reads[0].command!=1199||reads[1].command!=31000||packets.len()>8192{return Err(bad());}
    let mut cursor=reads[0].floor;
    let mut packets=packets.iter().peekable();
    let mut at=None;
    let mut result=None;
    for read in reads {
        if read.floor!=cursor||read.through<=cursor
            ||read.body!=codec.encode(read.command,&json!({})).map_err(|_|bad())?{return Err(bad());}
        outbound(codec,read.command,&read.wire,&read.body)?;
        let mut reply=None;
        while packets.peek().is_some_and(|packet|packet.sequence<=read.through) {
            let packet=packets.next().ok_or_else(bad)?;
            if packet.sequence!=cursor.checked_add(1).ok_or_else(bad)?{return Err(bad());}
            cursor=packet.sequence;
            exact_native(codec,packet)?;
            if packet.command==read.command {
                if reply.replace(packet).is_some(){return Err(bad());}
            }else if packet.command!=10924 {
                return Err(bad());
            }
        }
        // Activity notices belong to the signed read window, but are not its reply.
        if cursor!=read.through{return Err(bad());}
        let packet=reply.ok_or_else(bad)?;
        if read.command==1199 {
            at=Some(n(exact_native(codec,packet)?,"time")?);
        }else{
            result=Some(State::parse(codec,packet,&Rules::bundled()?)?);
        }
    }
    if packets.next().is_some(){return Err(bad());}
    Ok((result.ok_or_else(bad)?,at.ok_or_else(bad)?))
}
fn updated_item(codec:&Codec,command:u16,value:&Value)->Result<Value>{
    let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|field|field.name=="item_list").ok_or_else(bad)?.fields;
    let mut item=serde_json::Map::new();for field in fields{item.insert(field.name.clone(),value.get(&field.name).ok_or_else(bad)?.clone());}
    for(key,value)in value.as_object().ok_or_else(bad)?{if key=="storage"||item.contains_key(key){continue;}
        if !matches!(key.as_str(),"gemstones"|"holy_eqm_attr")||value.as_array().is_none_or(|rows|!rows.is_empty()){return Err(bad());}}
    Ok(Value::Object(item))
}
fn replay_resources(codec:&Codec,before:&Snapshot,after:&Snapshot,ack_packet:&Packet,history:&[Packet],awards:&BTreeMap<u32,u64>)->Result<()>{
    let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
    let mut wallet=before.assets.clone();let mut bags=before.bags.clone();let mut gains=BTreeMap::<u32,u64>::new();let mut acknowledgements=0;
    let mut gain=|bid:u32,amount:u64|->Result<()>{let sum=gains.entry(bid).or_default();*sum=sum.checked_add(amount).ok_or_else(bad)?;
        if *sum>awards.get(&bid).copied().unwrap_or(0){return Err(bad());}Ok(())};
    for packet in history{let value=exact_native(codec,packet)?;
        if packet.command==ack_packet.command{acknowledgements+=1;if packet.sequence!=ack_packet.sequence||packet.body!=ack_packet.body{return Err(bad());}}
        match packet.command{
            10301=>if value!=&after.role{return Err(bad());},
            10302|10305=>{
                let updates=if packet.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(key,value)|(key.clone(),value.clone())).collect::<Vec<_>>()}
                else{let mut seen=BTreeSet::new();array(value,"assets")?.iter().map(|row|{let id=n(row,"label")?;
                    if !seen.insert(id){return Err(bad());}Ok((labels.get(&id).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<Vec<_>>>()?};
                for(key,next)in updates{let old=wallet.get(&key).and_then(Value::as_u64).ok_or_else(bad)?;let new=next.as_u64().ok_or_else(bad)?;
                    if new<old{return Err(bad());}if new>old{let id=*labels.iter().find(|(_,label)|**label==key).ok_or_else(bad)?.0;gain(id,new-old)?;}wallet[&key]=next;}
            },
            10510|10512=>{let mut ids=BTreeSet::new();for row in array(value,"item_list")?{
                let command=match n(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};let id=n(row,"id")?;
                if id==0||!ids.insert((command,id)){return Err(bad());}let next=updated_item(codec,command,row)?;let bag=bags.get_mut(&command).ok_or_else(bad)?;
                if let Some(old)=bag.items.get(&id){let quantity=n(&next,"quantity")?;let prior=n(old,"quantity")?;
                    if quantity<prior{return Err(bad());}let mut expected=old.clone();expected["quantity"]=json!(quantity);if next!=expected{return Err(bad());}gain(n(old,"base_id")?,u64::from(quantity-prior))?;}
                else{if packet.command!=10510||n(&next,"quantity")?==0{return Err(bad());}gain(n(&next,"base_id")?,u64::from(n(&next,"quantity")?))?;}
                bag.items.insert(id,next);
            }},
            10511|10350|10351|10102|10310=>return Err(bad()),
            31003=>{if value.get("num")!=Some(&json!(after.state.num))||value.get("buy_num")!=Some(&json!(after.state.buy_num)){return Err(bad());}},
            31000=>{let state=State::parse(codec,packet,&Rules::bundled()?)?;
                if !state.same_state(&after.state,u64::from(after.time-before.time)){return Err(bad());}},
            _=>{},
        }
    }
    if acknowledgements!=1||wallet!=after.assets||bags.keys().collect::<Vec<_>>()!=after.bags.keys().collect::<Vec<_>>(){return Err(bad());}
    for(command,old_bag)in &bags{let new_bag=after.bags.get(command).ok_or_else(bad)?;
        if old_bag.volume!=new_bag.volume||old_bag.open_times!=new_bag.open_times{return Err(bad());}
        for(id,old)in &old_bag.items{let next=new_bag.items.get(id).ok_or_else(bad)?;let prior=n(old,"quantity")?;let amount=n(next,"quantity")?;
            if amount<prior{return Err(bad());}let mut expected=old.clone();expected["quantity"]=json!(amount);if next!=&expected{return Err(bad());}gain(n(old,"base_id")?,u64::from(amount-prior))?;}
        for(id,row)in &new_bag.items{if !old_bag.items.contains_key(id){gain(n(row,"base_id")?,u64::from(n(row,"quantity")?))?;}}
    }
    for(bid,amount)in awards{if gains.get(bid).copied().unwrap_or(0)!=*amount{return Err(bad());}}Ok(())
}

#[cfg(test)]
#[path="bossrealm_domain_tests.rs"]
mod tests;


/// The actual native trigger and exact control wire are validated before their
/// single same-database reservation; this does not create sender authority.
pub(crate) fn validate_control(codec:&Codec,control:&Control,packet:&Packet)->Result<()>{let value=exact_native(codec,packet)?;
 let expected=match packet.command{10957=>10958,20013=>20028,20027|20020=>20001,20002=>20019,20004=>20005,_=>return Err(bad())};
 if packet.command!=10957&&value["combat_type"]!=111||control.command!=expected||control.trigger!=packet.sequence||control.floor<packet.sequence||control.through!=control.floor||control.body!=control_body(codec,control.command)?{return Err(bad());}outbound(codec,control.command,&control.wire,&control.body)?;Ok(())}
pub(crate) fn validate_owned_control(codec:&Codec,before:&Snapshot,control:&Control,packet:&Packet)->Result<()>{validate_control(codec,control,packet)?;if matches!(packet.command,20013|20020|20027){let value=exact_native(codec,packet)?;let team=before.team(&Rules::bundled()?)?;let owned=array(value,"objects")?.iter().filter(|row|row["group"]==1&&row["owner_id"]==before.role["rid"]&&row["owner_srv_id"]==before.role["srv_id"]).map(|row|n(row,"object_id")).collect::<Result<BTreeSet<_>>>()?;if !team.is_subset(&owned){return Err(bad());}}Ok(())}

pub(crate) fn control_body(codec:&Codec,command:u16)->Result<Vec<u8>>{let values=match command{10958=>json!({"combat_msg":"[fight_type:111]"}),20001|20028|20019|20005=>json!({}),_=>return Err(bad())};codec.encode(command,&values).map_err(|_|bad())}
