//! Immutable recruit settings/account custody, never an action or spending permit.
use super::account_source::Custody;
pub(crate) use super::source_files::{JournalCustody,LegacyCustody,ExclusiveLegacyCustody,DeferredJournalCustody,ReadOnlyLegacyCustody};
use super::source_files::{self, Directory, SourceFile, CONFIGS};
use super::{default_document, digest, local_workspace, publication, view, Document, Result, Store, MAX_BYTES};
use crate::{
    accounts::{AccountGuard, AccountSourceMarker},
    credentials,
    login::gateway::Role,
    recruit_domain::RecruitOptions,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn invalid() -> String {
    "Original recruit settings, source or account custody changed; no evidence was reset".into()
}

fn checked<T>(result: std::result::Result<T, impl std::fmt::Display>) -> Result<T> {
    result.map_err(|_| invalid())
}

fn original_document(raw: Option<&[u8]>) -> Result<Document> {
    let Some(raw) = raw else {
        return Ok(default_document());
    };
    let text = checked(std::str::from_utf8(raw))?;
    let plain = checked(credentials::unprotect(text))?;
    // The shared bounded parser rejects duplicate keys before a map can hide them.
    checked(serde_json::from_value(checked(source_files::object(
        &plain,
    ))?))
}

fn parent(path: &Path) -> Result<&Path> {
    path.parent()
        .filter(|path| path.is_absolute())
        .ok_or_else(invalid)
}

fn recheck_directory(path: &Path, directory: Option<&Directory>) -> Result<()> {
    checked(match directory {
        Some(directory) => directory.recheck(),
        None => source_files::absent(path),
    })
}

/// Provenance of the selected protected row, not legacy economic permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowSource {
    ProtectedOnly,
    ImportedExact,
    ProtectedOverride,
    ImportedWithoutRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportedPolicyScope {
    NoCareFile,
    Global,
    Role,
}

/// Raw historical policy presence; omitted values are never supplied from defaults.
pub(crate) struct ImportedPolicyPresence<'a> {
    scope: ImportedPolicyScope,
    spending: Option<&'a Value>,
}

impl<'a> ImportedPolicyPresence<'a> {
    pub(crate) fn scope(&self) -> ImportedPolicyScope {
        self.scope
    }
    pub(crate) fn raw_spending(&self) -> Option<&'a Value> {
        self.spending
    }
}

struct Owner {
    protected_path: PathBuf,
    protected_directory: Option<Directory>,
    protected: Option<SourceFile>,
    revision: Option<String>,
    source: Option<Directory>,
    configs: BTreeMap<String, Option<SourceFile>>,
    local_lock: Option<SourceFile>,
    document: Document,
    options: RecruitOptions,
    row_source: RowSource,
    policy: super::recruit_policy::Captured,
}

/// Capture once at initial AdmissionOrigin::load and retain this SAME owner.
#[derive(Clone)]
pub(crate) struct Original(Arc<Owner>);

impl Original {
    pub(crate) fn caretaker_profile190(&self)->&Value {&self.0.document.care}
    pub(crate) fn capture_at_load(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        publication::check_clear(&store.path)?;
        let protected_path = checked(std::path::absolute(&store.path))?;
        publication::check_clear(&protected_path)?;
        let protected_directory = checked(Directory::optional(parent(&protected_path)?))?;
        let protected = checked(SourceFile::capture(&protected_path, MAX_BYTES as u64))?;
        let revision = protected.as_ref().map(|file| digest(file.raw()));
        if revision.as_deref() != expected {
            return Err(invalid());
        }
        let document = original_document(protected.as_ref().map(SourceFile::raw))?;
        view(document.clone(), revision.clone())?;
        if document.legacy_source.as_deref() != source {
            return Err(invalid());
        }

        let mut configs = BTreeMap::new();
        let directory = if let Some(source) = source {
            checked(source_files::path_check(source))?;
            if !source.is_absolute() || checked(source.canonicalize())?.as_path() != source {
                return Err(invalid());
            }
            let directory = checked(Directory::capture(source))?;
            let mut any = false;
            for name in CONFIGS {
                let path = source.join(name);
                publication::check_clear(&path)?;
                let file = checked(SourceFile::capture(&path, MAX_BYTES as u64))?;
                any |= file.is_some();
                configs.insert(name.into(), file);
            }
            checked(source_files::verify_source_configs(&document, &directory, &configs))?;
            if !any && document.local_workspace.is_none() {
                return Err(invalid());
            }
            Some(directory)
        } else {
            if !document.archive.is_empty() {
                return Err(invalid());
            }
            None
        };

        let local_lock = checked(local_workspace::retain_task_lock(store, &document, directory.as_ref()))?;
        let raw_row = document.params.get("recruit");
        let source_row = document
            .archive
            .get("task_params.json")
            .and_then(|params| params.get("recruit"));
        let options = checked(RecruitOptions::parse(raw_row))?;
        // Historical options remain verbatim attribution, including values repaired in the GUI.
        let row_source = match (source.filter(|_| local_lock.is_none()), source_row) {
            (None, _) => RowSource::ProtectedOnly,
            (Some(_), None) => RowSource::ImportedWithoutRow,
            (Some(_), Some(source_row)) if raw_row == Some(source_row) => RowSource::ImportedExact,
            (Some(_), Some(_)) => RowSource::ProtectedOverride,
        };
        let policy = super::recruit_policy::Captured::capture(
            &document,
            &protected_path,
            revision.as_deref(),
        )?;
        let original = Self(Arc::new(Owner {
            protected_path,
            protected_directory,
            protected,
            revision,
            source: directory,
            configs,
            local_lock,
            document,
            options,
            row_source,
            policy,
        }));
        original.recheck_current()?;
        Ok(original)
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn revision(&self) -> Option<&str> {
        self.0.revision.as_deref()
    }
    pub(crate) fn protected_path(&self) -> &Path { &self.0.protected_path }
    pub(crate) fn historical_policy_links(&self,identity:&str)->Result<Value> {
        self.check_result_custody()?;
        super::recruit_policy::original_selection_links(&self.0.document,&self.0.policy,identity)
    }
    pub(crate) fn source(&self) -> Option<&Path> {
        self.0.source.as_ref().map(Directory::path)
    }
    pub(crate) fn is_local_workspace(&self) -> bool {
        self.0.local_lock.is_some()
    }
    pub(crate) fn check_workspace_owner(&self, owner: &LegacyCustody) -> Result<()> {
        let directory = self.0.source.as_ref().ok_or_else(invalid)?;
        let lock = self.0.local_lock.as_ref().ok_or_else(invalid)?;
        if !owner.matches_workspace(directory, lock) {
            return Err(invalid());
        }
        self.recheck_current()
    }
    pub(crate) fn options(&self) -> &RecruitOptions {
        &self.0.options
    }
    pub(crate) fn row_source(&self) -> RowSource {
        self.0.row_source
    }
    pub(crate) fn raw_protected_row(&self) -> Option<&Value> {
        self.0.document.params.get("recruit")
    }
    pub(crate) fn raw_imported_row(&self) -> Option<&Value> {
        self.0
            .document
            .archive
            .get("task_params.json")
            .and_then(|params| params.get("recruit"))
    }
    pub(crate) fn matches_context(&self, revision: Option<&str>, source: Option<&Path>) -> bool {
        self.revision() == revision && self.source() == source
    }

    /// Edits and equal-byte replacements stop NEW work without rereading a new document.
    pub(crate) fn recheck_current(&self) -> Result<()> {
        #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("saved.original-current");
        self.check_result_custody()?;
        publication::check_clear(&self.0.protected_path)?;
        recheck_directory(
            parent(&self.0.protected_path)?,
            self.0.protected_directory.as_ref(),
        )?;
        checked(source_files::recheck_file(
            &self.0.protected_path,
            self.0.protected.as_ref(),
        ))?;
        if let Some(directory) = &self.0.source {
            source_files::recheck_recruit_configs223(directory,&self.0.configs)?;
            if let Some(lock) = &self.0.local_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(directory.recheck())?;
            }
        }
        checked(source_files::recheck_file(
            &self.0.protected_path,
            self.0.protected.as_ref(),
        ))?;
        publication::check_clear(&self.0.protected_path)
    }

    /// Historical in-memory custody only; never inspect edited/deleted current paths here.
    pub(crate) fn check_result_custody(&self) -> Result<()> {
        if !self.0.protected_path.is_absolute()
            || self.0.protected.as_ref().map(|file| file.mark().hash()) != self.revision()
            || self.0.document.legacy_source.as_deref() != self.source()
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn bind(
        &self,
        guard: &AccountGuard,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<Admission> {
        self.recheck_current()?;
        checked(guard.require_original(account, channel, role))?;
        let account_custody = checked(guard.recruit_source_custody(account, channel, role))?;
        // This existing marker API supplies account path/hash/owner only, not stonedun authority.
        let marker = checked(guard.stonedun_source_marker(account, channel, role))?;
        if account_custody.path() != marker.path() || account_custody.sha256() != marker.sha256() {
            return Err(invalid());
        }
        let identity = checked(crate::spending::identity(
            account,
            channel,
            role.rid,
            &role.server_id,
        ))?;
        let admission = Admission(Arc::new(Bound {
            original: self.clone(),
            account_guard: guard.clone(),
            marker,
            account_custody,
            account: account.into(),
            channel: channel.into(),
            role: role.clone(),
            identity,
        }));
        admission.recheck_current()?;
        Ok(admission)
    }
}

struct Bound {
    original: Original,
    account_guard: AccountGuard,
    marker: AccountSourceMarker,
    account_custody: Custody,
    account: String,
    channel: String,
    role: Role,
    identity: String,
}

/// An exact role/account/settings owner. Separately bound values are not interchangeable.
#[derive(Clone)]
pub(crate) struct Admission(Arc<Bound>);

impl Admission {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn original_is(&self, original: &Original) -> bool {
        self.0.original.same(original)
    }
    pub(crate) fn account_is(&self, guard: &AccountGuard) -> bool {
        self.0.account_guard.same(guard)
    }
    pub(crate) fn original(&self) -> &Original {
        &self.0.original
    }
    pub(crate) fn options(&self) -> &RecruitOptions {
        self.0.original.options()
    }
    pub(crate) fn role(&self) -> &Role {
        &self.0.role
    }
    pub(crate) fn account(&self) -> &str {
        &self.0.account
    }
    pub(crate) fn channel(&self) -> &str {
        &self.0.channel
    }
    pub(crate) fn identity(&self) -> &str {
        &self.0.identity
    }
    pub(crate) fn account_guard(&self) -> &AccountGuard {
        &self.0.account_guard
    }

    /// Retained explicit policy facts, not a reservation or draw permit.
    pub(crate) fn original_policy_origin(
        &self,
    ) -> Result<Option<super::recruit_policy::PolicyOrigin>> {
        self.check_result_custody()?;
        self.0.original.0.policy.select(self.identity())
    }

    pub(crate) fn recheck_policy_origin(
        &self,
        origin: &super::recruit_policy::PolicyOrigin,
    ) -> Result<()> {
        let original = (|| {
            self.check_result_custody()?;
            if !self.0.original.0.policy.owns(self.identity(), origin)? {
                return Err(invalid());
            }
            Ok(())
        })();
        self.recheck_current()?;
        original
    }

    /// Captured user preference including normalized defaults, NEVER explicit economic authority.
    pub(crate) fn captured_policy_preference(&self) -> Result<crate::spending::Policy> {
        let selected =
            crate::care::for_identity(&self.0.original.0.document.care, self.identity())?;
        let policy: crate::spending::Policy =
            checked(serde_json::from_value(selected["spending"].clone()))?;
        checked(policy.validate())?;
        Ok(policy)
    }

    /// Exact imported role/global attribution, distinct from current saved preferences.
    /// A present raw role without spending does NOT inherit the raw global spending field.
    pub(crate) fn raw_imported_policy(&self) -> Result<ImportedPolicyPresence<'_>> {
        let Some(care) = self
            .0
            .original
            .0
            .document
            .archive
            .get("unattended_settings.json")
        else {
            return Ok(ImportedPolicyPresence {
                scope: ImportedPolicyScope::NoCareFile,
                spending: None,
            });
        };
        let root = care.as_object().ok_or_else(invalid)?;
        let role = root
            .get("roles")
            .map(|roles| {
                roles
                    .as_object()
                    .ok_or_else(invalid)
                    .map(|roles| roles.get(self.identity()))
            })
            .transpose()?
            .flatten();
        let (scope, selected) = match role {
            Some(role) => (
                ImportedPolicyScope::Role,
                role.as_object().ok_or_else(invalid)?,
            ),
            None => (ImportedPolicyScope::Global, root),
        };
        Ok(ImportedPolicyPresence {
            scope,
            spending: selected.get("spending"),
        })
    }

    pub(crate) fn recheck_current(&self) -> Result<()> {
        #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("saved.bound-current");
        self.check_result_custody()?;
        {
            #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("saved.account-marker");
            checked(self.0.marker.check_current(
                self.account_guard(),self.account(),self.channel(),self.role(),
            ))?;
        }
        {
            #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("saved.account-first-custody");
            checked(self.0.account_custody.check_current())?;
        }
        self.0.original.recheck_current()?;
        {
            #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("saved.account-final-custody");
            checked(self.0.account_custody.check_current())
        }
    }

    /// The same Actor and a typed correlated result are STILL required for settlement.
    pub(crate) fn check_result_custody(&self) -> Result<()> {
        self.0.original.check_result_custody()?;
        checked(self.0.marker.check_result_custody(
            self.account_guard(),
            self.account(),
            self.channel(),
            self.role(),
        ))?;
        checked(self.0.account_custody.check_result_custody())?;
        if self.0.account_custody.sha256() != self.0.marker.sha256()
            || self.0.account_custody.path() != self.0.marker.path()
            || checked(crate::spending::identity(
                self.account(),
                self.channel(),
                self.role().rid,
                &self.role().server_id,
            ))? != self.0.identity
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[path = "recruit_settings_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[test]
fn recruit_partial_import_keeps_options_without_carrying_paid_authority() {
    use super::{care, recruit_policy::OriginKind, Snapshot};
    use std::fs;

    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(first.join("task_params.json"),
        br#"{"recruit":{"high_times":2,"normal_times":0,"allow_gold":true}}"#).unwrap();
    let mut care = care::defaults();
    care["spending"]["categories"]["other"] = serde_json::json!(220);
    fs::write(first.join("unattended_settings.json"), serde_json::to_vec(&care).unwrap()).unwrap();
    fs::write(second.join("gui_state.json"), br#"{"checked":["recruit"]}"#).unwrap();

    let store = Store::new(root.path().join("settings.protected"));
    let capture = |saved: &Snapshot| Original::capture_at_load(
        &store, saved.revision.as_deref(), store.legacy_source().unwrap().as_deref(),
    ).unwrap();
    let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
    let saved = store.import_folder(None, &first).unwrap();
    let prior = capture(&saved).0.policy.select(&identity).unwrap().unwrap();
    assert_eq!(prior.kind(), OriginKind::RawImport);
    let saved = store.import_folder(saved.revision.as_deref(), &second).unwrap();
    let retained = capture(&saved);
    assert_eq!(retained.options().original_values()["high_times"], 2);
    assert_eq!(retained.options().original_values()["allow_gold"], true);
    retained.recheck_current().unwrap();
    assert!(retained.0.policy.select(&identity).unwrap().is_none());
    let approved = store.save_care(saved.revision.as_deref(), None, care).unwrap();
    let paid = capture(&approved).0.policy.select(&identity).unwrap().unwrap();
    assert_eq!(paid.kind(), OriginKind::ExplicitGuiSave);
    assert_eq!(paid.policy().categories["other"], 220);
}
