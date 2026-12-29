//! Versioned native coordinator selection; original Daily work stays in the ledger.
use super::*;

#[derive(Clone,Copy,Deserialize,Serialize)]
#[serde(rename_all="snake_case")]
pub(in crate::care) enum Selection202 {NativeRecruitMaintenanceV1,NativeArenaMaintenanceV2,NativeRecruitArenaMaintenanceV3,NativeGuildbossMaintenanceV4,NativeArenaGuildbossMaintenanceV5,NativeRecruitGuildbossMaintenanceV6,NativeRecruitArenaGuildbossMaintenanceV7,NativeCompleteDailyV8{coverage:crate::daily_complete::Coverage}}

impl Ledger {
    pub(crate) fn plan_native315(&self,accounts:&[Summary],settings:&Value,server_now:i64)->Result<Option<Plan>> {
        let mode=match (daily_native315("recruit"),daily_native315("arena"),daily_native315("guildboss")) {
            (true,true,true)=>Selection202::NativeRecruitArenaGuildbossMaintenanceV7,
            (true,false,true)=>Selection202::NativeRecruitGuildbossMaintenanceV6,
            (false,true,true)=>Selection202::NativeArenaGuildbossMaintenanceV5,
            (false,false,true)=>Selection202::NativeGuildbossMaintenanceV4,
            (true,true,false)=>Selection202::NativeRecruitArenaMaintenanceV3,
            (false,true,false)=>Selection202::NativeArenaMaintenanceV2,
            (_,false,false)=>Selection202::NativeRecruitMaintenanceV1,
        };
        self.plan_mode315(accounts,settings,server_now,mode)
    }
    fn plan_mode315(&self,accounts:&[Summary],settings:&Value,server_now:i64,mode:Selection202)->Result<Option<Plan>> {
        let mode=Some(mode);
        let mut plan=self.plan_inner(accounts,settings,server_now,mode)?;
        if let Some(plan)=&mut plan {
            plan.witness=Some(Witness {accounts:accounts.to_vec(),settings:settings.clone(),at:server_now,selection202:mode,daily_v8:None});
        }
        Ok(plan)
    }
    pub(crate) fn plan_native202(&self,accounts:&[Summary],settings:&Value,server_now:i64)->Result<Option<Plan>> {
        let mode=Some(Selection202::NativeRecruitMaintenanceV1);
        let mut plan=self.plan_inner(accounts,settings,server_now,mode)?;
        if let Some(plan)=&mut plan {
            plan.witness=Some(Witness {accounts:accounts.to_vec(),settings:settings.clone(),at:server_now,selection202:mode,daily_v8:None});
        }
        Ok(plan)
    }
}
impl Witness {
    pub(in crate::care) fn replay202(&self,before:&Ledger)->Result<Option<Plan>> {
        if !matches!(self.selection202,Some(Selection202::NativeCompleteDailyV8{..}))&&self.daily_v8.is_some(){return Err(invalid());}
        match self.selection202 {
            Some(Selection202::NativeCompleteDailyV8{coverage})=>self.replay_complete_v8(before,coverage),
            None=>before.plan(&self.accounts,&self.settings,self.at),
            Some(Selection202::NativeRecruitMaintenanceV1)=>before.plan_native202(&self.accounts,&self.settings,self.at),
            Some(mode @ (Selection202::NativeArenaMaintenanceV2|Selection202::NativeRecruitArenaMaintenanceV3|Selection202::NativeGuildbossMaintenanceV4|Selection202::NativeArenaGuildbossMaintenanceV5|Selection202::NativeRecruitGuildbossMaintenanceV6|Selection202::NativeRecruitArenaGuildbossMaintenanceV7))=>
                before.plan_mode315(&self.accounts,&self.settings,self.at,mode),
        }
    }
}

pub(super) fn filter_daily202(choices:&mut BTreeMap<&str,Vec<SelectedAccount>>,
    excluded:&BTreeMap<String,Vec<String>>,retries:&BTreeMap<String,Option<Vec<String>>>,
    mode:Option<Selection202>)->Result<()> {
    if mode.is_none() {return Ok(());}
    if let Some(Selection202::NativeCompleteDailyV8{coverage})=mode{coverage.validate()?;return Ok(());}
    let daily=choices.get_mut("daily").ok_or_else(invalid)?;
    let mut admitted=BTreeSet::new();
    for account in daily.iter() {
        let blocked=excluded.get(&account.account).ok_or_else(invalid)?;
        let retry=retries.get(&account.account).ok_or_else(invalid)?;
        let native=match mode {
            Some(Selection202::NativeRecruitMaintenanceV1)=>vec!["recruit"],
            Some(Selection202::NativeArenaMaintenanceV2)=>vec!["arena"],
            Some(Selection202::NativeRecruitArenaMaintenanceV3)=>vec!["recruit","arena"],
            Some(Selection202::NativeGuildbossMaintenanceV4)=>vec!["guildboss"],
            Some(Selection202::NativeArenaGuildbossMaintenanceV5)=>vec!["arena","guildboss"],
            Some(Selection202::NativeRecruitGuildbossMaintenanceV6)=>vec!["recruit","guildboss"],
            Some(Selection202::NativeRecruitArenaGuildbossMaintenanceV7)=>vec!["recruit","arena","guildboss"],
            Some(Selection202::NativeCompleteDailyV8{..})|None=>return Err(invalid()),
        };
        if native.iter().any(|native|!blocked.iter().any(|key|key.as_str()==*native)
            &&retry.as_ref().is_none_or(|keys|keys.iter().any(|key|key.as_str()==*native))) {
            admitted.insert(account.identity.clone());
        }
    }
    daily.retain(|account|admitted.contains(&account.identity));
    Ok(())
}

pub(super) fn daily_native315(key:&str)->bool {
    let runnable=crate::plan(&[key.to_owned()]).is_ok_and(|plan|plan.runnable);
    #[cfg(all(test,windows))]
    let runnable=runnable||crate::tasks::recruit_entry180_fixture::admitted(&[key.to_owned()]);
    runnable&&["recruit","arena","guildboss"].contains(&key)
}
impl Plan {
    pub(crate) fn native_arena315(&self)->Result<bool> {
        if let Some(Selection202::NativeCompleteDailyV8{coverage})=self.witness()?.selection202{return coverage.contains("arena");}
        Ok(matches!(self.witness()?.selection202,Some(Selection202::NativeArenaMaintenanceV2|Selection202::NativeRecruitArenaMaintenanceV3|Selection202::NativeArenaGuildbossMaintenanceV5|Selection202::NativeRecruitArenaGuildbossMaintenanceV7)))
    }
    pub(crate) fn native_guildboss(&self)->Result<bool> {
        if let Some(Selection202::NativeCompleteDailyV8{coverage})=self.witness()?.selection202{return coverage.contains("guildboss");}
        Ok(matches!(self.witness()?.selection202,Some(Selection202::NativeGuildbossMaintenanceV4|Selection202::NativeArenaGuildbossMaintenanceV5|Selection202::NativeRecruitGuildbossMaintenanceV6|Selection202::NativeRecruitArenaGuildbossMaintenanceV7)))
    }
    pub(crate) fn daily_native_keys315(&self,identity:&str)->Result<Vec<String>> {
        if let Some(Selection202::NativeCompleteDailyV8{coverage})=self.witness()?.selection202{
            let profile=self.complete_profile_v8(identity)?;let allowed=coverage.keys()?;return Ok(profile.keys().iter().chain(profile.tail()).filter(|key|allowed.contains(&key.as_str())).cloned().collect());
        }
        let native=match self.witness()?.selection202 {
            Some(Selection202::NativeCompleteDailyV8{..})=>return Err(invalid()),
            None|Some(Selection202::NativeRecruitMaintenanceV1)=>vec!["recruit"],
            Some(Selection202::NativeArenaMaintenanceV2)=>vec!["arena"],
            Some(Selection202::NativeRecruitArenaMaintenanceV3)=>vec!["recruit","arena"],
            Some(Selection202::NativeGuildbossMaintenanceV4)=>vec!["guildboss"],
            Some(Selection202::NativeArenaGuildbossMaintenanceV5)=>vec!["arena","guildboss"],
            Some(Selection202::NativeRecruitGuildbossMaintenanceV6)=>vec!["recruit","guildboss"],
            Some(Selection202::NativeRecruitArenaGuildbossMaintenanceV7)=>vec!["recruit","arena","guildboss"],
        };
        Ok(self.daily_keys190(identity)?.into_iter().filter(|key|native.contains(&key.as_str())).collect())
    }
}
