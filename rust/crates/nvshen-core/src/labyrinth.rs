//! Current registered adventure gameplay values. Deserialized values grant no sender.
use serde::{Serialize,Deserialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"隕落迷宮原角色、周期、房间或独立结算未确认".into()}
pub(crate) fn uint(value:&Value,key:&str)->Result<u32>{value.get(key).and_then(Value::as_u64).and_then(|value|u32::try_from(value).ok()).ok_or_else(bad)}
pub(crate) fn rows<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>>{value.get(key).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) fn reward_pairs(value:&Value)->Result<BTreeMap<u32,u64>>{let mut out=BTreeMap::<u32,u64>::new();for pair in value.as_array().ok_or_else(bad)?{let pair=pair.as_array().filter(|row|row.len()==2).ok_or_else(bad)?;let id=pair[0].as_u64().and_then(|id|u32::try_from(id).ok()).filter(|id|*id>0).ok_or_else(bad)?;let count=pair[1].as_u64().filter(|count|*count>0).ok_or_else(bad)?;let held=out.entry(id).or_default();*held=held.checked_add(count).ok_or_else(bad)?;}Ok(out)}
pub(crate) fn reward_items(value:&Value)->Result<BTreeMap<u32,u64>>{let mut out=BTreeMap::<u32,u64>::new();for row in value.as_array().ok_or_else(bad)?{let id=uint(row,"bid")?;let count=u64::from(uint(row,"num")?);if id==0||count==0{return Err(bad());}let held=out.entry(id).or_default();*held=held.checked_add(count).ok_or_else(bad)?;}Ok(out)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options{saved:Value,pub(crate) advance:bool,pub(crate) claim:bool,pub(crate) chests:bool,pub(crate) answer:bool,pub(crate) bet:u8,pub(crate) fist:u8,pub(crate) dry:bool,pub(crate) max_rooms:u16}
impl Options{
    pub(crate) fn parse(value:Option<&Value>)->Result<Self>{let saved=value.cloned().unwrap_or(Value::Null);let empty=match &saved{Value::Null=>true,Value::Bool(value)=>!*value,Value::Number(value)=>value.as_f64()==Some(0.0),Value::String(value)=>value.is_empty(),Value::Array(value)=>value.is_empty(),Value::Object(_)=>false};let fallback=serde_json::Map::new();let map=if empty{&fallback}else{saved.as_object().ok_or_else(bad)?};
        let flag=|key:&str,default:bool|map.get(key).map_or(Ok(default),|value|value.as_bool().ok_or_else(bad));
        let integer=|key:&str,default:u32,minimum:u32,maximum:u32|map.get(key).map_or(Ok(default),|value|value.as_u64().and_then(|value|u32::try_from(value).ok()).filter(|value|(minimum..=maximum).contains(value)).ok_or_else(bad));
        let dry=flag("dry_run",false)?;let max_rooms=integer("max_rooms",3000,0,5000)? as u16;
        // The original registered wrapper exits here before interpreting event switches.
        if max_rooms==0{return Ok(Self{saved,advance:true,claim:true,chests:true,answer:true,bet:4,fist:1,dry,max_rooms});}
        let value=Self{advance:flag("advance",true)?,claim:flag("claim_box",true)?,chests:flag("open_chests",true)?,answer:flag("answer_try",true)?,bet:integer("mora_bet",4,0,4)? as u8,fist:integer("mora_fist",1,1,3)? as u8,dry,max_rooms,saved};Ok(value)
    }
    pub(crate) fn saved(&self)->&Value{&self.saved}
    pub(crate) fn writes(&self)->bool{self.max_rooms>0&&!self.dry}
}
pub(crate) struct Rules(Value);
impl Rules{
    pub(crate) fn bundled()->Result<&'static Self>{static RULES:std::sync::OnceLock<std::result::Result<Rules,String>>=std::sync::OnceLock::new();RULES.get_or_init(||{let raw=crate::embedded_json::gunzip_bytes(include_bytes!("../../../data/gz/labyrinth-native-rules.json.gz")).map_err(|_|bad())?;let value:Value=serde_json::from_slice(&raw).map_err(|_|bad())?;if value["schema"]!=1||value["events"].as_object().is_none_or(|rows|rows.len()!=2003)||value["floors"].as_object().is_none_or(|rows|rows.len()!=100)||value["questions"].as_object().is_none_or(|rows|rows.len()!=435)||value["npcs"].as_object().is_none_or(|rows|rows.len()!=200)||value["chests"].as_object().is_none_or(|rows|rows.len()!=5){return Err(bad());}Ok(Self(value))}).as_ref().map_err(Clone::clone)}
    pub(crate) fn event(&self,id:u32)->Result<&Value>{let row=self.0["events"].get(id.to_string()).ok_or_else(bad)?;if uint(row,"id")?!=id||uint(row,"type")?>20||uint(row,"autoOpen")?>1{ return Err(bad()); }reward_pairs(&row["cost"])?;Ok(row)}
    pub(crate) fn kind(&self,id:u32)->Result<u32>{uint(self.event(id)?,"type")}
    pub(crate) fn floor(&self,id:u32)->Option<&Value>{self.0["floors"].get(id.to_string())}
    pub(crate) fn floor_awards(&self,id:u32)->Result<BTreeMap<u32,u64>>{let row=self.floor(id).ok_or_else(bad)?;reward_pairs(&row["floor_reward"])}
    pub(crate) fn monster(&self,id:u32)->Result<bool>{Ok([2,5,17,18,19].contains(&self.kind(id)?))}
    pub(crate) fn chest(&self,id:u32)->Result<(u32,BTreeMap<u32,u64>)>{let row=self.0["chests"].get(id.to_string()).ok_or_else(bad)?;if uint(row,"id")?!=id{return Err(bad());}Ok((uint(row,"count")?,reward_pairs(&row["items"])?))}
    pub(crate) fn npc_free(&self,event:u32,dialogue:u32)->Result<Option<u32>>{let choices=self.0["npcs"].get(event.to_string()).and_then(|row|row.get(dialogue.to_string())).and_then(Value::as_array).ok_or_else(bad)?;
        for(index,row)in choices.iter().enumerate(){if uint(row,"evt_id")?!=event||uint(row,"id")?!=dialogue||uint(row,"num")?!=index as u32+1{return Err(bad());}reward_pairs(&row["lose"])?;}
        Ok(choices.iter().position(|row|row["lose"].as_array().is_some_and(|costs|costs.is_empty())).map(|index|index as u32+1))}
    pub(crate) fn answer_choice(&self,id:u32)->Result<u32>{let row=self.0["questions"].get(id.to_string()).ok_or_else(bad)?;for(index,key)in["a","b","c","d"].into_iter().enumerate(){if row[key].as_str().is_some_and(|value|!value.is_empty()){return Ok(index as u32+1);}}Err(bad())}
    pub(crate) fn event_cost(&self,event:u32,options:&Options)->Result<(Vec<Value>,BTreeMap<u32,u64>)>{let row=self.event(event)?;let kind=uint(row,"type")?;let costs=rows(row,"cost")?;
        if kind==3{if options.bet==0{return Err("猜拳已按原保存设置关闭".into());}let at=if options.bet==4{costs.iter().enumerate().filter(|(_,pair)|pair[0]==3).max_by_key(|(_,pair)|pair[1].as_u64()).map(|(index,_)|index).ok_or_else(bad)?}else{usize::from(options.bet)-1};let chosen=costs.get(at).ok_or_else(bad)?;let expected=reward_pairs(&json!([chosen]))?;Ok((vec![json!({"type":1,"val":options.fist}),json!({"type":2,"val":at+1})],expected))}
        else if kind==4{if !options.chests{return Err("道具宝箱已按原保存设置关闭".into());}let cost=reward_pairs(&row["cost"])?;if cost.keys().any(|id|*id<100){return Err("宝箱要求货币，原任务未授权自动购买".into());}Ok((vec![json!({"type":1,"val":0})],cost))}else{Err(bad())}
    }
}
#[path="labyrinth_state.rs"]mod state;
pub(crate) use state::{Base,Room,RoomList,Team,Chests,Shop,Detail,DetailKind};
#[path="labyrinth_plan.rs"]mod plan;
pub(crate) use plan::{Phase,Plan,Progress,Selection,choose,selection};
#[path="labyrinth_snapshot.rs"]mod snapshot;
pub(crate) use snapshot::{Read,Control,Bag,Snapshot,native,snapshot,merchant_snapshot,READ_COMMANDS,MERCHANT_READ_COMMANDS};
#[path="labyrinth_resources.rs"]mod resources;
#[path="labyrinth_proof.rs"]mod proof;
pub(crate) use proof::{delivered,control_body,control_valid};
pub(crate) use crate::usegift::outbound;
#[cfg(all(test,windows))]
#[path="labyrinth_domain_tests.rs"]mod tests;
