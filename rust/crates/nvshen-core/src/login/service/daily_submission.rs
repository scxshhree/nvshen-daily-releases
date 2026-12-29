use super::{LoginService, Operation};
use crate::{
    free_rewards::{Engine, ResultSummary},
    login::gateway::Role,
    receipts::Journal,
    tasks::ExecutionAdmission,
    transport::Session,
};

pub(super) struct Context<'a> {
    pub(super) session: &'a Session,
    pub(super) journal: &'a Journal,
    pub(super) original: &'a ExecutionAdmission,
    pub(super) account: &'a str,
    pub(super) channel: &'a str,
    pub(super) role: &'a Role,
}

impl LoginService {
    pub(super) async fn run_daily_submission_alias(
        &self,
        operation: &Operation,
        context: Context<'_>,
    ) -> Result<ResultSummary, String> {
        self.active(operation)?;
        let admission = context.original.daily_submission_admission(
            context.account,
            context.channel,
            context.role,
        )?;
        admission.recheck_role(
            context.role.rid,
            &context.role.server_id,
            &context.role.name,
        )?;
        let engine = Engine::new(
            context.session,
            context.journal,
            admission.identity(),
            &operation.cancel,
        )?;
        Ok(engine.daily_submission(&admission, context.role).await)
    }
}

#[cfg(all(test, windows))]
#[path = "daily_submission_service_tests.rs"]
mod tests;
