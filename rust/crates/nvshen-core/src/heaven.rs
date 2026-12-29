//! Heaven's actual free rewards/prayer/three-star sweep owner; no generic writer.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
pub(crate) use crate::login::service::heaven_service::DailyHeavenFacts;
pub(crate) use crate::usegift::{Read,outbound};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"天界副本原生状态、身份或免费奖励未确认".into()}
fn n(v:&Value,k:&str)->Result<u32>{v.get(k).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
fn arr<'a>(v:&'a Value,k:&str)->Result<&'a Vec<Value>>{v.get(k).and_then(Value::as_array).ok_or_else(bad)}
fn native<'a>(codec:&Codec,p:&'a Packet)->Result<&'a Value>{let bundled=Codec::bundled().map_err(|_|bad())?;
    if codec.schema.recv.get(&p.command.to_string())!=bundled.schema.recv.get(&p.command.to_string()){return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,p).map_err(|_|bad())}
fn pairs(v:&Value)->Result<BTreeMap<u32,u64>>{let mut out=BTreeMap::new();for pair in v.as_array().ok_or_else(bad)?{let pair=pair.as_array().ok_or_else(bad)?;
    if pair.len()!=2{return Err(bad());}let id=pair[0].as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or_else(bad)?;
    let qty=pair[1].as_u64().filter(|n|*n>0).ok_or_else(bad)?;if out.insert(id,qty).is_some(){return Err(bad());}}
    if out.is_empty(){return Err(bad());}Ok(out)}
/// Route comes from the saved invocation, never from a result/JSON sender claim.
#[derive(Clone,Copy,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub(crate) enum Route{#[default]Heaven,Ruins}
impl Route{pub(crate) fn key(self)->&'static str{match self{Self::Heaven=>"heaven",Self::Ruins=>"heavenruins"}}pub(crate) fn label(self)->&'static str{match self{Self::Heaven=>"天界副本",Self::Ruins=>"遺跡探索"}}fn claim_key(self)->&'static str{match self{Self::Heaven=>"claim",Self::Ruins=>"claim_award"}}fn is_heaven(&self)->bool{*self==Self::Heaven}}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options{#[serde(default,skip_serializing_if="Route::is_heaven")]route:Route,saved:Value,derived:Option<Value>,pub(crate) dry:bool,pub(crate) claim:bool,pub(crate) progress:bool,
    pub(crate) draw:bool,pub(crate) sweep:bool,pub(crate) max_claim:u32,pub(crate) max_draw:u32,pub(crate) max_sweep:u32}
impl Options{
    pub(crate) fn parse(saved:Option<&Value>)->Result<Self>{Self::replay(saved.unwrap_or(&Value::Null),None)}
    pub(crate) fn replay(saved:&Value,derived:Option<&Value>)->Result<Self>{Self::replay_for_route(saved,derived,Route::Heaven)}
    pub(crate) fn parse_for_route(saved:Option<&Value>,route:Route)->Result<Self>{Self::replay_for_route(saved.unwrap_or(&Value::Null),None,route)}
    pub(crate) fn replay_for_route(saved:&Value,derived:Option<&Value>,route:Route)->Result<Self>{let empty=serde_json::Map::new();let original=if saved.is_null(){&empty}else{saved.as_object().ok_or_else(bad)?};
        if route==Route::Ruins{if derived.is_some(){return Err("Ruins has no original DAILY route".into());}for key in ["claim","claim_award","claim_progress","free_draw","sweep","dry_run","buy_count","do_challenge"]{if original.get(key).is_some_and(|v|!v.is_boolean()){return Err(bad());}}}
        let mut effective=original.clone();if let Some(derived)=derived{let target=derived.as_object().ok_or_else(bad)?;let rules=Rules::bundled()?;
            for(key,value)in rules.0["dailyOverlay"].as_object().ok_or_else(bad)?{if target.get(key)!=Some(value){return Err(bad());}effective.insert(key.clone(),value.clone());}
            if &effective!=target{return Err(bad());}}
        let flag=|key:&str,default:bool|effective.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
        let cap=|key:&str,default:u32,maximum:u32|effective.get(key).map_or(Ok(default),|v|v.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n<=maximum).ok_or_else(bad));
        let dry=flag("dry_run",false)?;if !dry&&(flag("buy_count",false)?||flag("do_challenge",false)?){return Err("天界副本新关挑战与购买按原任务留在游戏内操作；未自动发包".into());}
        // The normal heaven route uses claim, while the distinct heavenruins alias uses claim_award.
        Ok(Self{route,saved:saved.clone(),derived:derived.cloned(),dry,claim:flag(route.claim_key(),true)?,progress:flag("claim_progress",true)?,
            draw:flag("free_draw",true)?,sweep:flag("sweep",false)?,max_claim:cap("max_claim",144,200)?,max_draw:cap("max_draw",2,6)?,max_sweep:cap("max_sweep",3,20)?})}
    pub(crate) fn complete_daily(saved:&Value)->Result<Self>{let mut derived=if saved.is_null(){json!({})}else{saved.clone()};
        if !derived.is_object(){return Err(bad());}for(key,value)in Rules::bundled()?.0["dailyOverlay"].as_object().ok_or_else(bad)?{derived[key]=value.clone();}
        Self::replay(saved,Some(&derived))}
    pub(crate) fn route(&self)->Route{self.route}
    pub(crate) fn saved(&self)->&Value{&self.saved}
    pub(crate) fn derived(&self)->Option<&Value>{self.derived.as_ref()}
    pub(crate) fn writes(&self)->bool{!self.dry&&((self.claim||self.progress)&&self.max_claim>0||self.draw&&self.max_draw>0||self.sweep&&self.max_sweep>0)}
}
#[derive(Clone)]
pub(crate) struct Rules(Value);
impl Rules{
    pub(crate) fn bundled()->Result<&'static Self>{
        static RULES:std::sync::OnceLock<Result<Rules>>=std::sync::OnceLock::new();
        RULES.get_or_init(||Self::parse(serde_json::from_str(include_str!("../../../data/heaven-native-rules.json")).map_err(|_|bad())?))
            .as_ref().map_err(Clone::clone)
    }
    fn parse(value:Value)->Result<Self>{if value["schema"]!=1||value["dailyCount"]!=2||value["purchaseLimit"]!=2||value["chapters"].as_object().is_none_or(|v|v.is_empty())
        ||value["groups"].as_object().is_none_or(|v|v.keys().map(String::as_str).collect::<BTreeSet<_>>()!=BTreeSet::from(["1","2"]))
        ||value["commands"]!=json!({"chapter":25215,"progress":25231,"draw":25217,"sweep":25208}){return Err(bad());}
        let mut dungeons=BTreeSet::new();for(chapter,row)in value["chapters"].as_object().ok_or_else(bad)?{let id=chapter.parse::<u32>().ok().filter(|n|*n>0).ok_or_else(bad)?;
            let stages=row["stages"].as_object().filter(|v|!v.is_empty()).ok_or_else(bad)?;for(order,stage)in stages{if n(stage,"id")?!=id||n(stage,"order")?.to_string()!=*order||n(stage,"dungeon")?==0
                ||!dungeons.insert(n(stage,"dungeon")?)||stage["starIds"]!=json!([1,2,3]){return Err(bad());}pairs(&stage["reward"])?;}
            let awards=row["awards"].as_object().ok_or_else(bad)?;if awards.keys().map(String::as_str).collect::<BTreeSet<_>>()!=BTreeSet::from(["1","2","3"]){return Err(bad());}
            for(key,award)in awards{if n(award,"id")?.to_string()!=*key||n(award,"stars")?==0||n(award,"stars")? as usize>stages.len()*3{return Err(bad());}pairs(&award["reward"])?;}}
        for group in [1,2]{let row=&value["groups"][group.to_string()];if n(row,"id")?!=group||row["free"]!=1||row["wishSlots"]!=4||arr(row,"tokens")?.is_empty(){return Err(bad());}
            let awards=value["prayerAwards"][group.to_string()].as_object().ok_or_else(bad)?;if awards.len()!=4{return Err(bad());}let mut previous=0;for id in 1..=4{let r=&awards[&id.to_string()];
                if n(r,"id")?!=id||n(r,"threshold")?<=previous{return Err(bad());}previous=n(r,"threshold")?;pairs(&r["reward"])?;}}
        Ok(Self(value))}
    pub(crate) fn chapter(&self,id:u32)->Result<&Value>{self.0["chapters"].get(id.to_string()).ok_or_else(bad)}
}
pub(crate) fn state(value:&Value,rules:&Rules)->Result<Value>{let mut value=value.clone();if n(&value,"count")?>4||n(&value,"buy_count")?>2{return Err(bad());}
    let max=n(&value,"max_dun_id")?;if max>0&&!rules.0["chapters"].as_object().ok_or_else(bad)?.values().any(|r|r["stages"].as_object().is_some_and(|s|s.values().any(|v|v["dungeon"]==max))){return Err(bad());}
    let mut ids=BTreeSet::new();for row in arr(&value,"chapter_info")?{let id=n(row,"id")?;let rule=rules.chapter(id)?;
        if !ids.insert(id)||n(row,"is_finish")?>2||n(row,"all_star")? as usize>rule["stages"].as_object().ok_or_else(bad)?.len()*3{return Err(bad());}
        let mut awards=BTreeSet::new();for award in arr(row,"award_info")?{let id=n(award,"id")?;let flag=n(award,"flag")?;if !(1..=3).contains(&id)||!awards.insert(id)||flag>2
            ||flag>0&&n(row,"all_star")?<n(&rule["awards"][id.to_string()],"stars")?{return Err(bad());}}
        if awards!=BTreeSet::from([1,2,3]){return Err(bad());}}
    for row in value["chapter_info"].as_array_mut().ok_or_else(bad)?{row["award_info"].as_array_mut().ok_or_else(bad)?.sort_by_key(|v|v["id"].as_u64());}
    value["chapter_info"].as_array_mut().ok_or_else(bad)?.sort_by_key(|v|v["id"].as_u64());Ok(value)}
pub(crate) fn detail(value:&Value,chapter:u32,rules:&Rules)->Result<Value>{let mut value=value.clone();if n(&value,"id")?!=chapter{return Err(bad());}let rule=rules.chapter(chapter)?;
    let mut ids=BTreeSet::new();let mut total=0u32;for row in arr(&value,"dun_info")?{let id=n(row,"id")?;let stage=rule["stages"].get(id.to_string()).ok_or_else(bad)?;
        if !ids.insert(id)||n(row,"state")?>2||n(row,"star")?>3{return Err(bad());}let mut stars=BTreeSet::new();let mut got=0;
        for flag in arr(row,"star_info")?{let id=n(flag,"star_id")?;let flag=n(flag,"flag")?;if !arr(stage,"starIds")?.contains(&json!(id))||!stars.insert(id)||flag>1{return Err(bad());}got+=flag;}
        if got!=n(row,"star")?{return Err(bad());}total=total.checked_add(got).ok_or_else(bad)?;}
    if total!=n(&value,"all_star")?{return Err(bad());}for row in value["dun_info"].as_array_mut().ok_or_else(bad)?{row["star_info"].as_array_mut().ok_or_else(bad)?.sort_by_key(|v|v["star_id"].as_u64());}
    value["dun_info"].as_array_mut().ok_or_else(bad)?.sort_by_key(|v|v["id"].as_u64());Ok(value)}
pub(crate) fn prayer(value:&Value,rules:&Rules)->Result<Value>{let mut value=value.clone();let mut groups=BTreeSet::new();for row in arr(&value,"recruit_list")?{let group=n(row,"group_id")?;
    if !(1..=2).contains(&group)||!groups.insert(group)||n(row,"is_open")?>1||n(row,"free_times")?>1{return Err(bad());}for key in ["reset_time","baodi_count","all_award_count","day_count"]{n(row,key)?;}
    let mut positions=BTreeSet::new();for wish in arr(row,"lucky_holy_eqm")?{let pos=n(wish,"pos")?;if !(1..=4).contains(&pos)||!positions.insert(pos){return Err(bad());}n(wish,"lucky_holy_eqm")?;}
    let mut awards=BTreeSet::new();for award in arr(row,"do_awards")?{let id=n(award,"award_id")?;if rules.0["prayerAwards"][group.to_string()].get(id.to_string()).is_none()||!awards.insert(id){return Err(bad());}}}
    for row in value["recruit_list"].as_array_mut().ok_or_else(bad)?{row["lucky_holy_eqm"].as_array_mut().ok_or_else(bad)?.sort_by_key(|r|r["pos"].as_u64());row["do_awards"].as_array_mut().ok_or_else(bad)?.sort_by_key(|r|r["award_id"].as_u64());}
    value["recruit_list"].as_array_mut().ok_or_else(bad)?.sort_by_key(|r|r["group_id"].as_u64());Ok(value)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag{volume:u32,open_times:u32,items:BTreeMap<u32,Value>}
impl Bag{fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self>{let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();for p in packets{let value=native(codec,p)?;
    if p.command==command{if header.is_some(){return Err(bad());}header=Some((n(value,"volume")?,n(value,"open_times")?));}
    else if !matches!((command,p.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(p.body.to_vec()){return Err(bad());}
    let mut local=BTreeSet::new();for row in arr(value,"item_list")?{let id=n(row,"id")?;if id==0||n(row,"base_id")?==0||!local.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}n(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}}
    let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{volume,open_times,items})}
    fn totals(&self)->Result<BTreeMap<u32,u64>>{let mut out=BTreeMap::<u32,u64>::new();for row in self.items.values(){let v=out.entry(n(row,"base_id")?).or_default();*v=v.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(bad)?;}out.retain(|_,n|*n>0);Ok(out)}}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot{pub(crate) heaven:Value,pub(crate) prayer:Value,pub(crate) role:Value,pub(crate) assets:Value,
    bags:BTreeMap<u16,Bag>,pub(crate) details:BTreeMap<u32,Value>,pub(crate) now:u32}
impl Snapshot{
    pub(crate) fn evidence(&self)->Value{json!(self)}
    pub(crate) fn balance(&self,_:&Plan)->Result<u32>{n(&self.assets,"gold")}
    pub(crate) fn sweep_chapters(&self)->Result<Vec<u32>>{Ok(arr(&self.heaven,"chapter_info")?.iter().rev().filter(|r|r["all_star"].as_u64().is_some_and(|n|n>=3)).map(|r|n(r,"id")).collect::<Result<Vec<_>>>()?)}
    pub(crate) fn target(&self)->Result<Option<(u32,u32)>>{for chapter in self.sweep_chapters()?{let Some(detail)=self.details.get(&chapter)else{return Err("天界副本三星关卡明细尚未完整读取".into());};if let Some(row)=arr(detail,"dun_info")?.iter().rev().find(|r|r["state"]==2&&r["star"]==3){return Ok(Some((chapter,n(row,"id")?)));}}Ok(None)}
    pub(crate) fn plan(&self,options:&Options,progress:&Progress)->Result<Option<Plan>>{if !options.writes(){return Ok(None);}let rules=Rules::bundled()?;
        let mut result=available_reward(&self.heaven,&self.prayer,options,progress,rules)?;
        if result.is_none()&&options.sweep&&progress.sweeps<options.max_sweep&&n(&self.heaven,"count")?>0{let(chapter,id)=self.target()?.ok_or("天界副本没有已确认三星扫荡关卡，未挑战新关")?;result=Some((Phase::Sweep,chapter,id,0,pairs(&rules.chapter(chapter)?["stages"][id.to_string()]["reward"])?));}
        Ok(result.map(|(phase,chapter,id,group,rewards)|Plan{phase,chapter,id,group,cost:0,rewards,progress:progress.clone()}))}
}
type RewardPlan=(Phase,u32,u32,u32,BTreeMap<u32,u64>);
fn available_reward(heaven:&Value,prayer:&Value,options:&Options,progress:&Progress,rules:&Rules)->Result<Option<RewardPlan>> {
        let mut result=None;if options.claim&&progress.claims.checked_add(progress.progress).ok_or_else(bad)?<options.max_claim{for row in arr(heaven,"chapter_info")?{if let Some(award)=arr(row,"award_info")?.iter().find(|r|r["flag"]==1){let chapter=n(row,"id")?;let id=n(award,"id")?;result=Some((Phase::Chapter,chapter,id,0,pairs(&rules.chapter(chapter)?["awards"][id.to_string()]["reward"])?));break;}}}
        if result.is_none()&&options.progress&&progress.claims.checked_add(progress.progress).ok_or_else(bad)?<options.max_claim{for row in arr(prayer,"recruit_list")?{if row["is_open"]!=1{continue;}let group=n(row,"group_id")?;for id in 1..=4{let rule=&rules.0["prayerAwards"][group.to_string()][id.to_string()];
            if n(row,"all_award_count")?>=n(rule,"threshold")?&&!arr(row,"do_awards")?.iter().any(|r|r["award_id"]==id){result=Some((Phase::Progress,0,id,group,pairs(&rule["reward"])?));break;}}if result.is_some(){break;}}}
        if result.is_none()&&options.draw&&progress.draws<options.max_draw{for row in arr(prayer,"recruit_list")?.iter().rev(){let group=n(row,"group_id")?;if row["is_open"]==1&&row["free_times"]==1&&!progress.groups.contains(&group){result=Some((Phase::Draw,0,0,group,BTreeMap::new()));break;}}}
        Ok(result)
}

pub(crate) fn daily_empty(heaven:&Value,prayer:&Value,options:&Options)->Result<bool> {
    let rules=Rules::bundled()?;
    Ok(options.writes() && n(heaven,"count")?==0
        && available_reward(heaven,prayer,options,&Progress::default(),rules)?.is_none())
}

// Read-only terminal evidence. Never construct a Snapshot or a write permit
// from these panels: neither the inventory nor the wallet was requested.
pub(crate) fn daily_empty_at(codec:&Codec, packets:&[Packet], reads:&[Read], options:&Options)->Result<Option<u32>> {
    if reads.len()!=4 || packets.is_empty() {return Err(bad());}
    let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;
    let mut index=None::<u32>;
    let mut at=0;
    let mut panels=Vec::new();
    let mut packets=packets.iter();
    for (read,command) in reads.iter().zip([1199,25200,25219,1199]) {
        if read.command!=command || read.floor<cursor || read.through<=read.floor
            || read.body!=codec.encode(command,&json!({})).map_err(|_|bad())? {return Err(bad());}
        let signature=outbound(codec,command,&read.wire,&read.body)?;
        if let Some((next,sent))=signature {
            if index.is_some_and(|i|i.checked_add(1)!=Some(next)) || at>0 && (sent<at||sent-at>=9) {return Err(bad());}
            index=Some(next);
        }
        let mut reply=None;
        while cursor<read.through {
            let packet=packets.next().ok_or_else(bad)?;
            cursor=cursor.checked_add(1).ok_or_else(bad)?;
            if packet.sequence!=cursor {return Err(bad());}
            let value=native(codec,packet)?;
            if cursor<=read.floor {
                if !background_push(packet.command) {return Err(bad());}
                continue;
            }
            if packet.command==command {
                if reply.replace(value).is_some(){return Err(bad());}
            } else if matches!(packet.command,1199|10102|10301|10310|25200..=25231) {
                return Err(bad());
            }
        }
        let value=reply.ok_or_else(bad)?;
        if command==1199 {
            let now=n(value,"time")?;
            let (_,sent)=signature.ok_or_else(bad)?;
            if now<at || now.abs_diff(sent)>6 || sent>now.saturating_add(1)
                || (at>0 && crate::spending::server_day(i64::from(now)).ok()!=crate::spending::server_day(i64::from(at)).ok()) {
                return Err(bad());
            }
            at=now;
        } else {panels.push(value);}
    }
    if packets.next().is_some() || at==0 {return Err(bad());}
    let rules=Rules::bundled()?;
    Ok(daily_empty(&state(panels[0],rules)?,&prayer(panels[1],rules)?,options)?.then_some(at))
}

// Pushes received while waiting for a clock turn are not replies. Keep them
// in the original history, outside both requests' response windows.
fn background_push(command:u16)->bool {
    matches!(command,13017|12742|10305)
}

#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress{pub(crate) claims:u32,pub(crate) progress:u32,pub(crate) draws:u32,pub(crate) sweeps:u32,pub(crate) groups:BTreeSet<u32>}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase{Chapter,Progress,Draw,Sweep}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan{pub(crate) phase:Phase,pub(crate) chapter:u32,pub(crate) id:u32,pub(crate) group:u32,pub(crate) cost:u32,rewards:BTreeMap<u32,u64>,pub(crate) progress:Progress}
impl Plan{
    pub(crate) fn command(&self)->u16{match self.phase{Phase::Chapter=>25215,Phase::Progress=>25231,Phase::Draw=>25217,Phase::Sweep=>25208}}
    pub(crate) fn values(&self)->Value{match self.phase{Phase::Chapter=>json!({"id":self.chapter,"award_id":self.id}),Phase::Progress=>json!({"group_id":self.group,"id":self.id}),Phase::Draw=>json!({"group_id":self.group,"times":1,"recruit_type":1}),Phase::Sweep=>json!({"id":self.chapter,"order_id":self.id})}}
    pub(crate) fn category(&self)->&'static str{"other"}
    pub(crate) fn clock_valid(&self,_:i64)->bool{self.cost==0}
    pub(crate) fn allowed(&self,before:&Snapshot,options:&Options)->Result<()>{if before.plan(options,&self.progress)?.as_ref()!=Some(self){return Err(bad());}Ok(())}
}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)>{if packets.is_empty()||packets.len()>8192||reads.len()<9||reads.len()>59{return Err(bad());}
    let rules=Rules::bundled()?;let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let floor=cursor;let mut bytes=0usize;for p in packets{if cursor.checked_add(1)!=Some(p.sequence){return Err(bad());}native(codec,p)?;cursor=p.sequence;bytes=bytes.checked_add(p.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(bad)?;}
    let mut index=None;let mut time=0;let mut heaven=None;let mut prayer_value=None;let mut role_value=None;let mut assets=None;let mut bags=BTreeMap::new();let mut details=BTreeMap::new();cursor=floor;
    let mut expected=vec![1199,25200,25219];expected.extend(reads.iter().skip(3).take_while(|r|r.command==25201).map(|_|25201));
    // Old canonical rows retain their exact original layout and clock rule.
    // New rows contain both real resource-boundary refresh windows.
    let refreshed=reads.len()==expected.len()+8;
    expected.extend(if refreshed{vec![1199,10500,10501,1199,10502,10503,10300,1199]}else{vec![10500,10501,10502,10503,10300,1199]});
    if expected.len()!=reads.len(){return Err(bad());}
    for(read,command)in reads.iter().zip(expected){let values=if command==25201{let parsed=codec.schema.send.get("25201").ok_or_else(bad)?;let _=parsed;let candidate=packets.iter().find(|p|p.command==25201&&p.sequence>read.floor&&p.sequence<=read.through).ok_or_else(bad)?;json!({"id":n(native(codec,candidate)?,"id")?})}else{json!({})};
        if read.command!=command||read.floor<cursor||read.through<=read.floor||read.body!=codec.encode(command,&values).map_err(|_|bad())?{return Err(bad());}
        if read.floor>cursor {
            if !refreshed || command!=1199 || packets.iter().any(|p|p.sequence>cursor&&p.sequence<=read.floor&&!background_push(p.command)) {return Err(bad());}
            cursor=read.floor;
        }
        let signature=outbound(codec,command,&read.wire,&read.body)?;
        if let Some((next,signed_at))=signature{if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||time>0&&(signed_at<time||!(refreshed&&command==1199)&&signed_at>=time.checked_add(9).ok_or_else(bad)?){return Err(bad());}index=Some(next);}
        let rows=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).cloned().collect::<Vec<_>>();let related=|c|match command{10300=>matches!(c,10301|10302),10500=>matches!(c,10500|10504),10501=>matches!(c,10501|10505),_=>c==command};
        if rows.last().is_none_or(|p|p.sequence!=read.through)||rows.iter().any(|p|matches!(p.command,1199|25200|25201|25219|10500..=10505|10301|10302)&&!related(p.command)||matches!(p.command,10102|10310)){return Err(bad());}
        let selected=rows.iter().filter(|p|related(p.command)).cloned().collect::<Vec<_>>();match command{
            1199=>{if selected.len()!=1{return Err(bad());}let now=n(native(codec,&selected[0])?,"time")?;if now<time{return Err(bad());}
                if refreshed{let(_,sent)=signature.ok_or_else(bad)?;if u64::from(sent)>u64::from(now)+1||u64::from(now)>u64::from(sent)+6||time>0&&(crate::spending::server_day(i64::from(now)).ok()!=crate::spending::server_day(i64::from(time)).ok()||crate::spending::server_day(i64::from(sent)).ok()!=crate::spending::server_day(i64::from(time)).ok()){return Err(bad());}}time=now;},
            25200=>{if selected.len()!=1{return Err(bad());}heaven=Some(state(native(codec,&selected[0])?,rules)?);},
            25219=>{if selected.len()!=1{return Err(bad());}prayer_value=Some(prayer(native(codec,&selected[0])?,rules)?);},
            25201=>{if selected.len()!=1{return Err(bad());}let id=n(&values,"id")?;let value=detail(native(codec,&selected[0])?,id,rules)?;let source=heaven.as_ref().ok_or_else(bad)?;
                let chapter=arr(source,"chapter_info")?.iter().find(|r|r["id"]==id).ok_or_else(bad)?;if chapter["all_star"]!=value["all_star"]||details.insert(id,value).is_some(){return Err(bad());}},
            10500..=10503=>{bags.insert(command,Bag::observe(codec,command,&selected)?);},
            10300=>{if selected.len()!=2{return Err(bad());}for p in selected{let value=native(codec,&p)?;if p.command==10301{if !crate::login::gateway::valid_role_base(value)||value["rid"]!=role.rid||value["srv_id"]!=role.server_id||value["name"]!=role.name{return Err(bad());}role_value=Some(value.clone());}else{if !crate::login::gateway::valid_assets(value){return Err(bad());}assets=Some(value.clone());}}},_=>return Err(bad())}cursor=read.through;}
    if time==0||packets.last().map(|p|p.sequence)!=Some(cursor){return Err(bad());}let result=Snapshot{heaven:heaven.ok_or_else(bad)?,prayer:prayer_value.ok_or_else(bad)?,role:role_value.ok_or_else(bad)?,assets:assets.ok_or_else(bad)?,bags,details,now:time};
    let mut visited=Vec::new();for id in result.sweep_chapters()?{let value=result.details.get(&id).ok_or_else(bad)?;visited.push(id);if arr(value,"dun_info")?.iter().any(|r|r["state"]==2&&r["star"]==3){break;}}
    if visited.into_iter().collect::<BTreeSet<_>>()!=result.details.keys().copied().collect(){return Err(bad());}
    let asset_anchor=packets.iter().find(|p|p.command==10302).ok_or_else(bad)?.sequence;
    if packets.iter().any(|p|p.command==10305&&p.sequence>asset_anchor||matches!(p.command,10510..=10512)&&result.bags.keys().any(|command|packets.iter().find(|b|b.command==*command).is_some_and(|b|p.sequence>b.sequence))){return Err(bad());}
    Ok((result,time))}
pub(crate) fn recheck_free_sweep(before:&Snapshot,plan:&Plan,ack:Option<&Packet>,packets:&[Packet])->Result<()>{
    let codec=Codec::bundled().map_err(|_|bad())?;
    let [panel,bag @ ..,last,wallet,clock]=packets else{return Err(bad())};
    if panel.command!=25200 || last.command!=25200 || wallet.command!=10302 || clock.command!=1199
        || plan.phase!=Phase::Sweep || plan.cost!=0 || packets.windows(2).any(|w|w[0].sequence>=w[1].sequence){return Err(bad());}
    let now=n(native(codec,clock)?,"time")?;
    let rules=Rules::bundled()?;
    let mut expected=before.heaven.clone();
    let count=n(&expected,"count")?.checked_sub(1).ok_or_else(bad)?;
    expected["count"]=json!(count);
    if now<before.now || crate::spending::server_day(i64::from(now)).ok()!=crate::spending::server_day(i64::from(before.now)).ok()
        ||state(native(codec,panel)?,rules)?!=expected || state(native(codec,last)?,rules)?!=expected{return Err(bad());}
    if let Some(ack)=ack {
        let reply=native(codec,ack)?;
        if ack.command!=25208||reply["count"]!=count||reply["code"]!=1{return Err(bad());}
    }
    let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
    let mut totals=before.bags.get(&10500).ok_or_else(bad)?.totals()?;
    let mut assets=before.assets.clone();
    for (bid,qty) in &plan.rewards {
        if let Some(label)=labels.get(bid) {
            assets[label]=json!(u64::from(n(&assets,label)?).checked_add(*qty).ok_or_else(bad)?);
        }else{
            let slot=totals.entry(*bid).or_default();
            *slot=slot.checked_add(*qty).ok_or_else(bad)?;
        }
    }
    if native(codec,wallet)?!=&assets || Bag::observe(codec,10500,bag)?.totals()?!=totals{return Err(bad());}
    Ok(())
}
pub(crate) fn recheck_free_draw(before:&Snapshot,plan:&Plan,ack:&Packet,packets:&[Packet])->Result<()>{
    let codec=Codec::bundled().map_err(|_|bad())?;
    let [panel,bag @ ..,last,clock]=packets else{return Err(bad())};
    if panel.command!=25219||last.command!=25219||clock.command!=1199||plan.phase!=Phase::Draw||plan.cost!=0
        ||packets.windows(2).any(|w|w[0].sequence>=w[1].sequence){return Err(bad());}
    let now=n(native(codec,clock)?,"time")?;
    let rules=Rules::bundled()?;
    let mut after=before.clone();
    after.prayer=prayer(native(codec,panel)?,&rules)?;
    if now<before.now || crate::spending::server_day(i64::from(now)).ok()!=crate::spending::server_day(i64::from(before.now)).ok()
        || after.prayer!=prayer(native(codec,last)?,&rules)? || expected_prayer(before,plan,&after)?!=after.prayer{
        return Err("祈祷免费次数或累计进度不符".into());
    }
    let reply=native(codec,ack)?;
    if ack.command!=25217||reply["group_id"]!=plan.group||reply["times"]!=1||reply["recruit_type"]!=1
        ||arr(reply,"rewards")?.is_empty(){return Err(bad());}
    let mut expected=before.bags.get(&10500).ok_or_else(bad)?.totals()?;
    for item in arr(reply,"rewards")? {
        let bid=n(item,"base_id")?;
        let qty=n(item,"num")?;
        if bid==0||qty==0||n(item,"id")?!=0{return Err(bad());}
        let count=expected.entry(bid).or_default();
        *count=count.checked_add(u64::from(qty)).ok_or_else(bad)?;
    }
    if Bag::observe(codec,10500,bag)?.totals()?!=expected{return Err("天界祈祷背包奖励不符".into());}
    Ok(())
}
fn expected_prayer(before:&Snapshot,plan:&Plan,after:&Snapshot)->Result<Value>{
    if !matches!(plan.phase,Phase::Progress|Phase::Draw){return Ok(before.prayer.clone());}
    let rules=Rules::bundled()?;let mut expected=before.prayer.clone();let row=expected["recruit_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|r|r["group_id"]==plan.group).ok_or_else(bad)?;
    match plan.phase{Phase::Progress=>{row["do_awards"].as_array_mut().ok_or_else(bad)?.push(json!({"award_id":plan.id}));row["do_awards"].as_array_mut().ok_or_else(bad)?.sort_by_key(|r|r["award_id"].as_u64());
        let cycle=n(&rules.0["prayerAwards"][plan.group.to_string()]["4"],"threshold")?;if arr(row,"do_awards")?.len()==4&&n(row,"all_award_count")?>=cycle{row["all_award_count"]=json!(n(row,"all_award_count")?-cycle);row["do_awards"]=json!([]);}},
        Phase::Draw=>{let fresh=arr(&after.prayer,"recruit_list")?.iter().find(|r|r["group_id"]==plan.group).ok_or_else(bad)?;if row["is_open"]!=1||row["free_times"]!=1{return Err(bad());}
            row["free_times"]=json!(0);row["all_award_count"]=json!(n(row,"all_award_count")?.checked_add(1).ok_or_else(bad)?);row["baodi_count"]=fresh["baodi_count"].clone();
            if expected==after.prayer{return Ok(expected);}let now=u64::from(before.now);let midnight=((now+28800)/86400+1)*86400-28800;
            let row=expected["recruit_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|r|r["group_id"]==plan.group).ok_or_else(bad)?;if u64::from(n(row,"reset_time")?)>now{return Err(bad());}row["reset_time"]=json!(midnight);
            if expected==after.prayer{return Ok(expected);}for row in expected["recruit_list"].as_array_mut().ok_or_else(bad)?{if row["group_id"]!=plan.group&&row["free_times"]==1&&u64::from(n(row,"reset_time")?)<=now{row["free_times"]=json!(0);row["reset_time"]=json!(midnight);}}},_=>{}}
    Ok(expected)}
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
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],floor:u64)->Result<Value>{let rules=Rules::bundled()?;if ack.command!=plan.command()||ack.sequence<=floor||history.is_empty()||plan.cost!=0{return Err(bad());}
    let mut cursor=floor;let mut found=0;for p in history{if cursor.checked_add(1)!=Some(p.sequence){return Err(bad());}native(codec,p)?;cursor=p.sequence;if p.command==plan.command(){found+=1;if p.sequence!=ack.sequence||p.body!=ack.body{return Err(bad());}}}
    if found!=1||after.now<before.now||crate::spending::server_day(i64::from(before.now)).ok()!=crate::spending::server_day(i64::from(after.now)).ok()||before.role!=after.role||before.details!=after.details{return Err(bad());}
    let reply=native(codec,ack)?;let rejected=match plan.phase{Phase::Draw=>false,Phase::Progress=>match n(reply,"flag")?{0=>true,1=>false,_=>return Err(bad())},_=>match n(reply,"code")?{0=>true,1=>false,_=>return Err(bad())}};
    let mut heaven=before.heaven.clone();let mut expected_rewards=if rejected{BTreeMap::new()}else{plan.rewards.clone()};
    if !rejected{match plan.phase{
        Phase::Chapter=>{if reply["id"]!=plan.chapter{return Err(bad());}let row=heaven["chapter_info"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|r|r["id"]==plan.chapter).ok_or_else(bad)?;
            let award=row["award_info"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|r|r["id"]==plan.id).ok_or_else(bad)?;if award["flag"]!=1{return Err(bad());}award["flag"]=json!(2);let mut flags=arr(reply,"award_info")?.clone();flags.sort_by_key(|r|r["id"].as_u64());if row["award_info"]!=json!(flags){return Err(bad());}},
        Phase::Sweep=>{let count=n(&before.heaven,"count")?.checked_sub(1).ok_or_else(bad)?;if reply["count"]!=count{return Err(bad());}heaven["count"]=json!(count);},
        Phase::Draw=>{if reply["group_id"]!=plan.group||reply["times"]!=1||reply["recruit_type"]!=1{return Err(bad());}
            let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;let mut ids=BTreeSet::new();
            for row in arr(reply,"rewards")?{let id=n(row,"id")?;let bid=n(row,"base_id")?;let amount=n(row,"num")?;
            if bid==0||amount==0||!ids.insert((id,bid)){return Err(bad());}let total=expected_rewards.entry(bid).or_default();*total=total.checked_add(u64::from(amount)).ok_or_else(bad)?;
            // Native asset rewards use id0; actual instance rewards retain a
            // positive physical inventory ID and exact per-instance quantity.
            if labels.contains_key(&bid){if id!=0{return Err(bad());}continue;}
            if id==0 && before.bags.get(&10500).is_some_and(|bag|bag.items.values().any(|r|r["base_id"]==bid)){continue;}
            if id==0{return Err(bad());}let old=before.bags.values().filter_map(|b|b.items.get(&id)).collect::<Vec<_>>();let new=after.bags.values().filter_map(|b|b.items.get(&id)).collect::<Vec<_>>();if old.len()>1||new.len()!=1||new[0]["base_id"]!=bid
                ||n(new[0],"quantity")?.checked_sub(old.first().map_or(Ok(0),|v|n(v,"quantity"))?)!=Some(amount){return Err(bad());}}if expected_rewards.is_empty(){return Err(bad());}},Phase::Progress=>{}}}
    if heaven!=after.heaven||if rejected{before.prayer!=after.prayer}else{expected_prayer(before,plan,after)?!=after.prayer}{return Err(bad());}
    let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;let mut assets=before.assets.clone();let mut item_rewards=BTreeMap::new();
    for(id,qty)in &expected_rewards{if let Some(label)=labels.get(id){if *id==15{return Err(bad());}let old=u64::from(n(&assets,label)?);assets[label]=json!(old.checked_add(*qty).filter(|n|*n<=u64::from(u32::MAX)).ok_or_else(bad)?);}else{item_rewards.insert(*id,*qty);}}
    if assets!=after.assets||before.bags.keys().collect::<Vec<_>>()!=after.bags.keys().collect::<Vec<_>>(){return Err(bad());}
    let mut before_totals=BTreeMap::<u32,u64>::new();let mut after_totals=BTreeMap::<u32,u64>::new();for(command,old)in &before.bags{let new=after.bags.get(command).ok_or_else(bad)?;if old.volume!=new.volume||old.open_times!=new.open_times{return Err(bad());}
        for(id,row)in &old.items{let next=new.items.get(id).ok_or_else(bad)?;let mut expected=row.clone();if n(next,"quantity")?<n(row,"quantity")?{return Err(bad());}if item_rewards.contains_key(&n(row,"base_id")?){expected["quantity"]=next["quantity"].clone();}if &expected!=next{return Err(bad());}}
        for(id,row)in &new.items{if !old.items.contains_key(id)&&!item_rewards.contains_key(&n(row,"base_id")?){return Err(bad());}}
        for(id,qty)in old.totals()?{let total=before_totals.entry(id).or_default();*total=total.checked_add(qty).ok_or_else(bad)?;}for(id,qty)in new.totals()?{let total=after_totals.entry(id).or_default();*total=total.checked_add(qty).ok_or_else(bad)?;}}
    for(id,qty)in &item_rewards{let total=before_totals.entry(*id).or_default();*total=total.checked_add(*qty).ok_or_else(bad)?;}if before_totals!=after_totals{return Err(bad());}
    if plan.phase==Phase::Draw{for group in rules.0["groups"].as_object().ok_or_else(bad)?.values(){for token in arr(group,"tokens")?{let token=token.as_u64().and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)?;
        if item_rewards.contains_key(&token){return Err(bad());}}}}
    // Original full and partial Heaven pushes are rechecked independently;
    // a transient different counter/state cannot heal into a later full read.
    for p in history{let value=native(codec,p)?;match p.command{
        25200=>{if state(value,rules)?!=after.heaven{return Err(bad());}},
        25203=>{let pushed=state(value,rules)?;for key in ["count","buy_count","max_dun_id"]{if pushed[key]!=after.heaven[key]{return Err(bad());}}
            for row in arr(&pushed,"chapter_info")?{if !arr(&after.heaven,"chapter_info")?.contains(row){return Err(bad());}}},
        25204=>{let chapter=n(value,"id")?;let detail=after.details.get(&chapter).ok_or_else(bad)?;let mut ids=BTreeSet::new();
            for row in arr(value,"dun_info")?{if !ids.insert(n(row,"id")?)||!arr(detail,"dun_info")?.contains(row){return Err(bad());}}},
        25219=>{if prayer(value,rules)?!=after.prayer{return Err(bad());}},_=>{}}}
    // Every intermediate native resource frame is replayed in wire order.
    // Final full reads account only the remaining credit; a debit or changed
    // metadata cannot heal into a later equal balance.
    let mut pushed=before.bags.clone();let mut pushed_assets=before.assets.clone();let mut gained=BTreeMap::<u32,u64>::new();
    let mut gain=|bid:u32,qty:u64|->Result<()>{let total=gained.entry(bid).or_default();*total=total.checked_add(qty).ok_or_else(bad)?;
        if *total>expected_rewards.get(&bid).copied().unwrap_or(0){return Err(bad());}Ok(())};
    for(position,p)in history.iter().enumerate(){let value=native(codec,p)?;match p.command{
        10301=>if value!=&after.role{return Err(bad());},
        10302|10305=>{
            let updates=if p.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(k,v)|(k.clone(),v.clone())).collect::<Vec<_>>()}
            else{let mut seen=BTreeSet::new();arr(value,"assets")?.iter().map(|row|{let id=n(row,"label")?;if !seen.insert(id){return Err(bad());}
                Ok((labels.get(&id).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<Vec<_>>>()?};
            for(key,next)in updates{let old=n(&pushed_assets,&key)?;let quantity=next.as_u64().and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)?;
                if quantity<old{return Err(bad());}if quantity>old{let bid=*labels.iter().find(|(_,label)|**label==key).ok_or_else(bad)?.0;gain(bid,u64::from(quantity-old))?;}pushed_assets[&key]=next;}
        },
        10510|10512=>{let mut ids=BTreeSet::new();for row in arr(value,"item_list")?{
            let command=match n(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};let id=n(row,"id")?;
            if id==0||!ids.insert((command,id)){return Err(bad());}let item=pushed_item(codec,command,row)?;let bag=pushed.get_mut(&command).ok_or_else(bad)?;
            if let Some(old)=bag.items.get(&id){let qty=n(&item,"quantity")?;let prior=n(old,"quantity")?;if qty<prior{return Err(bad());}
                let mut expected=old.clone();expected["quantity"]=json!(qty);if item!=expected{return Err(bad());}gain(n(old,"base_id")?,u64::from(qty-prior))?;}
            else{if n(&item,"quantity")?==0{return Err(bad());}gain(n(&item,"base_id")?,u64::from(n(&item,"quantity")?))?;}
            bag.items.insert(id,item);
        }},
        10500..=10503=>{
            let end=history.iter().enumerate().skip(position+1).find(|(_,next)|matches!(next.command,10500..=10503)).map_or(history.len(),|(index,_)|index);
            let selected=history[position..end].iter().filter(|next|next.command==p.command||p.command==10500&&next.command==10504||p.command==10501&&next.command==10505).cloned().collect::<Vec<_>>();
            let next=Bag::observe(codec,p.command,&selected)?;let old=pushed.get(&p.command).ok_or_else(bad)?;credit_bag(old,&next,|bid,qty|gain(bid,qty))?;pushed.insert(p.command,next);
        },
        10511|10350|10351|10102|10310=>return Err(bad()),_=>{},
    }}
    if pushed_assets!=after.assets{return Err(bad());}
    for(command,old)in &pushed{credit_bag(old,after.bags.get(command).ok_or_else(bad)?,|bid,qty|gain(bid,qty))?;}
    for(bid,qty)in &expected_rewards{if gained.get(bid).copied().unwrap_or(0)!=*qty{return Err(bad());}}
    Ok(json!({"command":plan.command(),"phase":plan.phase,"chapter":plan.chapter,"group":plan.group,"done":u32::from(!rejected),"claims":u32::from(!rejected&&plan.phase==Phase::Chapter),
        "progressClaims":u32::from(!rejected&&plan.phase==Phase::Progress),"draws":u32::from(!rejected&&plan.phase==Phase::Draw),"sweeps":u32::from(!rejected&&plan.phase==Phase::Sweep),
        "rejected":rejected,"partial":false,"diamondSpent":0,"goldSpent":0,"redGoldSpent":0,"rewards":expected_rewards,"before":before,"after":after,"nativeSettlement":true,"grantsReplay":false}))}

#[cfg(test)]
#[path="heaven_domain_tests.rs"]
mod tests;
