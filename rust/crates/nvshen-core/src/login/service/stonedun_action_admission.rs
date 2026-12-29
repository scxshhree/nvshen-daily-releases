//! Original action/result views of the SAME retained read selection.
use super::*;
use crate::{
    economic_callers::stonedun_origin06::{
        StonedunFundingSpec, StonedunSourceContext,
    },
    run_scope::stonedun_clock::StonedunControlGuard,
};

impl ReadAdmission {
    pub(crate) fn source_context(&self) -> Result<StonedunSourceContext, String> {
        self.recheck()?;
        let source = self.0.execution.stonedun_source_context(&self.0.saved, &self.0.account)?;
        source.require_owners(&self.0.execution, &self.0.saved, &self.0.account)?;
        self.recheck()?;
        Ok(source)
    }

    pub(crate) fn require_source(
        &self, source: &StonedunSourceContext,
    ) -> Result<(), String> {
        source.require_owners(&self.0.execution, &self.0.saved, &self.0.account)
    }

    pub(crate) fn require_funding(
        &self, funding: &StonedunFundingSpec,
    ) -> Result<(), String> {
        funding.require_owners(&self.0.execution, &self.0.saved, &self.0.account)
    }

    pub(crate) fn original_selection(
        &self,
    ) -> Result<(ExecutionAdmission, SavedAdmission, AccountGuard), String> {
        self.check_original_custody()?;
        Ok((self.0.execution.clone(), self.0.saved.clone(), self.0.account.clone()))
    }

    /// Historical ownership only: no CURRENT reload and no new-I/O authority.
    pub(crate) fn check_original_custody(&self) -> Result<(), String> {
        self.0.execution.check_stonedun_result_owner(&self.0.saved, &self.0.account)
    }

    /// Historical receive time only; it cannot authorize another read or send.
    pub(crate) fn check_original_received_time(
        &self, native: &NativeTime, received_at: tokio::time::Instant, epoch: u64,
    ) -> Result<(), Cause> {
        self.check_original_custody().map_err(|_| Cause::ScopeChanged)?;
        self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?
            .original_received_time(native, received_at, epoch).map(|_| ())
    }

    pub(crate) fn check_result_live(&self) -> Result<(), String> {
        self.check_live()?;
        self.check_original_custody()?;
        self.check_live()
    }

    pub(crate) fn original_scope(&self) -> Result<RunScope, String> {
        self.check_original_custody()?;
        self.0.clock.lock().map_err(|_| "Original stonedun clock is unavailable".to_string())
            .map(|clock| clock.original_scope())
    }

    pub(crate) fn original_constraints(&self) -> Result<Constraints, String> {
        self.check_original_custody()?;
        self.0.clock.lock().map_err(|_| "Original stonedun clock is unavailable".to_string())
            .map(|clock| clock.original_constraints())
    }

    pub(crate) fn check_control_actor(
        &self, codec: &crate::codec::Codec, nonce: SessionNonce, role: Option<&Packet>,
        native: Option<&NativeClock>, epoch: u64,
    ) -> Result<(StonedunControlGuard, NativeTime), Cause> {
        self.check_clock_custody()?;
        let checked = self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?
            .check_control_actor(codec, nonce, role, native, epoch)?;
        #[cfg(all(test, windows))]
        clock29_current_boundary();
        self.recheck().map_err(|_| Cause::ScopeChanged)?;
        checked.0.server_time()?;
        Ok(checked)
    }

    pub(crate) fn result_clock_precheck(
        &self, codec: &crate::codec::Codec, nonce: SessionNonce, role: Option<&Packet>,
    ) -> Result<(), Cause> {
        self.check_result_live().map_err(|_| Cause::ScopeChanged)?;
        self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?
            .clock_query_precheck(codec, nonce, role)?;
        self.check_result_live().map_err(|_| Cause::ScopeChanged)
    }

    pub(crate) fn check_original_result_actor(
        &self, codec: &crate::codec::Codec, nonce: SessionNonce, role: Option<&Packet>,
        native: Option<&NativeClock>, epoch: u64,
    ) -> Result<(StonedunResultGuard, NativeTime), Cause> {
        self.check_result_live().map_err(|_| Cause::ScopeChanged)?;
        let checked = self.0.clock.lock().map_err(|_| Cause::ScopeChanged)?
            .check_result_actor(codec, nonce, role, native, epoch)?;
        self.check_result_live().map_err(|_| Cause::ScopeChanged)?;
        checked.0.server_time()?;
        Ok(checked)
    }
}

