use super::Constraints;
use crate::economic_callers::DailySubmissionAdmission;

impl Constraints {
    pub(crate) fn require_daily_submission(
        &self,
        admission: DailySubmissionAdmission,
        role: &crate::login::gateway::Role,
    ) -> Result<(), String> {
        admission.recheck_role(role.rid, &role.server_id, &role.name)?;
        let mut bounds = self
            .inner
            .lock()
            .map_err(|_| "Daily submission bounds unavailable")?;
        if bounds.daily_submission.is_some() {
            return Err("The original daily submission admission is already bound".into());
        }
        bounds.daily_submission = Some(admission);
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[path = "run_scope_daily_submission_tests.rs"]
mod tests;
