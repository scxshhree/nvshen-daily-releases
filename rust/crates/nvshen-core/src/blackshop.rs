//! Black-market options, shelves and one-action plans. No wire authority lives here.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Serialize,Deserialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
pub(crate) fn bad()->String {"黑市原始参数、货架、货币或独立交付不一致".into()}
fn rules()->Result<()> {
 let value:Value=serde_json::from_str(include_str!("../../../data/blackshop-native-rules.json")).map_err(|_|bad())?;
 if value["schema"]!=1||value["shop"]!=4||value["slots"]!=6||value["maxFree"]!=5||value["recoverySeconds"]!=7200||value["maxRefresh"]!=100
  ||value["refreshCost"]!=json!([[3,20]])||value["maxPurchasesPerInvocation"]!=100||value["maxConfiguredRefreshes"]!=30{return Err(bad());}Ok(())
}
pub(crate) fn n(value:&Value,key:&str)->Result<u32> {value.get(key).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Options {saved:Value,pub(crate) auto_coin:bool,pub(crate) auto_refresh:bool,pub(crate) allow_diamonds:bool,pub(crate) allow_paid:bool,
 pub(crate) dry:bool,pub(crate) maximum:u32,pub(crate) coin_budget:u32,pub(crate) coin_reserve:u32,pub(crate) diamond_budget:u32,pub(crate) cart:Vec<(u32,u32)>}
impl Options {
 pub(crate) fn parse(raw:Option<&Value>)->Result<Self> {
  rules()?;
  let saved=raw.cloned().unwrap_or(Value::Null);let empty=json!({});let value=if saved.is_null(){&empty}else{&saved};let object=value.as_object().ok_or_else(bad)?;
  let flag=|key:&str,default|->Result<bool>{match object.get(key){None=>Ok(default),Some(Value::Bool(v))=>Ok(*v),_=>Err(bad())}};
  let number=|key:&str,default,maximum|->Result<u32>{let v=match object.get(key){None=>default,Some(v)=>n(&json!({"value":v}),"value")?};if v>maximum{return Err(bad());}Ok(v)};
  let text=match object.get("items"){None=>"",Some(v)=>v.as_str().ok_or_else(bad)?};let cart=parse_cart(text)?;
  Ok(Self {auto_coin:flag("auto_coin",true)?,auto_refresh:flag("auto_refresh",true)?,allow_diamonds:flag("allow_diamonds",false)?,allow_paid:flag("allow_paid",false)?,
   dry:flag("dry_run",false)?,maximum:number("max_refresh",5,30)?,coin_budget:number("coin_budget",5_000_000,2_147_483_647)?,coin_reserve:number("coin_reserve",1_000_000,2_147_483_647)?,
   diamond_budget:number("diamond_budget",200,10_000_000)?,cart,saved})
 }
 pub(crate) fn saved(&self)->&Value {&self.saved}
 pub(crate) fn no_query(&self)->bool {!self.auto_coin&&self.cart.is_empty()}
 pub(crate) fn writes(&self)->bool {!self.no_query()&&!self.dry}
 pub(crate) fn dry_run(&self)->bool {self.dry}
 pub(crate) fn options_evidence(&self)->Value {json!({"raw":self.saved,"effective":self.editable()})}
 pub(crate) fn editable(&self)->Value {json!({"auto_coin":self.auto_coin,"auto_refresh":self.auto_refresh,"allow_diamonds":self.allow_diamonds,"allow_paid":self.allow_paid,
  "dry_run":self.dry,"max_refresh":self.maximum,"coin_budget":self.coin_budget,"coin_reserve":self.coin_reserve,"diamond_budget":self.diamond_budget,
  "items":self.cart.iter().map(|(id,count)|format!("{id}:{count}")).collect::<Vec<_>>().join(",")})}
}
pub(crate) fn parse_cart(text:&str)->Result<Vec<(u32,u32)>> {
 if text.chars().count()>4096{return Err(bad());}if text.trim().is_empty(){return Ok(vec![]);}let mut seen=BTreeSet::new();let mut cart=Vec::new();let mut total=0u32;
 for part in text.split([',','，']) {
  let words=part.trim().split([':','x']).collect::<Vec<_>>();if words.is_empty()||words.len()>2{return Err(bad());}
  let integer=|raw:&str|->Result<u32>{let raw=raw.trim();if raw.is_empty()||!raw.bytes().all(|b|b.is_ascii_digit()){return Err(bad());}raw.parse::<u32>().map_err(|_|bad())};
  let id=integer(words[0])?;let count=if words.len()==2{integer(words[1])?}else{1};
  if id==0||!(1..=100).contains(&count)||!seen.insert(id){return Err(bad());}total=total.checked_add(count).ok_or_else(bad)?;cart.push((id,count));
 }
 if cart.len()>30||total>100{return Err(bad());}Ok(cart)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shelf {pub(crate) raw:Value}
impl Shelf {
 pub(crate) fn parse(value:&Value)->Result<Self> {
  if n(value,"type")?!=4||n(value,"code")?!=1||n(value,"free_count")?>5||n(value,"count")?>100||n(value,"num")?>6{return Err(bad());}
  let rows=value["item_list"].as_array().ok_or_else(bad)?;if rows.len()>6{return Err(bad());}let mut seen=BTreeSet::new();
  for row in rows {if n(row,"order")?==0||!seen.insert(n(row,"order")?)||n(row,"item_id")?==0||n(row,"item_num")?==0||n(row,"pay_type")?==0||n(row,"has_buy")?>1{return Err(bad());}}
  let mut raw=value.clone();raw.as_object_mut().ok_or_else(bad)?.remove("msg");raw["item_list"].as_array_mut().ok_or_else(bad)?.sort_by_key(|row|row["order"].as_u64());Ok(Self {raw})
 }
 pub(crate) fn valid_at(&self,time:u32)->Result<()> {let expires=n(&self.raw,"refresh_time")?;if expires!=0&&time>=expires{return Err("黑市自动恢复时间已到".into());}Ok(())}
 pub(crate) fn preview(&self,options:&Options,progress:&Progress)->Result<Vec<Value>> {
  let mut remaining=progress.pending.clone();let mut result=Vec::new();
  for row in self.candidates(options,progress)? {
   let bid=n(&row,"item_id")?;let explicit=remaining.get(&bid).copied().unwrap_or(0)>0;
   if explicit||options.auto_coin&&n(&row,"pay_type")?==1 {
    let discount=n(&row,"discount")?;let cost=if discount>0{discount}else{n(&row,"price")?};
    result.push(json!({"item_id":bid,"order":row["order"],"num":1,"cost":cost,"pay_type":row["pay_type"]}));
    if let Some(count)=remaining.get_mut(&bid){*count=count.saturating_sub(1);}
   }
  }Ok(result)
 }
 pub(crate) fn candidates(&self,options:&Options,progress:&Progress)->Result<Vec<Value>> {
  let mut result=Vec::new();for row in self.raw["item_list"].as_array().ok_or_else(bad)? {
   let currency=n(row,"pay_type")?;let wanted=progress.pending.get(&n(row,"item_id")?).copied().unwrap_or(0)>0;
   if n(row,"has_buy")?==0&&n(row,"pay_type2")?==0&&n(row,"price2")?==0&&(wanted||options.auto_coin&&currency==1)
    &&(currency==1||currency==3&&options.allow_diamonds||![1,3,15].contains(&currency)){result.push(row.clone());}
  }Ok(result)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {pub(crate) pending:BTreeMap<u32,u32>,pub(crate) coin_spent:u32,pub(crate) diamond_spent:u32,pub(crate) purchases:u32,pub(crate) refreshes:u32,pub(crate) completed:Vec<String>}
impl Progress {
 pub(crate) fn initial(options:&Options)->Self {Self {pending:options.cart.iter().copied().collect(),coin_spent:0,diamond_spent:0,purchases:0,refreshes:0,completed:vec![]}}
 pub(crate) fn advanced(&self,plan:&Plan,id:&str)->Result<Self> {
  if self!=&plan.progress||self.completed.iter().any(|old|old==id)||uuid::Uuid::parse_str(id).map_or(true,|v|v.is_nil()||v.simple().to_string()!=id){return Err(bad());}
  let mut next=self.clone();next.completed.push(id.into());next.coin_spent=next.coin_spent.checked_add(if plan.currency==1{plan.amount}else{0}).ok_or_else(bad)?;
  next.diamond_spent=next.diamond_spent.checked_add(plan.total).ok_or_else(bad)?;
  match &plan.target {Some(target)=>{next.purchases=next.purchases.checked_add(1).ok_or_else(bad)?;if let Some(count)=next.pending.get_mut(&n(target,"item_id")?){*count=count.saturating_sub(1);}},None=>next.refreshes=next.refreshes.checked_add(1).ok_or_else(bad)?};Ok(next)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {pub(crate) shelf:Shelf,pub(crate) role:Value,pub(crate) assets:Value,pub(crate) bag:crate::usegift::Bag,pub(crate) now:u32}
impl Snapshot {
 pub(crate) fn evidence(&self)->Value {json!(self)}
 pub(crate) fn balance(&self)->Result<u32> {n(&self.assets,"gold")}
 pub(crate) fn money(&self,bid:u32)->Result<u64> {
  let fields=asset_fields();let names=fields.iter().filter(|(_,id)|**id==bid).map(|(name,_)|name).collect::<Vec<_>>();
  if !names.is_empty(){if names.len()!=1{return Err(bad());}return Ok(u64::from(n(&self.assets,names[0])?));}
  self.bag.evidence()["item_list"].as_array().ok_or_else(bad)?.iter().filter(|row|row["base_id"]==bid).try_fold(0u64,|sum,row|sum.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(bad))
 }
 pub(crate) fn plan(&self,options:&Options,progress:&Progress)->Result<Option<Plan>> {
  if !options.writes()||progress.purchases>=100||!options.auto_coin&&progress.pending.values().all(|n|*n==0){return Ok(None);}self.shelf.valid_at(self.now)?;
  let mut skipped=false;for target in self.shelf.candidates(options,progress)? {
   let currency=n(&target,"pay_type")?;let discount=n(&target,"discount")?;let amount=if discount==0{n(&target,"price")?}else{discount};let balance=self.money(currency)?;
   if currency==1&&(progress.coin_spent.checked_add(amount).is_none_or(|sum|sum>options.coin_budget)||balance.checked_sub(u64::from(amount)).is_none_or(|left|left<u64::from(options.coin_reserve)))
    ||currency==3&&(!options.allow_diamonds||progress.diamond_spent.checked_add(amount).is_none_or(|sum|sum>options.diamond_budget))||balance<u64::from(amount){skipped=true;continue;}
   self.money(n(&target,"item_id")?)?;
   let total=if currency==3{amount}else{0};return Ok(Some(Plan {target:Some(target),currency,amount,total,cost:if total==0{BTreeMap::new()}else{BTreeMap::from([("merchant".into(),total)])},progress:progress.clone()}));
  }
  if skipped||!options.auto_refresh||progress.refreshes>=options.maximum||n(&self.shelf.raw,"count")?>=100{return Ok(None);}
  let paid=n(&self.shelf.raw,"free_count")?==0;let total=if paid{20}else{0};
  if paid&&(!options.allow_paid||progress.diamond_spent.checked_add(total).is_none_or(|sum|sum>options.diamond_budget)){return Ok(None);}
  if self.balance()?<total{return Err("黑市付费刷新钻石不足".into());}
  Ok(Some(Plan {target:None,currency:3,amount:total,total,cost:if total==0{BTreeMap::new()}else{BTreeMap::from([("merchant".into(),total)])},progress:progress.clone()}))
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {pub(crate) target:Option<Value>,pub(crate) currency:u32,pub(crate) amount:u32,pub(crate) total:u32,pub(crate) cost:BTreeMap<String,u32>,pub(crate) progress:Progress}
impl Plan {
 pub(crate) fn command(&self)->u16 {if self.target.is_some(){13407}else{13405}}
 pub(crate) fn values(&self)->Value {if let Some(target)=&self.target{json!({"order":target["order"],"type":4,"buy_type":1,"num":1})}else{json!({"type":4})}}
 pub(crate) fn allowed(&self,before:&Snapshot,options:&Options)->Result<()> {if before.plan(options,&self.progress)?.as_ref()!=Some(self){return Err(bad());}Ok(())}
}
pub(crate) fn asset_fields()->BTreeMap<&'static str,u32> {BTreeMap::from([
 ("coin",1),("silver_coin",2),("gold",3),("red_gold",4),("exp",5),("partner_exp",6),("energy",7),("arena_cent",8),("activity",9),("guild",10),("hero_soul",11),("feat_point",12),("boss_point",13),("friend_point",14),("guild_exp",16),("star_hun",17),("star_point",18),("arena_coin",19),("arena_guesscent",20),("sky_coin",21),("hero_exp",22),("recruit_hero",23),("recruithigh_hero",24),("expedition_medal",25),("artifact_bless",26),("elite_coin",27),("holy_eqm_coin",28),("skin_debris",29),("cluster_coin",30),("home_coin",31),("hallow_refine",32),("cluster_guess_coin",33),("cluster_guess_cent",34),("feather_exchange",35),("brave_symbol",36),("peak_guess_coin",37),("peak_guess_cent",38),("predict_point",39),("fj_activity",41),("secret_coin",42),("fish_coin",46),("sea_coin",47)])}
pub(crate) use crate::usegift::{Read,outbound};
pub(crate) const READ_COMMANDS:[u16;6]=[1199,13403,10500,10300,13403,1199];
pub(crate) fn query_values(command:u16)->Value {if command==13403{json!({"type":4})}else{json!({})}}
#[path="blackshop_settlement.rs"]mod settlement;
pub(crate) use settlement::{native_snapshot,delivered};
#[cfg(test)]#[path="blackshop_domain_tests.rs"]mod tests;
