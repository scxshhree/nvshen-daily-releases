//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn trial_training_original(&self)->Result<crate::settings::trial_training::Original,String> {
        self.origin.trial_training.as_ref().map(Clone::clone).map_err(Clone::clone)
    }
    pub(crate) fn trial_training_options(&self,task:&str)->Result<crate::trial_training::Options,String> {
        self.recheck_settings()?;let original=self.trial_training_original()?;original.current()?;
        let mut options=crate::trial_training::Options::parse(crate::trial_training::Task::parse(task)?,Some(&original.options()[task]))?; if self.full_approval { match task { "training" => options.dry = false, "trial" => options.fight = true, _ => {} } }
        if !self.full_approval && options.writes()&&original.source().is_none() {return Err("请导入原始配置后使用試煉之境 / 訓練營".into());}
        Ok(options)
    }
    pub(crate) fn trial_training_public_preflight(&self,guard:&crate::accounts::AccountGuard,
        account:&str,channel:&str,role:&crate::login::gateway::Role,task:&str)->Result<(),String> {
        self.trial_training_options(task)?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let custody=guard.recruit_source_custody(account,channel,role).map_err(|error|error.to_string())?;
        custody.check_current()?;guard.recheck().map_err(|error|error.to_string())?;
        let original=self.trial_training_original()?;original.current()?;
        custody.check_current()
    }
}
