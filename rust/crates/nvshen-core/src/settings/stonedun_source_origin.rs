//! Retained source markers and explicit paid policy; neither grants financial authority.
use super::*;
use crate::{accounts::AccountSourceMarker, spending::Policy};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SourceMarker {
    path: PathBuf,
    sha256: String,
}
impl SourceMarker {
    pub(crate) fn path(&self) -> &Path { &self.path }
    pub(crate) fn sha256(&self) -> &str { &self.sha256 }
}

#[derive(Clone)]
pub(crate) struct SourceCustody {
    admission: Admission,
    accounts: AccountSourceMarker,
    settings: SourceMarker,
    imported: Option<SourceMarker>,
}

impl fmt::Debug for SourceCustody {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_struct("StonedunSourceCustody")
            .field("accounts", &self.accounts)
            .field("settings", &self.settings)
            .field("imported", &self.imported)
            .finish_non_exhaustive()
    }
}

fn retained_document(original: &Original) -> Result<&Document> {
    original.check_result_custody()?;
    Ok(&original.0.document)
}

pub(super) fn capture_markers(
    protected_path: &Path, revision: &str, source: &Path, proof: Option<&ImportProof>,
) -> Result<(SourceMarker, Option<SourceMarker>)> {
    if !protected_path.is_absolute() || !source.is_absolute() { return Err(invalid()); }
    let imported = proof.filter(|proof| proof.has_caretaker_provenance()).map(|proof| -> Result<SourceMarker> {
        Ok(SourceMarker {
            path: source.into(),
            sha256: proof.original_provenance_sha256(source)?,
        })
    }).transpose()?;
    let settings = SourceMarker {
        path: protected_path.into(),
        sha256: revision.into(),
    };
    Ok((settings, imported))
}

fn retained_markers(original: &Original) -> Result<(SourceMarker, Option<SourceMarker>)> {
    original.check_result_custody()?;
    let (settings, imported) = &original.0.source_markers;
    if imported.is_none() && !original.is_local_workspace() { return Err(invalid()); }
    Ok((settings.clone(), imported.clone()))
}

fn paid_error() -> String {
    "The original explicit stargod spending policy or paid options are unavailable".into()
}

fn explicit_imported_policy(care: &Value, identity: &str) -> Result<Policy> {
    let root = care.as_object().ok_or_else(paid_error)?;
    let profile = match root.get("roles") {
        Some(roles) => roles.as_object().ok_or_else(paid_error)?.get(identity),
        None => None,
    };
    let spending = profile.unwrap_or(care).get("spending").ok_or_else(paid_error)?;
    let policy: Policy = serde_json::from_value(spending.clone()).map_err(|_| paid_error())?;
    policy.validate().map_err(|_| paid_error())?;
    Ok(policy)
}

pub(super) struct ExpectedPolicy {
    policy: Policy,
    raw: Vec<u8>,
    sha256: String,
}

fn capture_policy(admission: &Admission) -> Result<ExpectedPolicy> {
    admission.check_result_custody()?;
    let original = &admission.0.original;
    let document = retained_document(original)?;
    let policy = if original.is_local_workspace() {
        if !original.local_paid_enabled() { return Err(paid_error()); }
        let saved = crate::settings::recruit_policy::Captured::capture(
            document, &original.0.protected_path, Some(original.revision()),
        ).map_err(|_| paid_error())?;
        let selected = saved.select(admission.identity()).map_err(|_| paid_error())?
            .filter(|policy| policy.kind() == crate::settings::recruit_policy::OriginKind::ExplicitGuiSave)
            .ok_or_else(paid_error)?;
        selected.policy().clone()
    } else {
        let file = original.0.configs.get("unattended_settings.json")
            .and_then(Option::as_ref).ok_or_else(paid_error)?;
        let care = files::object(file.raw()).map_err(|_| paid_error())?;
        if document.archive.get("unattended_settings.json") != Some(&care) {
            return Err(paid_error());
        }
        let policy = explicit_imported_policy(&care, admission.identity())?;
        let saved = explicit_imported_policy(&document.care, admission.identity())?;
        if policy != saved { return Err(paid_error()); }
        policy
    };
    let raw = serde_json::to_vec(&policy).map_err(|_| paid_error())?;
    let sha256 = format!("{:X}", Sha256::digest(&raw));
    Ok(ExpectedPolicy { policy, raw, sha256 })
}

fn retained_policy(admission: &Admission) -> Result<&ExpectedPolicy> {
    admission.check_result_custody()?;
    admission.0.expected_policy.get_or_init(|| capture_policy(admission))
        .as_ref().map_err(Clone::clone)
}

impl Admission {
    pub(crate) fn source_markers_current(&self) -> Result<SourceCustody> {
        self.recheck_current()?;
        let accounts = self.account_guard().stonedun_source_marker(
            self.account(), self.channel(), self.role(),
        ).map_err(|_| invalid())?;
        let (settings, imported) = retained_markers(&self.0.original)?;
        let sources = SourceCustody {
            admission: self.clone(), accounts, settings, imported,
        };
        sources.check_current(self, self.account_guard())?;
        Ok(sources)
    }

    pub(crate) fn stargod_policy_current(&self) -> Result<Policy> {
        self.recheck_current()?;
        let options = self.options();
        if options.non_consuming() || !options.star_full()
            || !options.selected_kinds().contains(&6)
        {
            return Err(paid_error());
        }
        let policy = retained_policy(self)?.policy.clone();
        self.recheck_current()?;
        Ok(policy)
    }

    pub(crate) fn check_original_stargod_policy(
        &self, policy: &Policy, sha256: &str,
    ) -> Result<()> {
        self.check_result_custody()?;
        let expected = retained_policy(self)?;
        let raw = serde_json::to_vec(policy).map_err(|_| paid_error())?;
        if raw != expected.raw || expected.sha256 != sha256
        {
            return Err(paid_error());
        }
        Ok(())
    }
}

impl SourceCustody {
    pub(crate) fn accounts(&self) -> &AccountSourceMarker { &self.accounts }
    pub(crate) fn settings(&self) -> &SourceMarker { &self.settings }
    pub(crate) fn imported(&self) -> Option<&SourceMarker> { self.imported.as_ref() }
    pub(crate) fn options(&self) -> &StonedunOptions { self.admission.options() }

    pub(crate) fn check_result_custody(
        &self, admission: &Admission, account: &AccountGuard,
    ) -> Result<()> {
        if !self.admission.same(admission) || !admission.account_is(account) {
            return Err(invalid());
        }
        self.admission.check_result_custody()?;
        self.accounts.check_result_custody(
            account, admission.account(), admission.channel(), admission.role(),
        ).map_err(|_| invalid())?;
        let (settings, imported) = retained_markers(&self.admission.0.original)?;
        if self.settings != settings || self.imported != imported {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn check_current(
        &self, admission: &Admission, account: &AccountGuard,
    ) -> Result<()> {
        self.check_result_custody(admission, account)?;
        admission.recheck_current()?;
        self.check_result_custody(admission, account)
    }
}

#[cfg(all(test, windows))]
#[path = "stonedun_origin_tests.rs"]
mod tests;
