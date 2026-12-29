//! Original guild-secret options, cycle state and typed one-action planning.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"公會秘境原生资料、周期或原始授权不一致".into()}
pub(crate) fn n(value:&Value,key:&str)->Result<u32>{value.get(key).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
pub(crate) fn array<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>>{value.get(key).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) fn exact_native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value>{crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|bad())}
pub(crate) fn outbound(codec:&Codec,command:u16,wire:&[u8],body:&[u8])->Result<Option<(u32,u32)>>{crate::usegift::outbound(codec,command,wire,body)}

#[derive(Clone)]
pub(crate) struct Options{saved:Value,derived:Option<Value>,pub(crate) dry:bool,pub(crate) start:bool,pub(crate) challenge:bool,pub(crate) claim:bool,
 pub(crate) sweep:bool,pub(crate) pursue:bool,pub(crate) allow_guild_spend:bool,pub(crate) maximum:u32,pub(crate) boss:u32,pub(crate) skip:bool}
impl Options{
 pub(crate) fn parse(value:&Value)->Result<Self>{Self::replay(value,None)}
 pub(crate) fn replay(value:&Value,derived:Option<&Value>)->Result<Self>{
  let saved=value.clone();let empty=json!({});let value=if value.is_null(){&empty}else{value};let object=value.as_object().ok_or_else(bad)?;
  for key in["start","challenge","claim","sweep","pursue","dry_run","allow_guild_spend"]{if object.get(key).is_some_and(|v|!v.is_boolean()){return Err(bad());}}
  let flag=|key:&str,default:bool|object.get(key).and_then(Value::as_bool).unwrap_or(default);
  let number=|key:&str,default:u32|->Result<u32>{match object.get(key){None=>Ok(default),Some(v)=>v.as_u64().and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)}};
  let maximum=number("max_actions",2)?;let boss=number("boss_id",0)?;if maximum>4||boss>0&&!Rules::bundled()?.bosses.contains_key(&boss.to_string()){return Err(bad());}
  if let Some(row)=derived{if row!=value{return Err("公會秘境DAILY不能改变原保存参数或扩大付费授权".into());}}
  Ok(Self{saved,derived:derived.cloned(),dry:flag("dry_run",false),start:flag("start",false),challenge:flag("challenge",false),claim:flag("claim",true),
   sweep:flag("sweep",true),pursue:flag("pursue",false),allow_guild_spend:flag("allow_guild_spend",false),maximum,boss,skip:false})
 }
 pub(crate) fn saved(&self)->&Value{&self.saved}
 pub(crate) fn derived(&self)->Option<&Value>{self.derived.as_ref()}
 pub(crate) fn writes(&self)->bool{!self.dry&&(self.claim||self.start||self.challenge&&self.maximum>0)}
 pub(crate) fn complete_daily(value:&Value)->Result<Self>{Self::parse(value)}
}

#[derive(Clone,Deserialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Rules{schema:u32,reset_interval:u32,player_reset_interval:u32,free_count:u32,buy_count:u32,pub(crate) bosses:BTreeMap<String,Boss>,#[serde(default)]source_hashes:Value}
#[derive(Clone,Deserialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Boss{pub(crate) id:u32,#[serde(rename="pass")]pass:u32,name:String,difficulty:String,pub(crate) duration:u32,pub(crate) active_cost:u32,pub(crate) rewards:Vec<Award>}
#[derive(Clone,Deserialize,Serialize)]
pub(crate) struct Award{pub(crate) id:u32,pub(crate) number:u32,pub(crate) progress:u32,pub(crate) reward:Vec<(u32,u32)>,#[serde(default)]effect_id:u32}
impl Rules{
 pub(crate) fn bundled()->Result<&'static Self>{
  // Only the compiled immutable config is retained. No runtime observation,
  // source custody, role, permission or SQL result enters this cell.
  static RULES:std::sync::OnceLock<Result<Rules>>=std::sync::OnceLock::new();
  match RULES.get_or_init(||{let raw=crate::embedded_json::gunzip_bytes(include_bytes!("../../../data/gz/guildsecret-native-rules.json.gz")).map_err(|_|bad())?;let rules:Rules=serde_json::from_slice(&raw).map_err(|_|bad())?;rules.validate()?;Ok(rules)}){Ok(rules)=>Ok(rules),Err(error)=>Err(error.clone())}
 }
 fn validate(&self)->Result<()>{
  if self.schema!=1||self.reset_interval!=172800||self.player_reset_interval!=172800||self.free_count!=2||self.buy_count!=2||self.bosses.len()!=250{return Err(bad());}
  let mut passes=BTreeSet::new();for(key,boss)in &self.bosses{
   if *key!=boss.id.to_string()||!(1..=5).contains(&boss.pass)||boss.name.is_empty()||boss.difficulty.is_empty()||boss.duration!=86400||boss.active_cost!=1500||boss.rewards.len()!=3{return Err(bad());}passes.insert(boss.pass);
   let mut numbers=BTreeSet::new();let mut thresholds=BTreeSet::new();for award in &boss.rewards{
    if award.id!=boss.id||!numbers.insert(award.number)||!(1..=3).contains(&award.number)||!thresholds.insert(award.progress)||![0,300,600].contains(&award.progress)||award.reward.is_empty(){return Err(bad());}
    let mut labels=BTreeSet::new();for(label,count)in &award.reward{if ![36,10].contains(label)||*count==0||!labels.insert(*label){return Err(bad());}}
   }
  }if passes.len()!=5{return Err(bad());}let _=&self.source_hashes;Ok(())
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct State{pub(crate) count:u32,pub(crate) last_buy_time:u32,pub(crate) loss_list:Vec<Value>,pub(crate) bid:u32,pub(crate) hp:u32,pub(crate) max_hp:u32,
 pub(crate) end_time:u32,pub(crate) count_time:u32,pub(crate) boss_list:Vec<Value>,pub(crate) progress_reward:Vec<Value>,pub(crate) dps:u32,pub(crate) button:u8,pub(crate) is_reward:u8}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Status{Ready,Active,Cooldown}
impl State{
 pub(crate) fn parse(codec:&Codec,packet:&Packet,rules:&Rules)->Result<Self>{if packet.command!=26800{return Err(bad());}let mut state:Self=serde_json::from_value(exact_native(codec,packet)?.clone()).map_err(|_|bad())?;
  if state.count>rules.free_count+rules.buy_count||state.last_buy_time>rules.buy_count||state.button>1||state.is_reward>1||state.hp>state.max_hp{return Err(bad());}
  let mut bosses=BTreeSet::new();for row in &state.boss_list{let id=n(row,"boss_id")?;if !bosses.insert(id)||!rules.bosses.contains_key(&id.to_string()){return Err(bad());}}
  let mut awards=BTreeSet::new();for row in &state.progress_reward{let order=n(row,"order")?;if !(1..=3).contains(&order)||!awards.insert(order){return Err(bad());}}
  if state.bid>0{if !rules.bosses.contains_key(&state.bid.to_string())||state.max_hp==0||state.end_time==0{return Err(bad());}}
  else if state.hp>0||state.max_hp>0||state.dps>0||state.is_reward>0||!state.progress_reward.is_empty(){return Err(bad());}
  state.boss_list.sort_by_key(|row|row["boss_id"].as_u64().unwrap());state.progress_reward.sort_by_key(|row|row["order"].as_u64().unwrap());Ok(state)
 }
 pub(crate) fn phase(&self,rules:&Rules,now:u32)->Result<Status>{if self.bid==0{return Ok(Status::Ready);}if now<self.end_time{return Ok(Status::Active);}
  let boss=rules.bosses.get(&self.bid.to_string()).ok_or_else(bad)?;let limit=self.end_time.checked_add(rules.reset_interval-boss.duration).ok_or_else(bad)?;
  Ok(if now<limit{Status::Cooldown}else{Status::Ready})}
 pub(crate) fn cycle(&self)->(u32,u32,u32,u32){(self.bid,self.end_time,self.count_time,self.max_hp)}
 pub(crate) fn same_cycle(&self,other:&Self)->Result<()>{if self.cycle()!=other.cycle(){return Err(bad());}Ok(())}
 pub(crate) fn awards(&self,rules:&Rules)->Result<Vec<Award>>{if self.bid==0||self.is_reward!=1{return Ok(vec![]);}
  let claimed=self.progress_reward.iter().map(|row|n(row,"order")).collect::<Result<BTreeSet<_>>>()?;
  Ok(rules.bosses.get(&self.bid.to_string()).ok_or_else(bad)?.rewards.iter().filter(|award|!claimed.contains(&award.number)&&u64::from(self.hp)*1000<=u64::from(self.max_hp)*u64::from(award.progress)).cloned().collect())}
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq,Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress{pub(crate) fights:u32,pub(crate) claims:u32,pub(crate) sweeps:u32,pub(crate) opens:u32,pub(crate) claim_pool:Vec<u32>}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase{Open,Claim,Fight,Sweep}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan{pub(crate) phase:Phase,pub(crate) boss:u32,pub(crate) number:u32,pub(crate) body:Value,pub(crate) cost:u32,pub(crate) progress:Progress,pub(crate) expires:u32}
impl Plan{
 pub(crate) fn command(&self)->u16{match self.phase{Phase::Open=>26801,Phase::Fight=>26802,Phase::Claim=>26804,Phase::Sweep=>26805}}
 pub(crate) fn values(&self)->Value{self.body.clone()}
 pub(crate) fn clock_valid(&self,now:i64)->bool{now>=0&&now<i64::from(self.expires)}
 pub(crate) fn category(&self)->&'static str{"other"}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot{pub(crate) state:State,pub(crate) state_start:State,pub(crate) state_native:Value,pub(crate) state_start_native:Value,pub(crate) role:Value,pub(crate) assets:Value,pub(crate) guild:Value,pub(crate) members:Value,pub(crate) vitality:u32,
 pub(crate) formation:Option<Value>,pub(crate) roster:BTreeMap<u32,Value>,pub(crate) idle:Value,pub(crate) time:u32,pub(crate) cursor:u64,pub(crate) bags:BTreeMap<u16,Bag>}
impl Snapshot{
 pub(crate) fn require_open_unchanged(&self)->Result<()>{if self.state_start!=self.state||self.state_start_native!=self.state_native{return Err("公會秘境开启前完整原状态已变化，未消耗共享活跃".into());}Ok(())}
 pub(crate) fn evidence(&self)->Value{serde_json::to_value(self).expect("typed guildsecret snapshot")}
 pub(crate) fn plan(&self,options:&Options,progress:&Progress)->Result<Option<Plan>>{
  if options.dry{return Ok(None);}let rules=Rules::bundled()?;let midnight=(crate::spending::server_day(i64::from(self.time)).map_err(|_|bad())?+1)*86400-28800;
  let end=u32::try_from(midnight).map_err(|_|bad())?;
  if options.claim{let available=self.state.awards(rules)?;if progress.claim_pool.iter().any(|number|!available.iter().any(|award|award.number==*number)){return Err("公會秘境原已选阶段资格已变化，未改领其它档位".into());}if let Some(award)=available.iter().find(|award|progress.claim_pool.contains(&award.number)){self.require_guild(false)?;return Ok(Some(Plan{phase:Phase::Claim,boss:self.state.bid,number:award.number,
   body:json!({"boss_id":self.state.bid,"number":award.number}),cost:0,progress:progress.clone(),expires:end}));}}
  let phase=self.state.phase(rules,self.time)?;
  if phase==Status::Ready&&options.start&&progress.opens==0{
   self.require_open_unchanged()?;
   if options.boss==0||!options.allow_guild_spend{return Err("请明确选择领主并确认消耗公会共享活跃".into());}
   if !self.state.boss_list.iter().any(|row|row["boss_id"]==options.boss){return Err(bad());}
   self.require_guild(true)?;let cost=rules.bosses[&options.boss.to_string()].active_cost;if self.vitality<cost{return Err("公會秘境共享活跃不足".into());}
   return Ok(Some(Plan{phase:Phase::Open,boss:options.boss,number:0,body:json!({"boss_id":options.boss}),cost:0,progress:progress.clone(),expires:end}));
  }
  if phase!=Status::Active||!options.challenge||progress.fights.checked_add(progress.sweeps).ok_or_else(bad)?>=options.maximum||self.state.count==0||self.state.hp==0&&!options.pursue{return Ok(None);}
  if options.boss>0&&options.boss!=self.state.bid{return Err(bad());}self.require_guild(false)?;
  if n(&self.idle,"is_in_combat")?!=0{return Err("已有战斗，未重复出战".into());}
  let sweep=options.sweep&&self.state.dps>0;
  let values=if sweep{json!({"boss_id":self.state.bid})}else{let team=self.team(rules)?;json!({"boss_id":self.state.bid,"formation_type":team["formation_type"],"pos_info":team["pos_info"],"hallows_id":team["hallows_id"]})};
  Ok(Some(Plan{phase:if sweep{Phase::Sweep}else{Phase::Fight},boss:self.state.bid,number:0,body:values,cost:0,progress:progress.clone(),expires:end.min(self.state.end_time)}))
 }
 pub(crate) fn require_guild(&self,officer:bool)->Result<()>{
  if n(&self.guild,"gid")?==0||self.guild["gsrv_id"].as_str().is_none_or(|s|s.is_empty())||self.role["gid"]!=self.guild["gid"]||self.role["gsrv_id"]!=self.guild["gsrv_id"]{return Err(bad());}
  let owned=array(&self.members,"members")?.iter().filter(|row|row["rid"]==self.role["rid"]&&row["srv_id"]==self.role["srv_id"]).collect::<Vec<_>>();
  if owned.len()!=1||officer&&![1,2].contains(&n(owned[0],"post")?){return Err("公會秘境当前公会身份或会长副会长权限不符".into());}Ok(())
 }
 fn team(&self,_rules:&Rules)->Result<Value>{
  let team=self.formation.as_ref().ok_or_else(bad)?;if n(team,"type")?!=27{return Err(bad());}
  let native:Value=serde_json::from_str(include_str!("../../../data/bossrealm-native-rules.json")).map_err(|_|bad())?;
  let ft=n(team,"formation_type")?;let forms=native["formations"].as_object().ok_or_else(bad)?;let form=forms.get(&ft.to_string()).ok_or_else(bad)?;
  let allowed=array(form,"pos_list")?.iter().map(|row|n(row,"order").map(u64::from)).collect::<Result<BTreeSet<_>>>()?;let mut positions=BTreeSet::new();let mut partners=BTreeSet::new();let mut species=BTreeSet::new();
  let slots=array(team,"pos_info")?;if slots.is_empty(){return Err(bad());}for slot in slots{let pos=n(slot,"pos")?;let id=n(slot,"id")?;let hero=self.roster.get(&id).ok_or_else(bad)?;
   if !allowed.contains(&u64::from(pos))||!positions.insert(pos)||!partners.insert(id)||!species.insert(n(hero,"bid")?)||n(hero,"power")?==0{return Err(bad());}}
  Ok(team.clone())
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read{pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control{pub(crate) trigger:u64,pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag{pub(crate) volume:u32,pub(crate) open_times:u32,pub(crate) items:BTreeMap<u32,Value>}
impl Bag{
 fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self>{
  let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();
  for packet in packets{let value=exact_native(codec,packet)?;
   if packet.command==command{if header.is_some(){return Err(bad());}header=Some((n(value,"volume")?,n(value,"open_times")?));}
   else if !matches!((command,packet.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(packet.body.to_vec()){return Err(bad());}
   let mut ids=BTreeSet::new();for row in array(value,"item_list")?{let id=n(row,"id")?;
    if id==0||n(row,"base_id")?==0||!ids.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}n(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}
  }let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{volume,open_times,items})
 }
}

#[path="guildsecret_proof.rs"]mod proof;
pub(crate) use proof::{native_snapshot,delivered,validate_owned_control,control_body,readonly_snapshot};

pub(crate) fn readonly_disposition(state:&State,at:u32,options:&Options)->Result<Option<crate::daily_complete::StepDisposition>>{
 use crate::daily_complete::StepDisposition;
 if options.dry{return Ok(Some(StepDisposition::Preview));}if !options.writes(){return Ok(Some(StepDisposition::ConfiguredNoAction));}
 let rules=Rules::bundled()?;let phase=state.phase(rules,at)?;
 let awards=options.claim&&!state.awards(rules)?.is_empty();let open=phase==Status::Ready&&options.start;
 let participation=phase==Status::Active&&options.challenge&&options.maximum>0&&state.count>0&&(state.hp>0||options.pursue);
 Ok((!awards&&!open&&!participation).then_some(StepDisposition::AlreadySatisfied))
}

#[cfg(test)]
#[path="guildsecret_domain_tests.rs"]mod tests;
