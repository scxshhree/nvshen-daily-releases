//! Retained settings/account admission; readonly input never constructs a mutation owner.
use super::*;
impl ExecutionAdmission {
    pub fn for_gem_shortcut(mut self, input: crate::gemrealm::GemShortcut) -> Result<Self, String> {
        if self.gem_shortcut.is_some() || self.gem_auto_occupy.is_some() || self.scheduler_dispatch.is_some() || self.exploration_owner.is_some() {
            return Err("寶石專殺只允许当前角色单次手动执行".into());
        }
        self.gem_shortcut = Some(input.normalized()?);
        self.gemrealm_options("gemrealm")?;
        Ok(self)
    }

    pub(crate) fn gem_shortcut(&self) -> Option<&crate::gemrealm::GemShortcut> {
        self.gem_shortcut.as_ref()
    }

    pub fn for_gem_auto_occupy(mut self, input: crate::gemrealm::AutoGemOccupation) -> Result<Self, String> {
        if self.gem_shortcut.is_some() || self.gem_auto_occupy.is_some() || self.scheduler_dispatch.is_some() || self.exploration_owner.is_some() {
            return Err("自动上宝石需要独立批次".into());
        }
        self.gem_auto_occupy = Some(input);
        self.gemrealm_options("gemrealm")?;
        Ok(self)
    }

    pub(crate) fn gem_auto_occupy(&self) -> Option<&crate::gemrealm::AutoGemOccupation> {
        self.gem_auto_occupy.as_ref()
    }

    pub(crate) fn for_gem_auto_row(mut self, index: usize) -> Self {
        if let Some(input) = &mut self.gem_auto_occupy {
            input.for_row(index);
        }
        self
    }

    pub(crate) fn gemrealm_original(&self) -> Result<crate::settings::gemrealm::Original, String> {
        self.origin
            .gemrealm
            .as_ref()
            .map(Clone::clone)
            .map_err(Clone::clone)
    }
    pub(crate) fn gemrealm_options(&self, task: &str) -> Result<crate::gemrealm::Options, String> {
        let original = self.gemrealm_original()?;
        self.gemrealm_options_from(task, &original)
    }

    pub(crate) fn gemrealm_options_from(
        &self, task: &str, original: &crate::settings::gemrealm::Original,
    ) -> Result<crate::gemrealm::Options, String> {
        self.recheck_settings()?;
        let task = crate::gemrealm::Task::parse(task)?;
        original.current()?;
        let effective = self.exploration_effective_options("gem", &original.options()[task.key()])?;
        let effective = if self.caretaker_exploration("gem")?.is_some() {
            if self.gem_shortcut().is_some() || self.gem_auto_occupy().is_some() {
                return Err("寶石專殺不能覆盖托管参数，未执行".into());
            }
            effective
        } else if let Some(shortcut) = self.gem_shortcut() {
            shortcut.apply(&effective)?
        } else if let Some(input) = self.gem_auto_occupy() {
            input.apply(&effective)?
        } else {
            crate::gemrealm::effective(&effective, None)?
        };
        let mut options = crate::gemrealm::Options::parse(task, Some(&effective))?;
        if self.full_approval {
            options.occupy = true;
        }
        if !self.full_approval && options.writes() && original.source().is_none() {
            return Err("请导入原始配置后使用寶石秘境".into());
        }
        Ok(options)
    }
    pub(crate) fn gemrealm_public_preflight(
        &self,
        guard: &crate::accounts::AccountGuard,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        task: &str,
    ) -> Result<(), String> {
        self.gemrealm_options(task)?;
        guard
            .require_original(account, channel, role)
            .map_err(|error| error.to_string())?;
        let custody = guard
            .recruit_source_custody(account, channel, role)
            .map_err(|error| error.to_string())?;
        custody.check_current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        let original = self.gemrealm_original()?;
        original.current()?;
        custody.check_current()
    }
}
