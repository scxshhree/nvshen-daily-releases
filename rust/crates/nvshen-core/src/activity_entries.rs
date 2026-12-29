//! Current independent actclaim router and setup=True starup factory.
use crate::{festivalclaim::{self as activity,ManualActivityTier,Proposal,Route},codec::Codec,transport::Packet};
use serde::{Deserialize,Serialize};use serde_json::{json,Value};use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
pub(crate) fn bad()->String{"原独立活动参数、伙伴选择、锁定或领奖结果未确认".into()}
fn n(v:&Value,key:&str)->Result<u32>{v[key].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
 pub(crate) key:String,pub(crate) raw:Value,pub(crate) dry:bool,pub(crate) partner:u32,
 pub(crate) bids:Option<Vec<u32>>,pub(crate) generic:bool,pub(crate) pyramid:bool,pub(crate) charge:bool,
 #[serde(default,skip_serializing_if="Option::is_none")]
 pub(crate) manual_tier:Option<ManualActivityTier>,
 #[serde(default,skip_serializing_if="Option::is_none")]
 pub(crate) manual_level:Option<u32>,
}
impl Options{
 pub(crate) fn parse(key:&str,raw:Option<&Value>)->Result<Self>{if !["actclaim","starup"].contains(&key){return Err(bad());}let raw=raw.cloned().unwrap_or(Value::Null);if key=="actclaim"&&!raw.is_null()&&!raw.is_object(){return Err(bad());}let empty=serde_json::Map::new();let row=if raw.is_null()||raw==json!(false)||raw==json!(0)||raw==json!("")||raw==json!([]){&empty}else{raw.as_object().ok_or_else(bad)?};let flag=|key,default|row.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));let explicit=flag("dry_run",key=="starup")?;let enabled=if key=="starup"{flag("do",false)?}else{true};let dry=explicit||!enabled;let partner=if key=="starup"{row.get("partner_id").map_or(Ok(0),|v|v.as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad))?}else{0};let bids=if key=="actclaim"{row.get("bids").filter(|v|!v.is_null()).map(|v|{let mut seen=BTreeSet::new();v.as_array().ok_or_else(bad)?.iter().map(|v|v.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0&&seen.insert(*n)).ok_or_else(bad)).collect::<Result<Vec<_>>>()}).transpose()?}else{None};let generic=if key=="actclaim"{flag("generic_only",false)?}else{false};let pyramid=if key=="actclaim"{flag("pyramid_only",false)?}else{false};let charge=if key=="actclaim"{flag("native_charge_only",false)?}else{false};if key=="actclaim"{flag("free_pyramid",false)?;}if generic&&(bids.as_ref().is_none_or(|v|v.len()!=1)||pyramid||charge)||pyramid&&bids.as_ref().is_some_and(|v|!v.is_empty()&&v!=&[993105])||charge&&(bids.as_deref()!=Some(&[991036])||generic||pyramid){return Err(bad());}Ok(Self{key:key.into(),raw,dry,partner,bids,generic,pyramid,charge,manual_tier:None,manual_level:None})
 }
 pub(crate) fn from_source(source:&Value)->Result<Self>{
  let key=source["activityEntry"].as_str().ok_or_else(bad)?;
  let mut options=Self::parse(key,source["completeTaskRows"].get(key))?;
  if let Some(value)=source.get("activitySelection"){
   if key!="actclaim"||options.dry||options.no_query(){return Err(bad());}
   let bids=serde_json::from_value::<Vec<u32>>(value.clone()).map_err(|_|bad())?;
   let unique=bids.iter().copied().collect::<BTreeSet<_>>();
   if bids.is_empty()||bids.len()>5000||unique.len()!=bids.len()||bids.iter().any(|bid|*bid==0||!options.allows(*bid)||options.pyramid&&*bid!=crate::pyramid::BID){return Err(bad());}
   options.bids=Some(bids);
  }
  if let Some(value)=source.get("activityPreview"){
   if key!="actclaim"||value!=true||source.get("activitySelection").is_some(){return Err(bad());}
   options.dry=true;
  }
  if let Some(value)=source.get("activityPreviewBids"){
   if source.get("activityPreview")!=Some(&Value::Bool(true)){return Err(bad());}
   let bids=serde_json::from_value::<Vec<u32>>(value.clone()).map_err(|_|bad())?;
   let unique=bids.iter().copied().collect::<BTreeSet<_>>();
   if bids.len()>5000||unique.len()!=bids.len()||unique.contains(&0){return Err(bad());}
   options.bids=Some(bids.into_iter().filter(|bid|options.allows(*bid)
       &&(!options.pyramid||*bid==crate::pyramid::BID)).collect());
  }
  if let Some(value)=source.get("activityManualTier") {
   let tier:ManualActivityTier=serde_json::from_value(value.clone()).map_err(|_|bad())?;
   let confirmed=source.get("activitySelection").is_some();
   let level=source.get("activityManualLevel").map(|_|n(source,"activityManualLevel")).transpose()?;
   if key!="actclaim"||options.generic||options.pyramid||options.charge||source.get("activityGroup").is_some()
    ||!confirmed&&source.get("activityPreview")!=Some(&Value::Bool(true))
    ||options.bids.as_deref()!=Some(&[tier.bid])||tier.read_command().is_none()
    ||level.is_some()!=(confirmed&&tier.read_command()==Some(30801)){
    return Err("手动活动档位不在本次确认或原设置范围内".into());
   }
   options.manual_tier=Some(tier);
   options.manual_level=level;
  }else if source.get("activityManualLevel").is_some(){return Err(bad());}
  Ok(options)
 }
 pub(crate) fn allows(&self,bid:u32)->bool{self.bids.as_ref().is_none_or(|bids|bids.contains(&bid))}
 pub(crate) fn no_query(&self)->bool{self.key=="actclaim"&&(self.bids.as_ref().is_some_and(Vec::is_empty)||self.pyramid&&self.raw.get("free_pyramid")==Some(&Value::Bool(false)))}
 pub(crate) fn writes(&self)->bool{!self.dry&&!self.no_query()}
}
pub(crate) fn classic(before:&Value)->Result<()>{let selected=n(before,"choose_partner_bid")?;let locked=n(before,"islock")?;n(before,"choose_partner_star")?;n(before,"end_time")?;if locked>1||locked==1&&selected==0{return Err(bad());}let mut seen=BTreeSet::new();for row in before["award_list"].as_array().ok_or_else(bad)?{let star=n(row,"star")?;if star==0||!seen.insert(star)||n(row,"free_state")?>2{return Err(bad());}if row["free_state"]==1&&(n(row,"free_itemid")?==0||n(row,"free_num")?==0){return Err(bad());}}Ok(())}
pub(crate) fn choices(value:&Value,requested:u32)->Result<Option<Value>>{if n(value,"code")?!=1{return Err(bad());}let mut seen=BTreeSet::new();let rows=value["partner_list"].as_array().ok_or_else(bad)?;for row in rows{if n(row,"partner_id")?==0||n(row,"partner_baseid")?==0||!seen.insert(n(row,"partner_id")?){return Err(bad());}n(row,"partner_star")?;n(row,"partner_lev")?;}if requested>0&&!seen.contains(&requested){return Err("指定伙伴不在原可选列表".into());}Ok(if requested>0{rows.iter().find(|v|v["partner_id"]==requested)}else{rows.first()}.cloned())}
pub(crate) fn star_plans(before:&Value,child:&Value,available:Option<&Value>,now:u32)->Result<(Vec<Proposal>,Vec<String>)>{classic(before)?;let end=n(before,"end_time")?;if end<=now{return Ok((vec![],vec![]));}if child["standalone_starup"]!=true{return activity::star_proposals(Route::Starup,before,now).map(|(p,n)|(p,n.into_iter().collect()));}let options=Options::parse("starup",Some(child))?;
 if n(before,"choose_partner_bid")?==0{let chosen=choices(available.ok_or_else(bad)?,options.partner)?;let Some(chosen)=chosen else{return Ok((vec![],vec![]));};let mut expected=before.clone();expected["choose_partner_bid"]=chosen["partner_baseid"].clone();expected["choose_partner_star"]=chosen["partner_star"].clone();expected["islock"]=json!(0);return Ok((vec![Proposal{route:Route::Starup,command:29202,values:json!({"partner_id":chosen["partner_id"]}),query:29200,query_values:json!({}),before:before.clone(),expected,awards:BTreeMap::new(),setup:true,absolute_end:Some(end)}],vec![]));}
 if before["islock"]==0{let mut expected=before.clone();expected["islock"]=json!(1);return Ok((vec![Proposal{route:Route::Starup,command:29203,values:json!({}),query:29200,query_values:json!({}),before:before.clone(),expected,awards:BTreeMap::new(),setup:true,absolute_end:Some(end)}],vec![]));}
 activity::star_proposals(Route::Starup,before,now).map(|(p,n)|(p,n.into_iter().collect()))
}
pub(crate) fn setup_after(proposal:&Proposal,after:&Value)->Result<()>{classic(&proposal.before)?;classic(after)?;if !proposal.setup||proposal.route!=Route::Starup||![29202,29203].contains(&proposal.command)||after["end_time"]!=proposal.before["end_time"]||after["choose_partner_bid"]!=proposal.expected["choose_partner_bid"]||after["islock"]!=proposal.expected["islock"]{return Err(bad());}if proposal.command==29203&&(after["choose_partner_star"]!=proposal.before["choose_partner_star"]||after["award_list"]!=proposal.before["award_list"]){return Err(bad());}let old=proposal.before["award_list"].as_array().ok_or_else(bad)?;let new=after["award_list"].as_array().ok_or_else(bad)?;if old.len()!=new.len(){return Err(bad());}for row in old{let current=new.iter().find(|v|v["star"]==row["star"]).ok_or_else(bad)?;if row["free_state"]==2&&current["free_state"]!=2{return Err(bad());}}Ok(())}
#[cfg(test)]#[path="activity_entries_tests.rs"]mod tests;
