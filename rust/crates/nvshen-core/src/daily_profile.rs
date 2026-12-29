//! Original SIMPLE_DAILY_FLOW normalization. Data is derived, never saved or wire authority.
use serde::{Deserialize,Serialize};
use serde_json::{json,Map,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"原始日常任务、补做范围或角色方案无效".into()}
pub(crate) const KEYS:&[&str]=&["hangji","sign","dailygift","7day","yueka","online","mail","friendenergy","goldtouch","date","recruit","tower","stonedun","arena","donate","equipmake","guildboss","dispatch","fastcombat","element","heaven","bossrealm","endless2","feat","orderact","battlepass","festival","actclaim"];
pub(crate) const TAIL:&[&str]=&["orderact","battlepass","festival","actclaim"];
pub(crate) const FINALIZER: &str = "$finalizer";

pub(crate) fn display_key(key: &str) -> Result<&'static str> {
    if key == FINALIZER {
        return Ok("actdaily");
    }
    KEYS.iter().copied().find(|name| *name == key).ok_or_else(bad)
}

/// Before login only saved controls are known. Role-specific fences are applied at entry.
pub(crate) fn manual_display_order(saved: &Value, refresh: bool) -> Result<Vec<String>> {
    Profile::manual(saved, refresh, &BTreeMap::new(), None, false)?
        .execution_order()
        .map(|key| display_key(key).map(str::to_owned))
        .collect()
}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    original:Value,params:Value,care:Value,keys:Vec<String>,tail:Vec<String>,excluded:Vec<String>,retry:Option<Vec<String>>,
    finalization_blocked:bool,owns_maintenance:Vec<String>,historical_exclusions:BTreeMap<String,String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manual_dispatch_refresh: Option<bool>,
}
fn row<'a>(params:&'a mut Value,key:&str)->Result<&'a mut Map<String,Value>> {
    let object=params.as_object_mut().ok_or_else(bad)?;
    object.entry(key).or_insert_with(||json!({})).as_object_mut().ok_or_else(bad)
}
fn set(params:&mut Value,key:&str,values:Value)->Result<()> {row(params,key)?.extend(values.as_object().ok_or_else(bad)?.clone());Ok(())}
fn default(params:&mut Value,key:&str,field:&str,value:Value)->Result<()> {row(params,key)?.entry(field).or_insert(value);Ok(())}
fn number(params:&Value,key:&str,field:&str,default:u64,max:Option<u64>)->Result<u64> {
    let n=params.get(key).and_then(|v|v.get(field)).map_or(Ok(default),|v|v.as_u64().ok_or_else(bad))?;
    if max.is_some_and(|max|n>max){return Err(bad());}Ok(n)
}
fn flag(params:&Value,key:&str,field:&str,default:bool)->Result<bool> {params.get(key).and_then(|v|v.get(field)).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad))}
fn names(values:&[String])->Result<()> {
    let mut seen=BTreeSet::new();if values.iter().any(|name|!KEYS.contains(&name.as_str())||!seen.insert(name)){return Err(bad());}Ok(())
}
fn saved_names(value: &Value) -> Result<Vec<String>> {
    value.as_array().ok_or_else(bad)?.iter().map(|name| {
        name.as_str().filter(|name| KEYS.contains(name)).map(str::to_owned).ok_or_else(bad)
    }).collect()
}
/// Derive the normal daily button configuration without creating a runnable plan.
pub fn simple_daily_profile(saved: &Value, dispatch_refresh_diamonds: bool) -> Result<(Vec<String>, Value)> {
    let params = manual_parameters(saved, dispatch_refresh_diamonds)?;
    let keys = selected_keys(&params, true)?.into_iter().map(str::to_owned).collect();
    Ok((keys, params))
}

fn manual_parameters(saved: &Value, refresh: bool) -> Result<Value> {
    let empty = json!({});
    derive_parameters(if saved.is_null() { &empty } else { saved }, Some(refresh), false)
}

fn selected_keys(params: &Value, manual_order: bool) -> Result<Vec<&'static str>> {
    let passes = flag(params, "actchain", "claim_passes", true)?;
    let festival = flag(params, "actchain", "claim_festival", true)?;
    let mut selected = KEYS.iter().copied().filter(|&key| {
        (key != "festival" || festival) && (!["orderact", "battlepass"].contains(&key) || passes)
    }).collect::<Vec<_>>();
    if manual_order {
        // Match the published Python daily order without reinterpreting stored v8 plans or coverage bits.
        let endless = selected.iter().position(|key| *key == "endless2").ok_or_else(bad)?;
        let dispatch = selected.iter().position(|key| *key == "dispatch").ok_or_else(bad)?;
        selected.remove(endless);
        selected.insert(dispatch, "endless2");
    }
    Ok(selected)
}

fn derive_parameters(saved: &Value, refresh: Option<bool>, caretaker: bool) -> Result<Value> {
        let object=saved.as_object().ok_or_else(bad)?;
        for key in KEYS.iter().copied().chain(["actchain","festivalclaim"]) {if let Some(value)=object.get(key).filter(|v|!v.is_object()){if !caretaker||key!="endless2"||crate::endless2::Options::complete_daily(value).is_err(){return Err(bad());}}}
        for field in ["dry_run","do_gameplay","claim_festival","claim_passes"] {flag(saved,"actchain",field,false)?;}
        let mut params=saved.clone();
        if caretaker {
            if let Some(value)=object.get("endless2").filter(|v|!v.is_object()){params["endless2"]=crate::endless2::Options::complete_daily(value)?.derived().cloned().ok_or_else(bad)?;}
            for key in KEYS{row(&mut params,key)?;}
        }
        default(&mut params,"actchain","claim_festival",json!(true))?;default(&mut params,"actchain","claim_passes",json!(true))?;
        let orders=number(saved,"dispatch","max_orders",100,None)?.min(100);
        let refresh_cap=number(saved,"dispatch","refresh_max",1000,None)?.min(1000);
        let rules:Value=serde_json::from_str(include_str!("../../../data/daily-native-rules.json")).map_err(|_|bad())?;
        if rules["schema"]!=1||rules["dailyKeys"]!=json!(KEYS)||rules["chestThresholds"]!=json!([25,50,75,100]){return Err(bad());}
        let mut maintenance=rules["dispatchDefaults"].clone();let m=maintenance.as_object_mut().ok_or_else(bad)?;
        m.insert("max_orders".into(),json!(orders));m.insert("max_refresh".into(),json!(refresh_cap));m.insert("idle_enabled".into(),json!(true));
        let tower_buy=number(saved,"tower","max_buy",1,None)?.min(1);let stone_sweep=number(saved,"stonedun","max_sweep",2,None)?.min(2);let boss_buy=number(saved,"guildboss","buy_limit",1,None)?.min(1);
        for(key,values)in [
            ("actchain",json!({"do_gameplay":true,"dry_run":false})),
            ("recruit",json!({"high_times":1,"normal_times":2,"friend_times":0,"allow_gold":false})),
            ("tower",json!({"max_buy":tower_buy})),("stonedun",json!({"max_sweep":stone_sweep,"do_challenge":false,"star_full":false})),
            ("arena",json!({"target_wins":5,"max_fights":10,"max_buy":0,"daily_only":false,"daily_five":true})),
            ("equipmake",json!({"dry_run":false,"base_id":0,"num":1,"times":1,"one_key":false})),
            ("guildboss",json!({"want":3,"buy_limit":boss_buy})),("endless2",json!({"daily_only":true,"resume_only":false})),
            ("dispatch",json!({"max_orders":maintenance["max_orders"],"maintenance":true,"gold_budget":Value::Null,"diamond_refresh":true,"unlimited":true,"options":maintenance,"quality_min":2,"only_diamond":true,"auto_refresh":true,"refresh_first":false,"refresh_max":refresh_cap,"auto_speedup":false})),
            ("fastcombat",json!({"times":5,"max_buy_gold":0,"buy_50":false})),
            ("element",json!({"dry_run":false,"challenge":true,"max_fight":10,"max_challenge":5,"sweep":true,"max_sweep":10,"buy_count":false,"buy_limit":0,"temple":0})),
            ("heaven",json!({"dry_run":false,"sweep":true,"max_sweep":4,"do_challenge":false,"buy_count":false,"claim":true,"free_draw":true})),
            ("bossrealm",json!({"dry_run":false,"challenge":true,"claim":true,"max_fights":2,"realm":0})),
        ]{set(&mut params,key,values)?;}
        default(&mut params,"date","times",json!(5))?;
        for field in ["clear_free","sweep"]{default(&mut params,"stonedun",field,json!(true))?;}
        let feat=number(&params,"feat","max_claim",5,Some(50))?.min(5);set(&mut params,"feat",json!({"max_claim":feat}))?;default(&mut params,"feat","dry_run",json!(false))?;
        let festival=number(&params,"festival","max_claim",60,Some(200))?.min(60);set(&mut params,"festival",json!({"max_claim":festival,"allow_closed":true}))?;default(&mut params,"festival","dry_run",json!(false))?;
        for field in ["dry_run","free_pyramid"]{flag(&params,"actclaim",field,false)?;}
        default(&mut params,"actclaim","dry_run",json!(false))?;default(&mut params,"actclaim","free_pyramid",json!(true))?;
        set(&mut params,"actclaim",json!({"pyramid_only":true,"bids":[993105],"generic_only":false}))?;
        for key in ["orderact","battlepass"]{
            let cap=number(&params,key,"max_claim",20,Some(50))?.min(20);set(&mut params,key,json!({"max_claim":cap}))?;
            default(&mut params,key,"claim",json!(true))?;default(&mut params,key,"dry_run",json!(false))?;
            for field in ["claim","dry_run"]{flag(&params,key,field,false)?;}
            if key=="orderact"{default(&mut params,key,"submit_tasks",json!(true))?;flag(&params,key,"submit_tasks",false)?;}
            else{for field in ["unlock_profitable","allow_meme_resources"]{default(&mut params,key,field,json!(true))?;flag(&params,key,field,false)?;}default(&mut params,key,"max_unlock_cost",json!(200))?;number(&params,key,"max_unlock_cost",200,Some(10000))?;}
        }
        if let Some(enabled)=refresh{set(&mut params,"dispatch",json!({"stop_on_coin":!enabled,"diamond_refresh":enabled}))?;if enabled{set(&mut params,"dispatch",json!({"refresh_max":1000}))?;}}
        Ok(params)
}

impl Profile {
    /// Hand-started original daily, without caretaker role overlays.
    pub(crate) fn manual(
        original: &Value,
        dispatch_refresh_diamonds: bool,
        historical_exclusions: &BTreeMap<String, String>,
        retry: Option<&[String]>,
        finalization_blocked: bool,
    ) -> Result<Self> {
        let mut params = manual_parameters(original, dispatch_refresh_diamonds)?;
        let controls = &params["actchain"];
        let mut exclusions = controls.get("excluded_keys").map(saved_names).transpose()?.unwrap_or_default();
        let mut seen = BTreeSet::new();
        exclusions.retain(|key| seen.insert(key.clone()));
        for key in historical_exclusions.keys() {
            if seen.insert(key.clone()) {
                exclusions.push(key.clone());
            }
        }
        if let Some(retry) = retry {
            names(retry)?;
        }
        let saved_retry = controls.get("retry_keys").filter(|value| !value.is_null()).map(saved_names).transpose()?;
        let retry = match (saved_retry, retry) {
            (Some(keys), requested) => {
                let mut seen = BTreeSet::new();
                Some(keys.into_iter().filter(|key| {
                    seen.insert(key.clone()) && requested.is_none_or(|requested| requested.contains(key))
                }).collect::<Vec<_>>())
            }
            (None, requested) => requested.map(|requested| requested.to_vec()),
        };
        let blocked = finalization_blocked || controls["skip_finalization"] == true;
        for key in KEYS {
            row(&mut params, key)?;
        }
        let mut profile = Self::from_parameters(original, params, &exclusions, retry.as_deref(), blocked, true)?;
        profile.manual_dispatch_refresh = Some(dispatch_refresh_diamonds);
        profile.with_historical_exclusions(historical_exclusions)
    }

    pub(crate) fn manual_dispatch_refresh(&self) -> Option<bool> {
        self.manual_dispatch_refresh
    }

    pub(crate) fn execution_order(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().map(String::as_str)
            .chain([FINALIZER])
            .chain(self.tail.iter().map(String::as_str))
    }

    /// The current Python caretaker GUI passes false explicitly at this boundary.
    /// Saved hidden values remain in original; the role profile supplies headroom and control.
    pub(crate) fn caretaker(original:&Value,effective:&Value,excluded:&[String],retry:Option<&[String]>,finalization_blocked:bool)->Result<Self> {
        let care=crate::care::validate(effective)?;
        if care["roles"].as_object().is_none_or(|roles|!roles.is_empty()){return Err(bad());}
        let headroom=care["dispatch"]["idle_headroom"].as_u64().ok_or_else(bad)?;
        let mut input=original.clone();if !input.is_object(){return Err(bad());}
        set(&mut input,"hangji",json!({"idle_headroom":headroom}))?;
        if care["dispatch"]["enabled"]==false {set(&mut input,"dispatch",json!({"max_orders":0,"claim_first":false}))?;}
        let mut excluded=excluded.to_vec();if !excluded.iter().any(|key|key=="goldtouch"){excluded.push("goldtouch".into());}
        if care["dispatch"]["enabled"]==false&&!excluded.iter().any(|key|key=="dispatch"){excluded.push("dispatch".into());}
        if care["dispatch"]["idle_enabled"]==false&&!excluded.iter().any(|key|key=="hangji"){excluded.push("hangji".into());}
        let mut derived=Self::normalize(&input,Some(false),&excluded,retry,finalization_blocked)?;
        derived.original=original.clone();derived.care=care;Ok(derived)
    }
    fn normalize(saved:&Value,refresh:Option<bool>,excluded:&[String],retry:Option<&[String]>,finalization_blocked:bool)->Result<Self> {
        let params=derive_parameters(saved,refresh,true)?;
        Self::from_parameters(saved,params,excluded,retry,finalization_blocked,false)
    }
    fn from_parameters(saved:&Value,mut params:Value,excluded:&[String],retry:Option<&[String]>,finalization_blocked:bool,manual_order:bool)->Result<Self> {
        names(excluded)?;if let Some(retry)=retry{names(retry)?;}
        let original=saved.clone();
        let mut selected=Vec::new();
        for key in selected_keys(&params,manual_order)?{
            if !excluded.iter().any(|old|old==key)&&retry.is_none_or(|retry|retry.iter().any(|old|old==key)){selected.push(key.to_owned());}
        }
        if let(Some(idle),Some(_))=(selected.iter().position(|key|key=="hangji"),selected.iter().position(|key|key=="dispatch")){
            selected.remove(idle);let dispatch=selected.iter().position(|key|key=="dispatch").ok_or_else(bad)?;selected.insert(dispatch+1,"hangji".into());
        }
        let tail=selected.iter().filter(|key|TAIL.contains(&key.as_str())).cloned().collect();let keys=selected.into_iter().filter(|key|!TAIL.contains(&key.as_str())).collect::<Vec<_>>();
        let owns_maintenance=["dispatch","hangji"].iter().filter(|key|keys.iter().any(|k|k==**key)).map(|key|(*key).to_owned()).collect();
        let headroom=number(&params,"hangji","idle_headroom",2000,Some(100000))?;set(&mut params,"dispatch",json!({"idle_headroom":headroom}))?;
        Ok(Self{original,params,care:Value::Null,keys,tail,excluded:excluded.to_vec(),retry:retry.map(|retry|retry.to_vec()),finalization_blocked,owns_maintenance,historical_exclusions:BTreeMap::new(),manual_dispatch_refresh:None})
    }
    pub(crate) fn with_historical_exclusions(mut self,blocked:&BTreeMap<String,String>)->Result<Self>{
        if blocked.keys().any(|key|!KEYS.contains(&key.as_str())||!self.excluded.contains(key)){return Err(bad());}self.historical_exclusions=blocked.clone();Ok(self)
    }
    /// Semantic receipt replay only; cannot create a live Step or reservation.
    pub(crate) fn require_complete_replay_v8(&self)->Result<()>{
        let expected=Self::caretaker(&self.original,&self.care,&self.excluded,self.retry.as_deref(),self.finalization_blocked)?
            .with_historical_exclusions(&self.historical_exclusions)?;
        if expected!=*self{return Err("Stored complete DAILY profile differs from original normalization".into());}Ok(())
    }
    pub(crate) fn effective_care_v8(&self)->&Value{&self.care}
    pub(crate) fn historical_exclusions(&self)->&BTreeMap<String,String>{&self.historical_exclusions}
    pub(crate) fn exclusions(&self)->&[String]{&self.excluded}
    pub(crate) fn retry_keys(&self)->Option<&[String]>{self.retry.as_deref()}
    pub(crate) fn original(&self)->&Value{&self.original}
    pub(crate) fn parameters(&self)->&Value{&self.params}
    pub(crate) fn step_parameters(&self,key:&str)->Result<&Value>{if !KEYS.contains(&key){return Err(bad());}self.params.get(key).ok_or_else(bad)}
    pub(crate) fn keys(&self)->&[String]{&self.keys}
    pub(crate) fn tail(&self)->&[String]{&self.tail}
    pub(crate) fn maintenance_keys(&self)->&[String]{&self.owns_maintenance}
    pub(crate) fn finalization_blocked(&self)->bool{self.finalization_blocked}
}

#[cfg(test)]
#[path="daily_profile_tests.rs"]
mod tests;
