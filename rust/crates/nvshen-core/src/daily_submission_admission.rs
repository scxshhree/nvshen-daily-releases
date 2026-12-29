use super::ExecutionAdmission;
use crate::{legacy_admission::Guard, login::gateway::Role, tasks::daily_submission::Options};
use std::sync::Arc;

struct Held {
    original: ExecutionAdmission,
    options: Options,
    identity: String,
    role: Role,
    legacy: Option<Guard>,
}

#[derive(Clone)]
pub(crate) struct Admission(Arc<Held>);

impl ExecutionAdmission {
    pub(crate) fn daily_submission_admission(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<Admission, String> {
        self.recheck_settings()?;
        let original = self
            .origin
            .store
            .daily_submission_original(self.revision.as_deref())?;
        if original.revision != self.revision
            || original.source != self.reward.legacy_source
            || self.reward.params.get("dailytask") != Some(&original.row)
        {
            return Err(
                "The original dailytask row or legacy source does not match admission".into(),
            );
        }
        let options = Options::from_original(Some(&original.row))?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|cause| cause.to_string())?;
        let legacy = if options.dry() {
            None
        } else {
            if self.revision.is_none() {
                return Err("Save the original dailytask settings before submission".into());
            }
            let source = original
                .source
                .as_deref()
                .ok_or("Import the original settings before daily submission")?;
            let guard = Guard::acquire(source, &identity, "dailytask")?;
            guard.check_task(&identity, "mainquest")?;
            Some(guard)
        };
        let held = Admission(Arc::new(Held {
            original: self.clone(),
            options,
            identity,
            role: role.clone(),
            legacy,
        }));
        held.recheck_role(role.rid, &role.server_id, &role.name)?;
        Ok(held)
    }
}

impl Admission {
    pub(crate) fn options(&self) -> &Options {
        &self.0.options
    }

    pub(crate) fn identity(&self) -> &str {
        &self.0.identity
    }

    pub(crate) fn journal_path(&self) -> &std::path::Path {
        &self.0.original.reward.journal_path
    }

    pub(crate) fn recheck_role(&self, rid: u32, server: &str, name: &str) -> Result<(), String> {
        let held = &self.0;
        if held.role.rid != rid || held.role.server_id != server || held.role.name != name {
            return Err("The dailytask actor role does not match its original admission".into());
        }
        held.original.recheck_settings()?;
        let fresh = held
            .original
            .origin
            .store
            .daily_submission_original(held.original.revision.as_deref())?;
        if fresh.revision != held.original.revision
            || fresh.source != held.original.reward.legacy_source
            || &fresh.row != held.options.original()
            || held.original.reward.params.get("dailytask") != Some(&fresh.row)
        {
            return Err("The original dailytask row, source or revision changed".into());
        }
        if !held.options.dry() {
            let legacy = held
                .legacy
                .as_ref()
                .ok_or("The original daily fence is not held")?;
            legacy.check_task(&held.identity, "dailytask")?;
            legacy.check_task(&held.identity, "mainquest")?;
        }
        held.original.recheck_settings()
    }
}

#[cfg(all(test, windows))]
#[path = "daily_submission_admission_tests.rs"]
mod tests;
