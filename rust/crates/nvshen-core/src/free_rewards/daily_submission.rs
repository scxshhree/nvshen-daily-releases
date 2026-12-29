use super::{Engine, Kind, ResultSummary};
use crate::{economic_callers::DailySubmissionAdmission, login::gateway::Role};

impl Engine<'_> {
    pub(crate) async fn daily_submission(
        &self,
        admission: &DailySubmissionAdmission,
        role: &Role,
    ) -> ResultSummary {
        let prepared = async {
            self.journal
                .require_original_daily_submission_journal(admission.journal_path())?;
            if admission.identity() != self.identity {
                return Err("The dailytask account identity does not match this engine".into());
            }
            admission.recheck_role(role.rid, &role.server_id, &role.name)?;
            if !admission.options().dry() {
                self.journal.ensure_clear_with_approval(self.identity, "mainquest", self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            constraints.require_daily_submission(admission.clone(), role)?;
            self.basic_guard(&scope, &constraints).await?;
            Ok::<_, String>((scope, constraints))
        }
        .await;
        let (scope, constraints) = match prepared {
            Ok(value) => value,
            Err(cause) => return ResultSummary::failure("dailytask", cause),
        };
        let mut result = self
            .task_rewards_in_scope(admission.options().dry(), 50, false, &scope, &constraints)
            .await;
        result.task = "dailytask";
        result.evidence.insert(0, admission.options().evidence());
        if result.kind == Kind::Failed {
            return result;
        }
        if let Err(cause) = self.basic_guard(&scope, &constraints).await {
            return result.failed(cause);
        }
        result
    }
}

#[cfg(all(test, windows))]
#[path = "daily_submission_engine_tests.rs"]
pub(crate) mod tests;
