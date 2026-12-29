//! Keep the original execution-admission Arc, actor and canonical journal path.
use super::*;
use crate::{
    assets::SessionNonce,
    login::gateway::Role,
    run_scope::{NativeTime, RunScope},
    settings::dispatch_claim::{Admission as Original, Entry},
    transport::Session,
};

#[derive(Clone)]
pub(crate) struct DispatchAdmission {
    owner: Arc<()>,
    original: ExecutionAdmission,
    row: Original,
    identity: String,
    role: Role,
    nonce: SessionNonce,
    scope: RunScope,
    clock: NativeTime,
}
impl ExecutionAdmission {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_claim_saved_origin(
        &self,
        saved: &crate::economic_callers::dispatch_plan::SavedDispatchPlan,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Result<DispatchAdmission, String> {
        saved.recheck_for(self, account, channel, role)?;
        let row = Original::from_saved_plan(self.dispatch_plan_original()?, saved.plan())?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        if saved.identity() != identity
            || self.reward.legacy_source.as_deref() != Some(row.folder())
        {
            return Err("The composed claim lost its original saved source or identity".into());
        }
        scope
            .selected_start(session, role)
            .map_err(|cause| cause.to_string())?;
        clock
            .server_time(session)
            .map_err(|cause| cause.to_string())?;
        let admission = DispatchAdmission {
            owner: Arc::new(()),
            original: self.clone(),
            row,
            identity,
            role: role.clone(),
            nonce: session.scope_nonce(),
            scope: scope.clone(),
            clock: clock.clone(),
        };
        admission.recheck()?;
        Ok(admission)
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_claim_origin(
        &self,
        entry: Entry,
        account: &str,
        channel: &str,
        role: &Role,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Result<DispatchAdmission, String> {
        self.recheck_settings()?;
        let row = self
            .origin
            .store
            .dispatch_claim_admission(self.revision.as_deref(), entry)?;
        if self.reward.legacy_source.as_deref() != Some(row.folder()) {
            return Err("Dispatch original execution source changed".into());
        }
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        scope
            .selected_start(session, role)
            .map_err(|cause| cause.to_string())?;
        clock
            .server_time(session)
            .map_err(|cause| cause.to_string())?;
        let admission = DispatchAdmission {
            owner: Arc::new(()),
            original: self.clone(),
            row,
            identity,
            role: role.clone(),
            nonce: session.scope_nonce(),
            scope: scope.clone(),
            clock: clock.clone(),
        };
        admission.recheck()?;
        Ok(admission)
    }
}
impl DispatchAdmission {
    pub(crate) fn check_result_session(&self, session: &Session) -> Result<(), String> {
        self.row.check_result_custody()?;
        if self.nonce != session.scope_nonce() || !session.is_connected() {
            return Err("Original claim result belongs to another actor".into());
        }
        self.scope.selected_start(session, &self.role)
            .map(|_| ()).map_err(|cause| cause.to_string())
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.original.recheck_settings()?;
        self.row.recheck()
    }
    pub(crate) fn check_session(&self, session: &Session) -> Result<(), String> {
        self.recheck()?;
        if self.nonce != session.scope_nonce() || !session.is_connected() {
            return Err("Dispatch execution admission belongs to another actor".into());
        }
        self.scope
            .selected_start(session, &self.role)
            .map_err(|cause| cause.to_string())?;
        Ok(())
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && Arc::ptr_eq(&self.original.origin, &other.original.origin)
            && self.nonce == other.nonce
            && self.identity == other.identity
    }
    pub(crate) fn row(&self) -> &Original {
        &self.row
    }
    pub(crate) fn role(&self) -> &Role {
        &self.role
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn scope(&self) -> &RunScope {
        &self.scope
    }
    pub(crate) fn clock(&self) -> &NativeTime {
        &self.clock
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.nonce
    }
    pub(crate) fn journal_path(&self) -> &Path {
        &self.original.reward.journal_path
    }
}
