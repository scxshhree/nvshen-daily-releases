//! Live original group source and selector lifetime retained by the existing producer.
use crate::{
    cycle_groups::ActivityScope,
    settings::{cycle_groups::Original, festivalclaim::Original as StageOriginal},
};
use serde_json::Value;

#[derive(Clone)]
pub(crate) struct Binding {
    pub(crate) original: Original,
    pub(crate) scope: ActivityScope,
    at: tokio::time::Instant,
}

impl Binding {
    pub(crate) fn new(original: Original, scope: ActivityScope) -> Result<Self, String> {
        original.current()?;
        scope.require_source(&original.base().evidence())?;
        if &scope.cadence != original.cadence() {
            return Err(crate::cycle_groups::bad());
        }
        let value = Self { original, scope, at: tokio::time::Instant::now() };
        value.current()?;
        Ok(value)
    }

    pub(crate) fn current(&self) -> Result<(), String> {
        self.original.current()?;
        self.check_selection()
    }

    pub(super) fn current_for_stage(&self, stage: &StageOriginal) -> Result<(), String> {
        if stage.is_local_workspace() && self.original.base().same(stage) {
            // A local group has no override files and shares the stage's exact
            // settings owner. The stage independently rechecks it on exit.
            stage.current()?;
            return self.check_selection();
        }
        self.current()?;
        stage.current()
    }

    fn check_selection(&self) -> Result<(), String> {
        self.scope.validate()?;
        let now = u64::from(self.scope.at) + self.at.elapsed().as_secs();
        if crate::spending::server_day(self.scope.at.into()).ok()
            != i64::try_from(now).ok().and_then(|now| crate::spending::server_day(now).ok())
            || self.scope.expiry()?.is_some_and(|end| now >= u64::from(end))
        {
            return Err(crate::cycle_groups::bad());
        }
        Ok(())
    }

    pub(crate) fn source(&self) -> Result<Value, String> {
        self.current()?;
        let mut source = self.original.base().evidence();
        source["activityGroup"] = serde_json::to_value(&self.scope).map_err(|_| crate::cycle_groups::bad())?;
        Ok(source)
    }
}
