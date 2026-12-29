//! DAILY-only views of the existing immutable scheduler plan.
use super::*;

impl Plan {
    pub(in crate::care) fn daily_identities190(&self)->Result<Vec<String>> {
        if self.kind!="daily" || self.accounts.is_empty() {return Err(invalid());}
        Ok(self.accounts.iter().map(|account|account.identity.clone()).collect())
    }
    pub(in crate::care) fn daily_time190(&self,server_now:i64)->Result<()> {
        if self.kind!="daily" || server_now<self.at || Moment::from_server(server_now)?.day!=self.day {
            #[cfg(test)]
            eprintln!("[daily190-native-time-refusal] kind={} plan_at={} server_now={} plan_day={} server_day={:?} accounts={}",
                self.kind,self.at,server_now,self.day,Moment::from_server(server_now).map(|moment|moment.day),self.accounts.len());
            return Err(invalid());
        }
        Ok(())
    }
    // One synchronous comparison derives the same immutable full Profile once.
    // Every live/current owner check remains in the caller at its original site.
    pub(in crate::care) fn daily_role_keys_match190(&self,identity:&str,keys:&[String],native_keys:&[String])->Result<bool>{
        if !self.native_complete_v8()?{
            return Ok(self.daily_keys190(identity)?==keys&&self.daily_native_keys315(identity)?==native_keys);
        }
        let profile=self.complete_profile_v8(identity)?;
        let actual=profile.keys().iter().chain(profile.tail()).cloned().collect::<Vec<_>>();
        if actual!=keys{return Ok(false);}
        let coverage=match self.witness()?.selection202{
            Some(super::native202::Selection202::NativeCompleteDailyV8{coverage})=>coverage,
            _=>return Err(invalid()),
        };
        let allowed=coverage.keys()?;
        let actual_native=profile.keys().iter().chain(profile.tail()).filter(|key|allowed.contains(&key.as_str())).cloned().collect::<Vec<_>>();
        Ok(actual_native==native_keys)
    }
    pub(crate) fn daily_keys190(&self,identity:&str)->Result<Vec<String>> {
        if self.native_complete_v8()?{let profile=self.complete_profile_v8(identity)?;return Ok(profile.keys().iter().chain(profile.tail()).cloned().collect());}
        self.daily_identities190()?;
        let account=self.accounts.iter().find(|account|account.identity==identity).ok_or_else(invalid)?;
        let excluded=self.daily_excluded.get(&account.account).ok_or_else(invalid)?;
        let retry=self.daily_retry.get(&account.account).ok_or_else(invalid)?;
        let keys=retry.clone().unwrap_or_else(||DAILY_KEYS.iter().map(|key|(*key).to_owned()).collect());
        let mut seen=BTreeSet::new();
        if keys.iter().any(|key|!DAILY_KEYS.contains(&key.as_str())||!seen.insert(key.clone())) {return Err(invalid());}
        Ok(keys.into_iter().filter(|key|!excluded.contains(key)).collect())
    }
    pub(crate) fn daily_accounts190(&self,accounts:&[Summary])->Result<()> {
        self.daily_identities190()?;
        if accounts.len()!=self.accounts.len() {return Err(invalid());}
        let mut seen=BTreeSet::new();
        for account in accounts {
            let selected=SelectedAccount::capture(account)?;
            let original=self.witness()?.accounts.iter().find(|row|row.id==account.id).ok_or_else(invalid)?;
            if !seen.insert(selected.identity.clone()) || !self.accounts.iter().any(|planned|
                planned.id==selected.id&&planned.identity==selected.identity)
                || serde_json::to_value(original).map_err(|_|invalid())?!=serde_json::to_value(account).map_err(|_|invalid())? {
                return Err(invalid());
            }
        }
        Ok(())
    }
    pub(in crate::care) fn daily_profile190(&self,identity:&str,profile:&Value)->Result<()> {
        self.daily_identities190()?;
        if !self.accounts.iter().any(|account|account.identity==identity)
            || self.settings!=care::for_identity(profile,identity)? {return Err(invalid());}
        self.daily_keys190(identity).map(|_|())
    }
}

pub(crate) fn validate_daily_maintenance190(accounts:&[Summary],settings:&Value)->Result<()> {
    let settings=care::validate(settings)?;
    for account in selected_accounts(accounts)? {
        let profile=care::for_identity(&settings,&account.identity)?;
        if profile["daily"]["enabled"]==true {
            if !crate::daily_complete::Coverage::capture().is_ok_and(|coverage|coverage.keys().is_ok_and(|keys|keys.len()==27)) {
                return Err("Native DAILY tasks remain disabled until qualification".into());
            }
        }
        if profile["exploration"]["enabled"]==true {
            for kind in ["interstellar","labyrinth"] {
                if profile["exploration"][kind]==true && !crate::plan(&[kind.to_owned()]).is_ok_and(|plan|plan.runnable) {
                    return Err("所选探索托管模块尚未开放".into());
                }
            }
        }
        if profile["goldtouch"]["enabled"]==true&&!crate::plan(&["goldtouch".into()]).is_ok_and(|plan|plan.runnable){return Err("Scheduled point-gold native producer unavailable".into());}
    }
    Ok(())
}
impl Ledger {
    pub(in crate::care) fn scheduler_wake190(&self,accounts:&[Summary],settings:&Value)->Result<Option<i64>> {
        validate_daily_maintenance190(accounts,settings)?;
        let maintenance=self.maintenance_wake(accounts,settings)?;
        if self.value["enabled"]!=true {return Ok(None);}
        let settings=care::validate(settings)?;
        let mut earliest=maintenance;
        for account in selected_accounts(accounts)? {
            let profile=care::for_identity(&settings,&account.identity)?;let row=self.row(&account.identity);
            if profile["exploration"]["enabled"]==true {
                for kind in ["interstellar","labyrinth"] {
                    if profile["exploration"][kind]==true&&!protected(row,&format!("{kind}_state")) {
                        let due=timestamp(row.get(due_field(kind)))?.ceil();
                        if due>=i64::MAX as f64{return Err(invalid());}
                        let due=due as i64;earliest=Some(earliest.map_or(due,|old|old.min(due)));
                    }
                }
            }
            if profile["goldtouch"]["enabled"]==true&&!protected(row,"goldtouch_state"){let due=timestamp(row.get("goldtouch_next_at"))?.ceil();if due>=i64::MAX as f64{return Err(invalid());}let due=due as i64;earliest=Some(earliest.map_or(due,|old|old.min(due)));}
            if profile["gem"]["enabled"]==true&&!protected(row,"gem_state"){let due=timestamp(row.get("gem_next_at"))?.ceil();if due>=i64::MAX as f64{return Err(invalid());}let due=due as i64;earliest=Some(earliest.map_or(due,|old|old.min(due)));}
            if profile["daily"]["enabled"]==true&&!protected(row,"daily_state") {
                let due=timestamp(row.get("daily_next_at"))?.ceil();
                if due>=i64::MAX as f64 {return Err(invalid());}
                let due=due as i64;earliest=Some(earliest.map_or(due,|old|old.min(due)));
            }
        }
        Ok(earliest)
    }
}
