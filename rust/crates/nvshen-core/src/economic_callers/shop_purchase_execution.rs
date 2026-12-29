//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn shop_purchase_original(
        &self,
    ) -> Result<crate::settings::shop_purchase::Original, String> {
        self.origin
            .shop_purchase
            .as_ref()
            .map(Clone::clone)
            .map_err(Clone::clone)
    }
    pub(crate) fn shop_purchase_options(
        &self,
        task: &str,
    ) -> Result<crate::shop_purchase::Options, String> {
        self.recheck_settings()?;
        let original = self.shop_purchase_original()?;
        original.current()?;
        let mut options = crate::shop_purchase::Options::for_task(task, original.options().get(task))?;
        if self.full_approval && task == "exchange" {
            options.dry = false;
        }
        if !self.full_approval && options.writes() && original.source().is_none() {
            return Err("请导入原始配置后使用商店购买".into());
        }
        Ok(options)
    }
    pub(crate) fn shop_purchase_public_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        task: &str,
    ) -> Result<(), String> {
        self.shop_purchase_options(task)?;
        guard
            .require_original(account, channel, role)
            .map_err(|error| error.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|error| error.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        let original = self.shop_purchase_original()?;
        original.current()?;
        custody.check_current()
    }
}
