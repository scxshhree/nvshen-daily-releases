//! Complete DAILY data and privately owned execution. Public DTOs never create authority.
#[path="daily_profile.rs"]
pub(crate) mod profile;
pub(crate) use crate::care::runtime_store::daily190::DailyStep;
#[path="daily_progress.rs"]
pub(crate) mod progress;
use serde::{Deserialize,Serialize};
use serde_json::Value;
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"完整日常原生选择或原始配置无效".into()}
pub(crate) const BRIDGED_PRODUCERS:&[&str]=&["bossrealm","sign","dailygift","7day","yueka","online","mail","friendenergy","feat","orderact","festival","arena","guildboss","recruit","donate","equipmake","element","heaven","actclaim","battlepass","endless2","dispatch","hangji","date","tower","stonedun","fastcombat"];
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum StepDisposition{Confirmed,AlreadySatisfied,ConfiguredNoAction,Preview,Deferred,ExplicitRejection,ReadFailed,NotStarted,HistoricalFence}
/// Copyable frozen capability set stored in the new versioned planner mode.
/// It describes selected producers; it cannot mint Session/receipt permission.
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Coverage {bits:u32}
impl Coverage {
    pub(crate) fn capture()->Result<Self>{
        if !crate::tasks::ENABLED.contains(&"actdaily"){return Err("完整日常收尾生产者尚未公开".into());}
        let mut bits=0;for(i,&key)in profile::KEYS.iter().enumerate(){
            if BRIDGED_PRODUCERS.contains(&key)&&crate::tasks::ENABLED.contains(&key){bits|=1u32.checked_shl(i as u32).ok_or_else(bad)?;}
        }let value=Self{bits};value.validate()?;Ok(value)
    }
    pub(crate) fn validate(&self)->Result<()>{
        let all=(1u32.checked_shl(profile::KEYS.len()as u32).ok_or_else(bad)?)-1;
        let gold=profile::KEYS.iter().position(|key|*key=="goldtouch").ok_or_else(bad)?;
        let mut bridged=0;for(i,key)in profile::KEYS.iter().enumerate(){if BRIDGED_PRODUCERS.contains(key){bridged|=1u32.checked_shl(i as u32).ok_or_else(bad)?;}}
        if self.bits&!all!=0||self.bits&(1u32<<gold)!=0||self.bits&!bridged!=0{return Err(bad());}Ok(())
    }
    pub(crate) fn keys(&self)->Result<Vec<&'static str>>{
        self.validate()?;Ok(profile::KEYS.iter().enumerate().filter(|(i,_)|self.bits&(1u32<<*i)!=0).map(|(_,key)|*key).collect())
    }
    pub(crate) fn contains(&self,key:&str)->Result<bool>{Ok(self.keys()?.contains(&key))}
}
/// Full original task rows, independent of settings::view's editable projection.
/// The physical Original remains held by ExecutionAdmission during actual work.
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlannerOriginal {schema:u8,revision:String,source:Value,tasks:Value,finalization_fences:std::collections::BTreeMap<String,bool>,blocked_fences:std::collections::BTreeMap<String,std::collections::BTreeMap<String,String>>}
impl PlannerOriginal {
    pub(crate) fn capture(original:&crate::settings::daily_complete::Original,fences:std::collections::BTreeMap<String,bool>,blocked:std::collections::BTreeMap<String,std::collections::BTreeMap<String,String>>)->Result<Self>{
        original.current()?;let source=original.evidence();let revision=source["settingsRevision"].as_str().ok_or_else(bad)?.to_owned();
        if original.source().is_none(){return Err("完整日常需要原始导入来源".into());}
        let value=Self{schema:1,revision,source,tasks:original.tasks().clone(),finalization_fences:fences,blocked_fences:blocked};value.validate()?;original.current()?;Ok(value)
    }
    pub(crate) fn validate(&self)->Result<()>{
        if self.schema!=1||!self.tasks.is_object()||self.revision.len()!=64||!self.revision.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())
            ||self.source["settingsRevision"]!=self.revision||self.source["completeTaskRows"]!=self.tasks||self.finalization_fences.len()>1000
            ||self.finalization_fences.keys().any(|key|key.len()!=64||!key.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase()))
            ||self.blocked_fences.keys().ne(self.finalization_fences.keys())||self.blocked_fences.values().any(|rows|rows.keys().any(|key|!profile::KEYS.contains(&key.as_str()))){return Err(bad());}Ok(())
    }
    pub(crate) fn require(&self,original:&crate::settings::daily_complete::Original)->Result<()>{
        self.validate()?;original.current()?;if original.evidence()!=self.source||original.tasks()!=&self.tasks{return Err(bad());}Ok(())
    }
    pub(crate) fn check_replay_inputs(&self,roles:&Value,accounts:&[crate::accounts::Summary],care:&Value)->Result<()>{
        self.validate()?;if crate::care::validate(&self.source["completeCare"])?!=crate::care::validate(care)?{return Err(bad());}
        let mut expected=std::collections::BTreeMap::new();let mut historical=std::collections::BTreeMap::new();
        for account in accounts.iter().filter(|account|account.enabled){
            let binding=account.primary_role.as_ref().ok_or_else(bad)?;
            let identity=crate::spending::identity(&account.account,account.channel.id(),binding.rid,&binding.server_id).map_err(|_|bad())?;
            let blocked=roles.get(&identity).and_then(|row|row.get("daily_finalization_blocked")).map_or(Ok(false),|v|v.as_bool().ok_or_else(bad))?;
            if expected.insert(identity,blocked).is_some(){return Err(bad());}
            let identity=crate::spending::identity(&account.account,account.channel.id(),binding.rid,&binding.server_id).map_err(|_|bad())?;
            let rows=roles.get(&identity).and_then(|row|row.get("daily_blocked")).cloned().unwrap_or_else(||serde_json::json!({}));
            let rows=serde_json::from_value::<std::collections::BTreeMap<String,String>>(rows).map_err(|_|bad())?;historical.insert(identity,rows);
        }
        if expected!=self.finalization_fences||historical!=self.blocked_fences{return Err(bad());}Ok(())
    }
    pub(crate) fn profile(&self,effective:&Value,identity:&str,excluded:&[String],retry:Option<&[String]>)->Result<profile::Profile>{
        self.validate()?;let blocked=*self.finalization_fences.get(identity).ok_or_else(bad)?;
        profile::Profile::caretaker(&self.tasks,effective,excluded,retry,blocked)?.with_historical_exclusions(self.blocked_fences.get(identity).ok_or_else(bad)?)
    }
}
