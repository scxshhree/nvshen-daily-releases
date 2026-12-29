//! Current registered planesafk gameplay data. Pure values grant no sender.
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
use crate::{codec::Codec,transport::Packet};
type Result<T>=std::result::Result<T,String>;
#[track_caller]
fn bad()->String{"星際開拓原生状态、周期或独立结算未确认".into()}
pub(crate) fn number(value:&Value,key:&str)->Result<u32>{value.get(key).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
pub(crate) fn array<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>>{value.get(key).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) fn native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value>{
    let bundled=Codec::bundled().map_err(|_|bad())?;
    if codec.schema.recv.get(&packet.command.to_string())!=bundled.schema.recv.get(&packet.command.to_string()){return Err(bad());}
    crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|bad())
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options{saved:Value,pub(crate) fight:bool,pub(crate) skip:bool,pub(crate) claim_box:bool,pub(crate) claim_order:bool,pub(crate) next:bool,pub(crate) dry:bool,pub(crate) floors:u8,pub(crate) rounds:u16}
impl Options{
    pub(crate) fn parse(saved:Option<&Value>)->Result<Self>{
        let saved=saved.cloned().unwrap_or(Value::Null);
        // The real desktop wrapper uses `saved or {}`. Only the whole-row
        // false/zero/empty forms are defaults; known fields remain strict.
        let empty=match &saved{Value::Null=>true,Value::Bool(value)=>!*value,Value::Number(value)=>value.as_f64()==Some(0.0),Value::String(value)=>value.is_empty(),Value::Array(value)=>value.is_empty(),Value::Object(_)=>false};
        let fallback=serde_json::Map::new();let row=if empty{&fallback}else{saved.as_object().ok_or_else(bad)?};
        let flag=|key:&str,default:bool|row.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
        let integer=|key:&str,default:u32,maximum:u32|row.get(key).map_or(Ok(default),|v|v.as_u64().and_then(|v|u32::try_from(v).ok()).filter(|n|*n<=maximum).ok_or_else(bad));
        let dry=flag("dry_run",false)?;let floors=integer("floors",3,3)? as u8;
        // The registered wrapper exits for floors=0 before it interprets the
        // other switches or max_rounds. Keep their original raw bytes only.
        if floors==0{return Ok(Self{fight:true,skip:true,claim_box:true,claim_order:true,next:true,dry,floors,rounds:240,saved});}
        let rounds=integer("max_rounds",240,500)? as u16;if rounds==0{return Err(bad());}
        let result=Self{fight:flag("do_fight",true)?,skip:flag("skip_fight",true)?,claim_box:flag("claim_box",true)?,claim_order:flag("claim_order",true)?,next:flag("next_floor",true)?,dry,floors,rounds,saved};Ok(result)
    }
    pub(crate) fn saved(&self)->&Value{&self.saved}
    pub(crate) fn writes(&self)->bool{!self.dry&&self.floors>0}
}
pub(crate) struct Rules(Value);
impl Rules{
    pub(crate) fn bundled()->Result<&'static Self>{
        static RULES:std::sync::OnceLock<std::result::Result<Rules,String>>=std::sync::OnceLock::new();
        RULES.get_or_init(||{let raw=crate::embedded_json::gunzip_bytes(include_bytes!("../../../data/gz/interstellar-native-rules.json.gz")).map_err(|_|bad())?;let value:Value=serde_json::from_slice(&raw).map_err(|_|bad())?;
            if value["schema"]!=2||value["originalRuntimeRules"]["maxFloor"]!=3||value["events"].as_object().is_none_or(|v|v.len()!=446)||value["buffs"].as_object().is_none_or(|v|v.len()!=143)||value["orders"].as_object().is_none_or(|v|v.len()!=2)||value["formation"].as_object().is_none_or(|v|v.len()!=12){return Err(bad());}Ok(Self(value))}).as_ref().map_err(Clone::clone)
    }
    pub(crate) fn event(&self,id:u32)->Result<&Value>{self.0["events"].get(id.to_string()).ok_or_else(bad)}
    pub(crate) fn kind(&self,id:u32)->Result<u32>{number(self.event(id)?,"type")}
    pub(crate) fn exchange(&self,id:u32)->Result<u32>{number(self.event(id)?,"exchange_id")}
    pub(crate) fn form(&self,id:u32)->Result<(u8,u32)>{let row=self.0["formation"].get(id.to_string()).ok_or_else(bad)?;let capacity=number(row,"capacity")?;if ![5,6].contains(&capacity){return Err(bad());}Ok((capacity as u8,number(row,"needLevel")?))}
    pub(crate) fn skip_level(&self)->u32{40}
    pub(crate) fn reward_rate(&self,map:u32)->Result<u64>{
        let config=self.0["maps"].as_object().ok_or_else(bad)?.values().find(|config|config["map_id"]==map||config["first_map_id"]==map).ok_or_else(bad)?;
        let difficulty=number(config,"difficulty")?;
        if !(1..=2).contains(&difficulty){return Err(bad());}
        self.0["constants"]["planes_reward_rate"]["val"].as_array().and_then(|values|values.get(difficulty as usize-1)).and_then(Value::as_u64).filter(|value|*value>0).ok_or_else(bad)
    }
    pub(crate) fn event_rewards(&self,event:u32,map:u32,level:u32)->Result<BTreeMap<u32,u64>>{
        let mut result=BTreeMap::<u32,u64>::new();let rate=self.reward_rate(map)?;
        for table in array(self.event(event)?,"reward_list")?{
            let table=table.as_u64().and_then(|value|u32::try_from(value).ok()).ok_or_else(bad)?;
            for(id,amount)in self.reward_table(table,level)?{
                let scaled=amount.checked_mul(rate).ok_or_else(bad)?;
                if scaled%1000!=0{return Err(bad());}
                let held=result.entry(id).or_default();*held=held.checked_add(scaled/1000).ok_or_else(bad)?;
            }
        }Ok(result)
    }
    pub(crate) fn buff(&self,id:u32)->Result<(u32,bool)>{let row=self.0["buffs"].get(id.to_string()).ok_or_else(bad)?;Ok((number(row,"quality")?,row["range"].as_array().ok_or_else(bad)?.is_empty()))}
    pub(crate) fn order_period(&self,period:u32)->Option<&serde_json::Map<String,Value>>{self.0["orders"].get(period.to_string())?.as_object()}
    pub(crate) fn reward_table(&self,id:u32,level:u32)->Result<BTreeMap<u32,u64>>{
        let rows=self.0["rewardTables"].get(id.to_string()).and_then(Value::as_array).ok_or_else(bad)?;
        let found=rows.iter().filter(|row|number(row,"min").is_ok_and(|min|level>=min)&&number(row,"max").is_ok_and(|max|level<=max)).collect::<Vec<_>>();if found.len()!=1{return Err(bad());}rewards(&found[0]["reward"])
    }
}
pub(crate) fn rewards(value:&Value)->Result<BTreeMap<u32,u64>>{
    let mut result=BTreeMap::<u32,u64>::new();for row in value.as_array().ok_or_else(bad)?{let pair=row.as_array().filter(|r|r.len()==2).ok_or_else(bad)?;let id=pair[0].as_u64().and_then(|v|u32::try_from(v).ok()).filter(|id|*id>0).ok_or_else(bad)?;let amount=pair[1].as_u64().filter(|v|*v>0).ok_or_else(bad)?;let held=result.entry(id).or_default();*held=held.checked_add(amount).ok_or_else(bad)?;}Ok(result)
}
#[path="interstellar_map.rs"]mod map;
pub(crate) use map::{MapState,Tile,Cycle};
#[path="interstellar_team.rs"]mod team;
pub(crate) use team::{Hero,Team,recovery_gain,verify_health};
#[path="interstellar_plan.rs"]mod plan;
pub(crate) use plan::{Plan,Phase,Progress,Offer,choose_tile,order_targets};
#[path="interstellar_snapshot.rs"]pub(crate) mod snapshot;
pub(crate) use snapshot::{Snapshot,Read,Control,native_snapshot,READ_COMMANDS};
#[path="interstellar_preview.rs"]mod preview;
pub(crate) use preview::{Preview,preview,PREVIEW_COMMANDS};
#[path="interstellar_proof.rs"]mod proof;
pub(crate) use proof::{verify_cleared_tile,verify_event_readback,verify_chest_readback,verify_order_readback,verify_offer_readback};
pub(crate) use proof::{delivered,control_body,validate_owned_control,validate_battle_input};
pub(crate) use crate::usegift::outbound;

#[cfg(all(test,windows))]
#[path="interstellar_domain_tests.rs"]mod tests;
