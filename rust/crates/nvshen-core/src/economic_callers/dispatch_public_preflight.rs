//! Whole-selection checks before login; no native read, receipt reservation or debit.
use super::*;

impl PreparedRead {
    pub(crate) fn public_preflight(&self) -> Result<(), String> {
        self.check_new_work()?;
        let saved = &self.preflight_saved;
        let plan = saved.plan();
        let phases = plan.phases();
        if plan.options().dry
            || !(phases.prepare_idle
                || phases.maintenance_idle
                || phases.claim
                || phases.assign
                || phases.refresh)
        {
            return Ok(());
        }
        let dispatch = phases.claim || phases.assign || phases.refresh;
        let idle = phases.prepare_idle || phases.maintenance_idle;
        let source = saved.source()?;
        let runtime = self.execution.reward.journal_path.with_file_name("caretaker.protected");
        let guard = crate::legacy_admission::PreflightGuard::capture_with_runtime(
            source,
            saved.identity(),
            if dispatch { "dispatch" } else { "hangji" },
            Some(&runtime),
        )?;
        if dispatch {
            guard.check_task(saved.identity(), "dispatch")?;
        }
        if phases.claim {
            guard.check_dispatch_claim_alias(saved.identity())?;
        }
        if idle {
            guard.check_task(saved.identity(), "hangji")?;
            crate::legacy_idle::preflight(source, self.role.rid, &self.role.server_id)?;
        }
        crate::receipts::Journal::new(&self.execution.reward.journal_path)
            .dispatch_public_preflight(
                saved.identity(),
                self.role.rid,
                &self.role.server_id,
                idle,
            )?;
        if phases.refresh && !plan.options().stop_on_coin {
            let spending_owner = crate::economic::role_owner::RoleOwner::capture(
                saved.identity(), self.role.rid, &self.role.server_id,
            ).map_err(|error| error.to_string())?;
            crate::spending::dispatch::public_preflight(
                &source.join("diamond_spending.sqlite3"),
                &spending_owner,
            )
            .map_err(|error| error.to_string())?;
        }
        guard.check_task(
            saved.identity(),
            if dispatch { "dispatch" } else { "hangji" },
        )?;
        self.check_new_work()
    }
}

impl AllRolesReadPreflight {
    pub(crate) fn public_preflight(&self) -> Result<(), String> {
        self.recheck()?;
        for prepared in &self.prepared {
            prepared.public_preflight()?;
        }
        self.recheck()
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_public_preflight_tests.rs"]
mod tests;
