//! Later selections reuse the same initial AdmissionOrigin and immutable source capture.
use super::*;
use crate::{
    dispatch_plan::{Entry, Plan, RoleBinding},
    login::gateway::Role,
    settings::dispatch_plan::Original,
};
use serde_json::Value;

#[derive(Clone)]
pub(crate) struct SavedDispatchPlan {
    owner: Arc<()>,
    execution: ExecutionAdmission,
    binding: RoleBinding,
    role: Role,
    entry: Entry,
    daily: Option<Value>,
    plan: Plan,
    caretaker: Option<Arc<crate::care::runtime_store::execution::RoleExecution>>,
    complete_v8:Option<Arc<crate::care::runtime_store::daily190::DailyDispatchJoint>>,
}

fn captured_plan(
    original: &Original,
    binding: RoleBinding,
    entry: Entry,
    daily: Option<&Value>,
) -> Result<Plan, String> {
    match entry {
        Entry::Maintenance if daily.is_none() => original.maintenance_plan(binding),
        Entry::Maintenance => Err("Daily progress cannot enter caretaker dispatch planning".into()),
        _ => original.plan(binding, entry, daily),
    }
}

impl ExecutionAdmission {
    fn retained_dispatch_original(&self) -> Result<&Original, String> {
        let original = self.origin.dispatch_plan.as_ref().map_err(Clone::clone)?;
        if !original.matches_context(
            self.revision.as_deref(),
            self.reward.legacy_source.as_deref(),
        ) {
            return Err("Original dispatch result belongs to another admission".into());
        }
        Ok(original)
    }
    pub(super) fn dispatch_plan_original(&self) -> Result<&Original, String> {
        self.recheck_settings()?;
        let original = self
            .origin
            .dispatch_plan
            .as_ref()
            .map_err(|error| error.clone())?;
        if !original.matches_context(
            self.revision.as_deref(),
            self.reward.legacy_source.as_deref(),
        ) {
            return Err("Dispatch settings belong to another initial execution context".into());
        }
        original.recheck()?;
        Ok(original)
    }

    fn saved_dispatch_plan(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        entry: Entry,
        daily: Option<&Value>,
    ) -> Result<SavedDispatchPlan, String> {
        let binding = RoleBinding::new(account, channel, role.rid, &role.server_id)?;
        let plan = captured_plan(self.dispatch_plan_original()?, binding.clone(), entry, daily)?;
        let plan = self.actchain_dispatch_plan(plan)?;
        let saved = SavedDispatchPlan {
            owner: Arc::new(()),
            execution: self.clone(),
            binding,
            role: role.clone(),
            entry,
            daily: daily.cloned(),
            plan,
            caretaker: None,
            complete_v8:None,
        };
        saved.recheck()?;
        Ok(saved)
    }

    pub(crate) fn saved_dispatch_manual(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<SavedDispatchPlan, String> {
        self.saved_dispatch_plan(account, channel, role, Entry::Manual, None)
    }

    // A later native adapter must establish this copied daily snapshot's freshness.
    pub(crate) fn saved_dispatch_daily(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        daily: &Value,
    ) -> Result<SavedDispatchPlan, String> {
        self.saved_dispatch_plan(account, channel, role, Entry::Daily, Some(daily))
    }

    pub(crate) fn saved_dispatch_maintenance(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<SavedDispatchPlan, String> {
        self.saved_dispatch_plan(account, channel, role, Entry::Maintenance, None)
    }
}

impl SavedDispatchPlan {
    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        let original = self.execution.retained_dispatch_original()?;
        let mut plan = match self.entry {
            Entry::ManualDaily | Entry::CompleteDailyV8 => self.complete_daily_result_plan_v8(original)?,
            Entry::Maintenance if self.daily.is_none() =>
                original.retained_maintenance_plan(self.binding.clone())?,
            Entry::Maintenance => return Err("Maintenance result contains daily progress".into()),
            _ => original.retained_plan(self.binding.clone(), self.entry, self.daily.as_ref())?,
        };
        if self.entry != Entry::ManualDaily {
            plan=self.execution.actchain_dispatch_plan(plan)?;
        }
        if let Some(bound) = &self.caretaker {
            plan = plan.with_caretaker_reservation(bound.evidence().clone())?;
        }
        if plan != self.plan {
            return Err("Original dispatch result plan or identity changed".into());
        }
        Ok(())
    }

    pub(crate) fn check_result_for(
        &self,
        execution: &ExecutionAdmission,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<(), String> {
        let binding = RoleBinding::new(account, channel, role.rid, &role.server_id)?;
        if !Arc::ptr_eq(&self.execution.origin, &execution.origin)
            || self.execution.revision != execution.revision
            || self.binding != binding
            || self.role.rid != role.rid
            || self.role.server_id != role.server_id
            || self.role.name != role.name
        {
            return Err("Original result belongs to another dispatch selection".into());
        }
        self.check_result_custody()
    }
    pub(crate) fn caretaker_owner(&self)
        -> Option<Arc<crate::care::runtime_store::execution::RoleExecution>> {
        self.caretaker.clone()
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.saved-plan.recheck");
        let original = self.execution.dispatch_plan_original()?;
        let mut plan = if matches!(self.entry, Entry::ManualDaily | Entry::CompleteDailyV8) {
            self.complete_daily_current_plan_v8(original)?
        }
        else{captured_plan(original,self.binding.clone(),self.entry,self.daily.as_ref())?};
        if self.entry != Entry::ManualDaily {
            plan=self.execution.actchain_dispatch_plan(plan)?;
        }
        if let Some(bound) = &self.caretaker {
            plan = plan.with_caretaker_reservation(bound.evidence().clone())?;
        }
        if plan != self.plan {
            return Err("Dispatch plan differs from its immutable initial settings capture".into());
        }
        Ok(())
    }

    pub(crate) fn recheck_for(
        &self,
        execution: &ExecutionAdmission,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<(), String> {
        let binding = RoleBinding::new(account, channel, role.rid, &role.server_id)?;
        if !Arc::ptr_eq(&self.execution.origin, &execution.origin)
            || self.execution.revision != execution.revision
            || self.binding != binding
            || self.role.rid != role.rid
            || self.role.server_id != role.server_id
        {
            return Err("Dispatch plan belongs to another initial admission or role identity".into());
        }
        self.recheck()
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && Arc::ptr_eq(&self.execution.origin, &other.execution.origin)
            && self.binding == other.binding
            && self.entry == other.entry
    }

    pub(crate) fn full_approval(&self) -> bool { self.execution.full_approval() }
    pub(crate) fn plan(&self) -> &Plan {
        &self.plan
    }

    pub(crate) fn check_paid_source(&self) -> Result<(), String> {
        self.execution.dispatch_plan_original()?.check_paid_source()
    }

    pub(crate) fn identity(&self) -> &str {
        self.binding.identity()
    }

    pub(crate) fn role(&self) -> &Role {
        &self.role
    }

    pub(crate) fn source(&self) -> Result<&Path, String> {
        Ok(self.execution.dispatch_plan_original()?.source())
    }

    pub(crate) fn revision(&self) -> Option<&str> {
        self.execution.revision.as_deref()
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_plan_admission_tests.rs"]
mod tests;

#[path = "dispatch_receipt_selection.rs"]
pub(crate) mod receipts;

#[path = "dispatch_read_admission.rs"]
pub(crate) mod read_admission;

#[path="dispatch_daily_v8_admission.rs"]
mod complete_daily_v8;
