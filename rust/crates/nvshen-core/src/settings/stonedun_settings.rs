//! Original protected settings/account custody, not native action or settlement authority.
use super::*;
use crate::{
    accounts::AccountGuard,
    legacy_admission::stonedun::StonedunGuard,
    login::gateway::Role,
    stonedun::StonedunOptions,
};
use std::sync::{Arc, OnceLock};

use super::source_files as files;
#[path = "stonedun_import.rs"]
mod import;
pub(in crate::settings) use import::{capture_import, capture_previous, check_final, ImportProof};
pub(in crate::settings) use import::lifecycle::{Initialized as InitializedSourceLock,capture as capture_initialized_source_lock,check_record_for_loading,initialize as initialize_source_lock,needs_initialization as source_lock_needs_initialization,capture_previous_controlled,prepare_settings_transition};
use files::{invalid, Directory, SourceFile, CONFIGS};

pub(super) const LOCAL_PAID: &str = "allow_local_paid";

#[path = "stonedun_source_origin.rs"]
pub(crate) mod origin06;
#[cfg(all(test,windows))]
pub(crate) use import::lifecycle::{set_stage as source_initialization_stage,metadata_paths as source_initialization_paths};

fn normalized(raw: &Value) -> Result<(Value, StonedunOptions)> {
    let mut row = raw.as_object().ok_or_else(invalid)?.clone();
    let spec = contract()["params"]["stonedun"]["fields"].as_array().ok_or_else(invalid)?;
    for field in spec {
        let name = field["name"].as_str().ok_or_else(invalid)?;
        if name == LOCAL_PAID { continue; }
        let value = row.get(name).unwrap_or(&field["default"]).clone();
        if !validate_field(field, &value) { return Err(invalid()); }
        row.insert(name.into(), value);
    }
    let row = Value::Object(row);
    let options = StonedunOptions::parse_normalized(&row).map_err(|_| invalid())?;
    Ok((row, options))
}

struct Owner {
    store: Store,
    protected_path: PathBuf,
    revision: String,
    protected: SourceFile,
    directory: Directory,
    configs: BTreeMap<String, Option<SourceFile>>,
    workspace_lock: Option<SourceFile>,
    #[cfg(test)]
    archive_hash: String,
    document: Document,
    #[cfg(test)]
    raw_row: Value,
    #[cfg(test)]
    normalized_row: Value,
    #[cfg(test)]
    original_source_row: Option<Value>,
    options: StonedunOptions,
    import_proof: Option<ImportProof>,
    source_markers: (origin06::SourceMarker, Option<origin06::SourceMarker>),
}

/// Capture once inside the existing initial AdmissionOrigin, then retain this SAME Arc.
#[derive(Clone)]
pub(crate) struct Original(Arc<Owner>);

impl Original {
    pub(crate) fn capture_at_load(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        super::publication::check_clear(&store.path)?;
        let protected_path = std::path::absolute(&store.path).map_err(|_| invalid())?;
        super::publication::check_clear(&protected_path)?;
        let protected = SourceFile::capture(&protected_path, MAX_BYTES as u64)?.ok_or_else(invalid)?;
        let revision = digest(protected.raw());
        if expected != Some(revision.as_str()) { return Err(invalid()); }
        let document = decode(Some(protected.raw()))?;
        view(document.clone(), Some(revision.clone()))?;
        let source = source.ok_or("Original stonedun settings have no imported source")?;
        if document.legacy_source.as_deref() != Some(source) { return Err(invalid()); }
        TowerPaidOrigin::check_source(source)?;
        let directory = Directory::capture(source)?;
        let mut configs = BTreeMap::new();
        #[cfg(test)]
        let mut original_source_row = None;
        let mut any = false;
        for name in CONFIGS {
            let file = SourceFile::capture(&source.join(name), MAX_BYTES as u64)?;
            if let Some(file) = &file {
                let value = files::object(file.raw())?;
                if document.archive.get(name) != Some(&value) { return Err(invalid()); }
                if name == "task_params.json" {
                    let row = value.get("stonedun");
                    if row.is_some_and(|row| !row.is_object()) {
                        return Err(invalid());
                    }
                    #[cfg(test)]
                    { original_source_row = row.cloned(); }
                }
                any = true;
            }
            configs.insert(name.into(), file);
        }
        let workspace_lock = if let Some(binding) = &document.local_workspace {
            if store.local_workspace_path()?.as_path() != directory.path() { return Err(invalid()); }
            Some(binding.retain_lock(&directory)?)
        } else {
            if !any { return Err(invalid()); }
            None
        };
        let raw_row = document.params.get("stonedun").ok_or_else(invalid)?.clone();
        let (_normalized_row, options) = normalized(&raw_row)?;
        let options = if workspace_lock.is_some() && raw_row[LOCAL_PAID] != true {
            options.workspace_free_only()
        } else {
            options
        };
        if let Some(proof) = &document.stonedun_import {
            import::lifecycle::validate_source(store,Some(&revision),proof,&directory,&configs)?;
        }
        let source_markers = origin06::capture_markers(
            &protected_path, &revision, directory.path(), document.stonedun_import.as_ref(),
        )?;
        let original = Self(Arc::new(Owner {
            store: store.clone(), protected_path, revision, protected, directory, configs, workspace_lock,
            #[cfg(test)]
            archive_hash: digest(&serde_json::to_vec(&document.archive).map_err(|_| invalid())?),
            #[cfg(test)]
            raw_row,
            #[cfg(test)]
            normalized_row: _normalized_row,
            #[cfg(test)]
            original_source_row,
            options,
            import_proof: document.stonedun_import.clone(), document, source_markers,
        }));
        original.recheck_current()?;
        Ok(original)
    }

    pub(crate) fn same(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub(crate) fn revision(&self) -> &str { &self.0.revision }
    pub(crate) fn source(&self) -> &Path { self.0.directory.path() }
    pub(crate) fn options(&self) -> &StonedunOptions { &self.0.options }
    pub(super) fn is_local_workspace(&self) -> bool { self.0.workspace_lock.is_some() }
    fn local_paid_enabled(&self) -> bool {
        self.is_local_workspace()
            && self.0.document.params.get("stonedun").and_then(|row| row.get(LOCAL_PAID))
                == Some(&Value::Bool(true))
    }
    pub(crate) fn derived_options(&self, row: &Value) -> Result<StonedunOptions> {
        let options = StonedunOptions::parse(Some(row)).map_err(|e| e.to_string())?;
        Ok(if self.is_local_workspace() && !self.local_paid_enabled() { options.workspace_free_only() } else { options })
    }
    #[cfg(test)]
    pub(crate) fn normalized_row(&self) -> &Value { &self.0.normalized_row }

    pub(crate) fn matches_context(&self, revision: Option<&str>, source: Option<&Path>) -> bool {
        revision == Some(self.revision()) && source == Some(self.source())
    }

    /// Current source gate for NEW work; edits stop future attempts, including equal-value replacement.
    pub(crate) fn recheck_current(&self) -> Result<()> {
        super::publication::check_clear(&self.0.protected_path)?;
        self.0.protected.recheck()?;
        files::recheck_configs_with_source_error223(&self.0.directory, &self.0.configs, invalid)?;
        if let Some(lock) = &self.0.workspace_lock {
            self.check_workspace_journal(lock)?;
            for leaf in ["unattended.json", "stonedun_paid_receipts"] {
                files::absent(&self.source().join(leaf))?;
            }
        }
        if self.0.import_proof.is_some() {
            import::lifecycle::validate_original_source(self)?;
        }
        self.0.protected.recheck()?;
        super::publication::check_clear(&self.0.protected_path)
    }

    fn check_workspace_journal(&self, lock: &SourceFile) -> Result<()> {
        self.0.directory.recheck()?;
        lock.recheck()?;
        lock.diagnostic_raw()?;
        self.0.directory.recheck()
    }

    /// In-memory original custody only. Never read edited/deleted CURRENT files here.
    pub(crate) fn check_result_custody(&self) -> Result<()> {
        // Capture validated the immutable document and retained these canonical markers.
        if !self.0.protected_path.is_absolute()
            || self.0.protected.mark().hash() != self.0.revision
            || self.0.source_markers.0.path() != self.0.protected_path
            || self.0.source_markers.0.sha256() != self.0.revision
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
        self.bind_for_day(guard,account,channel,role,None)
    }
    pub(crate) fn bind_for_day(&self,guard:&AccountGuard,account:&str,channel:&str,role:&Role,day:Option<i64>)->Result<Admission>{
        self.recheck_current()?;
        if !self.is_local_workspace()
            && !self.0.import_proof.as_ref().is_some_and(ImportProof::has_caretaker_provenance)
        {
            return Err("This old stonedun import is read-only; an explicit checked import must record caretaker and receipt provenance".into());
        }
        guard.require_original(account, channel, role).map_err(|_| invalid())?;
        guard.recheck().map_err(|_| invalid())?;
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|_| invalid())?;
        let (legacy, workspace_lock) = if let Some(original) = &self.0.workspace_lock {
            let binding = self.0.document.local_workspace.as_ref().ok_or_else(invalid)?;
            let lock = binding.retain_lock(&self.0.directory)?;
            if lock.mark() != original.mark() { return Err(invalid()); }
            lock.hold_shared_lock()?;
            (None, Some(lock))
        } else {
            (Some(StonedunGuard::capture_for_day(
                &self.0.store, self.revision(), &identity, role.rid, &role.server_id,day,
            )?), None)
        };
        let admission = Admission(Arc::new(Bound {
            actchain:None,restricted_options:None,daily_step:None,original: self.clone(), account_guard: guard.clone(),
            account: account.into(), channel: channel.into(), role: role.clone(),
            identity, legacy, workspace_lock, expected_policy: OnceLock::new(),
        }));
        admission.recheck_current()?;
        Ok(admission)
    }

    #[cfg(test)]
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"original-stonedun-settings",
            "settingsRevision":self.0.revision,"archiveSha256":self.0.archive_hash,
            "rawProtectedRow":self.0.raw_row,"normalizedRow":self.0.normalized_row,
            "originalSourceRow":self.0.original_source_row,
            "sourceHashes":self.0.configs.iter().map(|(name,file)|
                (name.clone(),file.as_ref().map(|file|file.mark().hash().to_string()))
            ).collect::<BTreeMap<_,_>>(),
            "hasProtectedImportProof":self.0.import_proof.is_some(),
            "grantsSendAdmission":false,"grantsFinanceAdmission":false
        })
    }
}

struct Bound {
    daily_step:Option<Arc<crate::daily_complete::DailyStep>>,
    actchain:Option<crate::login::service::actchain_binding::Binding>,restricted_options:Option<StonedunOptions>,
    original: Original,
    account_guard: AccountGuard,
    account: String,
    channel: String,
    role: Role,
    identity: String,
    legacy: Option<StonedunGuard>,
    workspace_lock: Option<SourceFile>,
    expected_policy: OnceLock<Result<origin06::ExpectedPolicy>>,
}

/// A single exact role/account/settings owner; two separately bound values are not interchangeable.
#[derive(Clone)]
pub(crate) struct Admission(Arc<Bound>);

impl Admission {
    pub(crate) fn same(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub(crate) fn original_is(&self, original: &Original) -> bool { self.0.original.same(original) }
    pub(crate) fn account_is(&self, guard: &AccountGuard) -> bool { self.0.account_guard.same(guard) }
    pub(crate) fn options(&self) -> &StonedunOptions { self.0.restricted_options.as_ref().unwrap_or_else(||self.0.original.options()) }
    pub(crate) fn role(&self) -> &Role { &self.0.role }
    pub(crate) fn account(&self) -> &str { &self.0.account }
    pub(crate) fn channel(&self) -> &str { &self.0.channel }
    pub(crate) fn identity(&self) -> &str { &self.0.identity }
    pub(crate) fn source(&self) -> &Path { self.0.original.source() }
    pub(crate) fn is_local_workspace(&self) -> bool { self.0.workspace_lock.is_some() }
    pub(crate) fn account_guard(&self) -> &AccountGuard { &self.0.account_guard }
    pub(crate) fn matches_derived(&self, row: &Value) -> Result<bool> {
        Ok(self.options() == &self.0.original.derived_options(row)?)
    }

    fn check_current_base(&self) -> Result<()> {
        if let Some(step)=&self.0.daily_step{step.read_current(step.nonce())?;}
        if let Some(parent)=&self.0.actchain{parent.current()?;}
        self.0.original.recheck_current()?;
        self.0.account_guard.require_original(self.account(), self.channel(), self.role())
            .map_err(|_| invalid())?;
        self.0.account_guard.recheck().map_err(|_| invalid())
    }

    pub(crate) fn recheck_current(&self) -> Result<()> {
        if let Some(legacy) = &self.0.legacy {
            self.check_current_base()?;
            if import::lifecycle::check_original_role(&self.0.original,self.role().rid,&self.role().server_id)? {
                legacy.check_new_work(self.identity(), self.role().rid, &self.role().server_id)?;
            } else {
                legacy.check_imported_absence(
                    &AbsenceProof { admission: self },
                    self.identity(), self.role().rid, &self.role().server_id,
                )?;
            }
        } else {
            // The bound workspace lock is checked separately; the full source
            // check below also validates the captured original lock and settings.
            self.check_workspace_journal()?;
        }
        self.check_current_base()
    }

    // After a send, an edited preference cannot move the attempt to another journal.
    pub(crate) fn check_workspace_journal(&self) -> Result<()> {
        if let Some(lock) = &self.0.workspace_lock {
            self.0.original.check_workspace_journal(lock)?;
        }
        Ok(())
    }

    /// Only original custody. A typed SAME-Actor known result is still required to settle anything.
    pub(crate) fn check_result_custody(&self) -> Result<()> {
        self.0.original.check_result_custody()?;
        self.0.account_guard.require_original(self.account(), self.channel(), self.role())
            .map_err(|_| invalid())?;
        let identity = crate::spending::identity(
            self.account(), self.channel(), self.role().rid, &self.role().server_id,
        ).map_err(|_| invalid())?;
        if identity != self.0.identity { return Err(invalid()); }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"bound-original-stonedun-settings",
            "identity":self.identity(),"role":{
                "rid":self.role().rid,"server":self.role().server_id,"name":self.role().name
            },
            "settings":self.0.original.evidence(),"legacy":self.0.legacy.as_ref().map(StonedunGuard::evidence),
            "grantsNativeAction":false,"settlesUnknown":false
        })
    }
}

/// Sealed, ephemeral proof; only this SAME Admission can ask the additive legacy bridge to use it.
pub(crate) struct AbsenceProof<'a> {
    admission: &'a Admission,
}

impl AbsenceProof<'_> {
    pub(crate) fn check_legacy(
        &self, source: &Path, identity: &str, rid: u32, server: &str,
    ) -> Result<()> {
        let admission = self.admission;
        if source != admission.source() || identity != admission.identity()
            || rid != admission.role().rid || server != admission.role().server_id
        {
            return Err(invalid());
        }
        admission.check_current_base()?;
        if import::lifecycle::check_original_role(&admission.0.original,rid,server)? { return Err(invalid()); }
        Ok(())
    }
}

#[cfg(all(test, windows))]
#[path = "stonedun_settings_tests.rs"]
mod tests;
impl Admission{pub(crate) fn narrow_actchain_rewards(mut self,parent:crate::login::service::actchain_binding::Binding)->Result<Self>{self.recheck_current()?;parent.current()?;let held=Arc::get_mut(&mut self.0).ok_or_else(invalid)?;if held.actchain.is_some(){return Err(invalid());}let original=held.original.options();if !original.clear_free(){return Err(invalid());}let options=original.actchain_rewards_only().map_err(|_|invalid())?;held.restricted_options=Some(options);held.actchain=Some(parent);self.recheck_current()?;Ok(self)}}
impl Admission {
    pub(crate) fn complete_daily(mut self, step: Arc<crate::daily_complete::DailyStep>) -> Result<Self> {
        self.recheck_current()?;
        step.read_current(step.nonce())?;
        if step.key() != "stonedun"
            || step.original_parameters()? != self.0.original.0.document.params.get("stonedun").unwrap_or(&Value::Null)
        {
            return Err(invalid());
        }
        let options = self.0.original.derived_options(step.parameters()?)?;
        // The sixth dungeon can exceed max_sweep when star_full is enabled.
        if options.star_full() {
            return Err("一键日常只允许免费副本扫荡，请重新生成日常计划".into());
        }
        let held = Arc::get_mut(&mut self.0).ok_or_else(invalid)?;
        if held.actchain.is_some() || held.restricted_options.is_some() {
            return Err(invalid());
        }
        held.restricted_options = Some(options);
        held.daily_step = Some(step);
        self.recheck_current()?;
        Ok(self)
    }
}
