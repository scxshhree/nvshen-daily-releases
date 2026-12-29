//! Check both original aliases and dispatch maintenance, including guildbox entry.
use super::*;
use crate::settings::dispatch_claim::{Admission, Entry};
use std::sync::Arc;

impl Guard {
    pub(crate) fn check_dispatch_claim_alias(&self, identity: &str) -> Result<(), String> {
        self.check_task(identity, "dispatch")?;
        if let Some(projection) = &self.projection {
            check(projection, identity, "guildbox")?;
        }
        Ok(())
    }
}

pub(crate) struct DispatchSourceGuard {
    legacy: Guard,
    workspace: Option<crate::settings::recruit::LegacyCustody>,
}

impl DispatchSourceGuard {
    #[cfg(test)]
    pub(crate) fn acquire(
        folder: &Path,
        identity: &str,
        task: &str,
        workspace: Option<&crate::settings::dispatch_plan::Original>,
    ) -> Result<Self, String> {
        Self::acquire_with_runtime(folder, identity, task, workspace, None)
    }

    pub(crate) fn acquire_with_runtime(
        folder: &Path,
        identity: &str,
        task: &str,
        workspace: Option<&crate::settings::dispatch_plan::Original>,
        runtime_path: Option<&Path>,
    ) -> Result<Self, String> {
        if workspace.is_some_and(|original| original.source() != folder) {
            return Err("Original dispatch workspace moved".into());
        }
        let legacy = Guard::acquire_with_runtime(folder, identity, task, workspace.is_none(), runtime_path)?;
        let workspace = workspace.map(|original| {
            let owner = crate::settings::recruit::LegacyCustody::capture(folder, &legacy._file)?;
            original.check_workspace_owner(&owner)?;
            Ok::<_, String>(owner)
        }).transpose()?;
        let guard = Self { legacy, workspace };
        guard.check_task(identity, task)?;
        Ok(guard)
    }

    pub(crate) fn check_task(&self, identity: &str, task: &str) -> Result<(), String> {
        if let Some(workspace) = &self.workspace { workspace.current()?; }
        self.legacy.check_task(identity, task)
    }

    pub(crate) fn check_dispatch_claim_alias(&self, identity: &str) -> Result<(), String> {
        if let Some(workspace) = &self.workspace { workspace.current()?; }
        self.legacy.check_dispatch_claim_alias(identity)
    }
}

#[derive(Clone)]
pub(crate) struct DispatchLegacy {
    guard: Arc<DispatchSourceGuard>,
    identity: String,
    entry: Entry,
}
impl DispatchLegacy {
    pub(crate) fn acquire(admission: &Admission, identity: &str) -> Result<Self, String> {
        admission.recheck()?;
        let runtime = admission.caretaker_store_path();
        let guard = DispatchSourceGuard::acquire_with_runtime(admission.folder(), identity, "dispatch",
            admission.workspace_origin(), Some(&runtime))?;
        let value = Self {
            guard: Arc::new(guard),
            identity: identity.into(),
            entry: admission.entry(),
        };
        value.check()?;
        Ok(value)
    }
    pub(crate) fn check(&self) -> Result<(), String> {
        self.guard.check_dispatch_claim_alias(&self.identity)?;
        if let Some(projection) = &self.guard.legacy.projection {
            if self.entry == Entry::GuildBoxPart {
                check(projection, &self.identity, "dispatch")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "dispatch_claim_tests.rs"]
mod tests;
