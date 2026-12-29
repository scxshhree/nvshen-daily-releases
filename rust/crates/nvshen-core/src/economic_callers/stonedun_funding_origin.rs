//! Pure original source/funding specifications, not Gate, native action or receipt factories.
use super::*;
use crate::{
    accounts::AccountGuard,
    settings::stonedun::{origin06::SourceCustody, Admission as StonedunAdmission},
    spending::Policy,
};
use sha2::{Digest, Sha256};
use std::{fmt, path::{Path, PathBuf}};

fn changed() -> String {
    "Stonedun source/funding specification has another original owner".into()
}

#[cfg(all(test, windows))]
thread_local! {
    pub(crate) static SOURCE30_CURRENT_HOOK:
        std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    pub(crate) static SOURCE30_WALKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[derive(Clone)]
pub(crate) struct StonedunSourceContext {
    execution: ExecutionAdmission,
    admission: StonedunAdmission,
    account: AccountGuard,
    sources: SourceCustody,
}

pub(crate) struct StonedunFundingSpec {
    context: StonedunSourceContext,
    journal: PathBuf,
    policy: Policy,
    policy_sha256: String,
}

impl fmt::Debug for StonedunSourceContext {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_struct("StonedunSourceContext")
            .field("sources", &self.sources)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for StonedunFundingSpec {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_struct("StonedunFundingSpec")
            .field("journal", &self.journal)
            .field("policy_sha256", &self.policy_sha256)
            .finish_non_exhaustive()
    }
}

impl ExecutionAdmission {
    pub(crate) fn stonedun_source_context(
        &self, admission: &StonedunAdmission, account: &AccountGuard,
    ) -> Result<StonedunSourceContext, String> {
        self.recheck_stonedun_admission(admission, account)?;
        let sources = admission.source_markers_current()?;
        let context = StonedunSourceContext {
            execution: self.clone(), admission: admission.clone(),
            account: account.clone(), sources,
        };
        context.check_current()?;
        Ok(context)
    }

    #[cfg(test)]
    pub(crate) fn stonedun_funding_spec(
        &self, admission: &StonedunAdmission, account: &AccountGuard,
    ) -> Result<StonedunFundingSpec, String> {
        let context = self.stonedun_source_context(admission, account)?;
        context.funding_current()
    }
}

impl StonedunSourceContext {
    pub(crate) fn funding_current(&self) -> Result<StonedunFundingSpec, String> {
        self.check_result_custody()?;
        if !self.admission.is_local_workspace() && self.sources.imported().is_none() {
            return Err(changed());
        }
        let policy = self.admission.stargod_policy_current()?;
        let raw = serde_json::to_vec(&policy).map_err(|_| changed())?;
        let specification = StonedunFundingSpec {
            context:self.clone(),
            journal:self.journal_path(),
            policy, policy_sha256:format!("{:X}", Sha256::digest(&raw)),
        };
        specification.check_current()?;
        Ok(specification)
    }

    pub(crate) fn require_owners(
        &self, execution: &ExecutionAdmission, admission: &StonedunAdmission,
        account: &AccountGuard,
    ) -> Result<(), String> {
        if !Arc::ptr_eq(&self.execution.origin, &execution.origin)
            || !self.admission.same(admission) || !self.account.same(account)
        {
            return Err(changed());
        }
        self.check_result_custody()
    }

    pub(crate) fn check_current(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        SOURCE30_WALKS.with(|count| count.set(count.get() + 1));
        self.check_result_custody()?;
        #[cfg(all(test, windows))]
        if let Some(hook) = SOURCE30_CURRENT_HOOK.with(|slot| slot.borrow_mut().take()) {
            hook();
        }
        self.sources.check_current(&self.admission, &self.account)?;
        self.check_result_custody()
    }

    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        self.execution.check_stonedun_result_owner(&self.admission, &self.account)?;
        self.sources.check_result_custody(&self.admission, &self.account)
    }

    pub(crate) fn sources(&self) -> &SourceCustody { &self.sources }
    pub(crate) fn manual_sweep_day(&self) -> Result<Option<i64>, String> {
        self.execution.complete_four_step()
            .filter(|s| s.key()=="stonedun" && s.is_manual() && self.execution.full_approval())
            .map(|s|s.day()).transpose()
    }
    pub(crate) fn admission(&self) -> &StonedunAdmission { &self.admission }
    pub(crate) fn journal_path(&self) -> PathBuf {
        self.admission.source().join("diamond_spending.sqlite3")
    }
    pub(crate) fn identity(&self) -> &str { self.admission.identity() }
    pub(crate) fn role(&self) -> &crate::login::gateway::Role { self.admission.role() }
    pub(crate) fn options(&self) -> &crate::stonedun::StonedunOptions {
        self.sources.options()
    }
}

impl StonedunFundingSpec {
    pub(crate) fn require_owners(
        &self, execution: &ExecutionAdmission, admission: &StonedunAdmission,
        account: &AccountGuard,
    ) -> Result<(), String> {
        self.context.require_owners(execution, admission, account)?;
        self.check_result_custody()
    }

    pub(crate) fn check_current(&self) -> Result<(), String> {
        self.check_result_custody()?;
        self.context.check_current()
    }

    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        self.context.check_result_custody()?;
        if (!self.context.admission.is_local_workspace() && self.context.sources.imported().is_none())
            || self.journal != self.context.journal_path()
        {
            return Err(changed());
        }
        self.context.admission.check_original_stargod_policy(&self.policy, &self.policy_sha256)
    }

    #[cfg(test)]
    pub(crate) fn sources(&self) -> &SourceCustody { self.context.sources() }
    #[cfg(test)]
    pub(crate) fn identity(&self) -> &str { self.context.identity() }
    #[cfg(test)]
    pub(crate) fn role(&self) -> &crate::login::gateway::Role { self.context.role() }
    #[cfg(test)]
    pub(crate) fn options(&self) -> &crate::stonedun::StonedunOptions {
        self.context.options()
    }
    pub(crate) fn journal_path(&self) -> &Path { &self.journal }
    #[cfg(test)]
    pub(crate) fn category(&self) -> &'static str { "stargod" }
    pub(crate) fn policy(&self) -> &Policy { &self.policy }
    pub(crate) fn policy_sha256(&self) -> &str { &self.policy_sha256 }
}
