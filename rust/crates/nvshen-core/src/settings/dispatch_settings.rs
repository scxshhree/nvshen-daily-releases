//! Initial Store custody; source absence is distinct from an importer-created default.
use super::*;
use crate::dispatch_plan::{Entry, Plan, Provenance, RoleBinding};

const SOURCE_NAMES: [&str; 2] = ["task_params.json", "unattended_settings.json"];
const LEGACY_CAPTURE: &str = "store-captured-dispatch-settings";
const SAVED_CAPTURE: &str = "store-captured-dispatch-saved-v2";
const LOCAL_CAPTURE: &str = "store-captured-dispatch-local-v1";
const PARTIAL_CAPTURE: &str = "store-captured-dispatch-partial-v1";
const PARTIAL_SAVED_CAPTURE: &str = "store-captured-dispatch-partial-saved-v1";

impl Store {
    pub fn dispatch_editor_fields(&self,expected:Option<&str>)->Result<Value>{
        let raw=read(&self.path)?;
        let revision=raw.as_deref().map(|bytes|digest(bytes));
        if revision.as_deref()!=expected{return Err("派遣设置已变化，请重新读取".into());}
        let doc=decode(raw.as_deref().map(Vec::as_slice))?;
        dispatch_saved_edits::verify(&doc)?;
        let empty=Map::new();
        let saved=match doc.params.get("dispatch"){None=>&empty,Some(v)=>v.as_object().ok_or("派遣原参数不是对象")?};
        let mut fields=Map::new();
        for field in contract()["params"]["dispatch"]["fields"].as_array().ok_or_else(storage_error)?{
            let key=field["name"].as_str().ok_or_else(storage_error)?;
            let value=match key {
                "want_ids"|"block_ids"=>Value::String(crate::dispatch_plan::editor_ids(saved.get(key))?),
                "pick_mode" if saved.get(key).and_then(Value::as_str)==Some("auto")=>json!("auto"),
                "quality_min" if !saved.contains_key(key)=>json!(2),
                _=>{
                    let value=saved.get(key).unwrap_or(&field["default"]);
                    if !validate_field(field,value){return Err(format!("派遣参数 {} 无效",key));}
                    value.clone()
                }
            };
            fields.insert(key.into(),value);
        }
        fields.insert("task_ids".into(),Value::String(crate::dispatch_plan::editor_ids(saved.get("task_ids"))?));
        if read(&self.path)?.as_deref().map(|b|digest(b))!=revision{return Err("读取期间派遣设置已变化".into());}
        Ok(Value::Object(fields))
    }
}

#[derive(Clone)]
struct SourceFile {
    raw: Zeroizing<Vec<u8>>,
    value: Value,
}

struct WorkspaceSource {
    directory: source_files::Directory,
    lock: source_files::SourceFile,
}

struct PartialSource {
    directory: source_files::Directory,
    configs: BTreeMap<String, Option<source_files::SourceFile>>,
}

impl PartialSource {
    fn capture(document: &Document, source: &Path) -> Result<Self> {
        let directory = source_files::Directory::capture(source)?;
        let configs = source_files::CONFIGS.into_iter().map(|name| {
            let file = source_files::SourceFile::capture(&source.join(name), MAX_BYTES as u64)?;
            Ok((name.to_owned(), file))
        }).collect::<Result<BTreeMap<_, _>>>()?;
        if configs.values().all(Option::is_none) {
            return Err("Original dispatch settings documents are missing".into());
        }
        source_files::verify_source_configs(document, &directory, &configs)?;
        Ok(Self { directory, configs })
    }

    fn current(&self) -> Result<()> {
        self.directory.recheck()?;
        for (name, file) in &self.configs {
            source_files::recheck_file(&self.directory.path().join(name), file.as_ref())?;
        }
        self.directory.recheck()
    }
}

fn source_file(folder: &Path, name: &str) -> Result<Option<SourceFile>> {
    read(&folder.join(name))?
        .map(|raw| {
            let value: Value = serde_json::from_slice(
                raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw),
            )
            .map_err(|_| format!("Original dispatch {name} is invalid"))?;
            if !value.is_object() {
                return Err(format!("Original dispatch {name} is not an object"));
            }
            Ok(SourceFile { raw, value })
        })
        .transpose()
}

fn check_source(folder: &Path) -> Result<()> {
    TowerPaidOrigin::check_source(folder)?;
    if !folder.is_dir() {
        return Err("Original dispatch source is not a directory".into());
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct Original {
    store: Store,
    revision: String,
    protected: Zeroizing<Vec<u8>>,
    source: PathBuf,
    workspace: Option<std::sync::Arc<WorkspaceSource>>,
    partial: Option<std::sync::Arc<PartialSource>>,
    files: BTreeMap<String, Option<SourceFile>>,
    archive: BTreeMap<String, Value>,
    archive_hash: String,
    row: Option<Value>,
    protected_row: Option<Value>,
    imported_default: bool,
    original_care: Option<Value>,
    care_document: Value,
    saved_edits: Option<super::dispatch_saved_edits::Saved>,
}

// A single synchronous replay owns only pure derived data. Its borrows keep
// the exact Original/Profile immutable until the current half consumes it.
// No source/current outcome, SQL state, Step or sender is retained here.
pub(crate) struct CompleteDailyRecipeReplay<'a>{
    original:&'a Original,profile:&'a crate::daily_complete::profile::Profile,
    role:RoleBinding,plan:Plan,
}
impl CompleteDailyRecipeReplay<'_>{
    pub(crate) fn into_plan(self)->Plan{self.plan}
    pub(crate) fn plan(&self)->&Plan{&self.plan}
    pub(crate) fn current(self,role:RoleBinding,profile:&crate::daily_complete::profile::Profile)->Result<Plan>{
        // Preserve both outer protected checks and both inner source checks at
        // the original current-plan boundary, including their error order.
        self.original.recheck()?;
        self.original.recheck_source_bytes()?;
        let plan=if self.role==role&&std::ptr::eq(self.profile,profile){
            #[cfg(all(test,windows))]
            let _dispatch_recipe_reuse=crate::transport::arena235::cost235_test("dispatch.complete-daily.recipe-reuse");
            self.plan
        }else{
            // A different role or Profile reference never borrows this replay.
            // Recompute through the same original pure constructor instead.
            Plan::capture_complete_daily_v8(self.original.row.as_ref(),self.original.protected_row.as_ref(),
                &self.original.care_document,self.original.provenance(role)?,profile,self.original.saved_edits.is_some())?
        };
        self.original.recheck_source_bytes()?;
        self.original.recheck()?;
        Ok(plan)
    }
}

impl Original {
    pub(crate) fn claim_store(&self) -> Store { self.store.clone() }
    // Capture inside the same initial AdmissionOrigin Arc, never at options selection.
    pub(crate) fn capture_at_load(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        let protected = read(&store.path)?
            .ok_or("Original dispatch protected settings are missing")?;
        let revision = digest(&protected);
        if expected != Some(revision.as_str()) {
            return Err("Original dispatch protected revision changed".into());
        }
        let mut document = decode(Some(&protected))?;
        view(document.clone(), Some(revision.clone()))?;
        let source = source.ok_or("Original dispatch source directory is missing")?;
        if document.legacy_source.as_deref() != Some(source) {
            return Err("Original dispatch private source changed".into());
        }
        check_source(source)?;

        let workspace = if document.local_workspace.is_some() {
            if !document.archive.is_empty() {
                return Err("Local dispatch settings cannot carry an import archive".into());
            }
            let directory = source_files::Directory::capture(source)?;
            let lock = local_workspace::retain_task_lock(store, &document, Some(&directory))?
                .ok_or("Local dispatch workspace owner is missing")?;
            dispatch_saved_edits::verify(&document)?;
            if document.dispatch_saved_edits.is_none() {
                dispatch_saved_edits::record(&mut document)?;
            }
            Some(std::sync::Arc::new(WorkspaceSource { directory, lock }))
        } else {
            None
        };

        let partial = if workspace.is_none() && dispatch_saved_edits::uses_retained_archive(&document) {
            Some(std::sync::Arc::new(PartialSource::capture(&document, source)?))
        } else {
            None
        };
        let mut files = BTreeMap::new();
        for name in SOURCE_NAMES {
            let file = if let Some(partial) = &partial {
                partial.configs[name].as_ref().map(|file| -> Result<SourceFile> {
                    Ok(SourceFile {
                        raw: Zeroizing::new(file.raw().to_vec()),
                        value: source_files::object(file.raw())?,
                    })
                }).transpose()?
            } else {
                source_file(source, name)?
            };
            let archived = document.archive.get(name);
            if partial.is_some() && file.is_none() {
                if archived.is_some_and(|value| !value.is_object()) {
                    return Err("Archived dispatch source is not an object".into());
                }
            } else if file.as_ref().map(|file| &file.value) != archived {
                return Err("Dispatch source differs from its complete protected archive".into());
            }
            files.insert(name.to_owned(), file);
        }
        if workspace.is_none() && partial.is_none() && files.values().all(Option::is_none) {
            return Err("Original dispatch settings documents are missing".into());
        }
        let params = files["task_params.json"].as_ref().map(|file| &file.value);
        let row = document.archive.get("task_params.json")
            .and_then(|params| params.get("dispatch")).cloned();
        if row.as_ref().is_some_and(|row| !row.is_object()) {
            return Err("Original dispatch row is not an object".into());
        }
        let protected_row = document.params.get("dispatch").cloned();
        let imported_default = if let Some(saved) = &document.dispatch_saved_edits {
            super::dispatch_saved_edits::validate(saved,&document.archive,
                protected_row.as_ref(),&document.care)?;
            false
        } else { match (&row, &protected_row) {
            (Some(original), Some(protected)) if original == protected => false,
            (None, None) => false,
            (None, Some(protected))
                if default_document().params.get("dispatch") == Some(protected) =>
            {
                true
            }
            _ => {
                return Err(
                    "Protected dispatch is neither the original row nor its exact importer default"
                        .into(),
                );
            }
        }};
        let original_care = files["unattended_settings.json"]
            .as_ref()
            .map(|file| file.value.clone());
        if !dispatch_saved_edits::matches_imported_care(
            &document.archive, params, original_care.as_ref(), &document.care, partial.is_some(),
        )? && document.dispatch_saved_edits.is_none() {
            return Err("Protected whole caretaker document differs from its original import".into());
        }
        let archive_hash = digest(
            &serde_json::to_vec(&document.archive)
                .map_err(|_| "Dispatch protected archive cannot be serialized")?,
        );
        let original = Self {
            store: store.clone(),
            revision,
            protected,
            source: source.to_path_buf(),
            workspace,
            partial,
            files,
            archive: document.archive,
            archive_hash,
            row,
            protected_row,
            imported_default,
            original_care,
            care_document: document.care,
            saved_edits: document.dispatch_saved_edits,
        };
        original.recheck_bytes()?;
        Ok(original)
    }

    fn recheck_bytes(&self) -> Result<()> {
        let protected = read(&self.store.path)?
            .ok_or("Original dispatch protected settings disappeared")?;
        if protected.as_slice() != self.protected.as_slice()
            || digest(&protected) != self.revision
        {
            return Err("Original dispatch protected bytes changed".into());
        }
        self.recheck_source_bytes()?;
        if read(&self.store.path)?
            .as_deref()
            .map(Vec::as_slice)
            != Some(self.protected.as_slice())
        {
            return Err("Original dispatch protected settings changed during recheck".into());
        }
        Ok(())
    }

    pub(super) fn recheck_source_bytes(&self) -> Result<()> {
        check_source(&self.source)?;
        if let Some(workspace) = &self.workspace {
            workspace.directory.recheck()?;
            for name in source_files::CONFIGS {
                source_files::absent(&self.source.join(name))?;
            }
            workspace.lock.recheck()?;
            workspace.lock.diagnostic_raw()?;
            return workspace.directory.recheck();
        }
        if let Some(partial) = &self.partial {
            return partial.current();
        }
        for name in SOURCE_NAMES {
            let current = read(&self.source.join(name))?;
            let expected = self.files[name]
                .as_ref()
                .map(|file| file.raw.as_slice());
            if current.as_deref().map(Vec::as_slice) != expected {
                return Err(format!("Original dispatch {name} bytes or absence changed"));
            }
        }
        check_source(&self.source)?;
        Ok(())
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        // Capture validated this immutable document; CURRENT still compares every byte.
        self.recheck_bytes()
    }

    pub(crate) fn matches_context(
        &self,
        revision: Option<&str>,
        source: Option<&Path>,
    ) -> bool {
        revision == Some(self.revision.as_str()) && source == Some(self.source.as_path())
    }

    fn provenance(&self, role: RoleBinding) -> Result<Provenance> {
        let sources = self
            .files
            .iter()
            .map(|(name, file)| {
                (
                    name.clone(),
                    file.as_ref().map(|file| digest(&file.raw)),
                )
            })
            .collect();
        Provenance::new(
            self.revision.clone(),
            self.archive_hash.clone(),
            sources,
            role,
        )
    }

    pub(crate) fn plan(
        &self,
        role: RoleBinding,
        entry: Entry,
        daily: Option<&Value>,
    ) -> Result<Plan> {
        self.recheck()?;
        let plan = self.retained_plan(role, entry, daily)?;
        self.recheck()?;
        Ok(plan)
    }

    pub(crate) fn retained_plan(
        &self,
        role: RoleBinding,
        entry: Entry,
        daily: Option<&Value>,
    ) -> Result<Plan> {
        self.recheck_source_bytes()?;
        let plan = if self.saved_edits.is_some() {
            Plan::capture_saved_edit(self.row.as_ref(),self.protected_row.as_ref(),
                &self.care_document,self.provenance(role)?,entry,daily)?
        } else { Plan::capture_imported(
            self.row.as_ref(),
            self.protected_row.as_ref(),
            &self.care_document,
            self.provenance(role)?,
            entry,
            daily,
        )? };
        self.recheck_source_bytes()?;
        Ok(plan)
    }

    pub(crate) fn maintenance_plan(&self, role: RoleBinding) -> Result<Plan> {
        self.recheck()?;
        let plan = self.retained_maintenance_plan(role)?;
        self.recheck()?;
        Ok(plan)
    }

    pub(crate) fn retained_maintenance_plan(&self, role: RoleBinding) -> Result<Plan> {
        self.recheck_source_bytes()?;
        let plan = if self.saved_edits.is_some() {
            Plan::capture_saved_caretaker(self.row.as_ref(),self.protected_row.as_ref(),
                &self.care_document,self.provenance(role)?)?
        } else { Plan::capture_caretaker(
            self.row.as_ref(),
            self.protected_row.as_ref(),
            &self.care_document,
            self.provenance(role)?,
        )? };
        self.recheck_source_bytes()?;
        Ok(plan)
    }

    pub(crate) fn manual_daily_plan(&self, role: RoleBinding, refresh_diamonds: bool) -> Result<Plan> {
        self.recheck()?;
        let plan = self.retained_manual_daily_plan(role, refresh_diamonds)?;
        self.recheck()?;
        Ok(plan)
    }

    pub(crate) fn retained_manual_daily_plan(
        &self,
        role: RoleBinding,
        refresh_diamonds: bool,
    ) -> Result<Plan> {
        self.recheck_source_bytes()?;
        let plan = Plan::capture_manual_daily(
            self.row.as_ref(), self.protected_row.as_ref(), &self.care_document,
            self.provenance(role)?, refresh_diamonds, self.saved_edits.is_some(),
        )?;
        self.recheck_source_bytes()?;
        Ok(plan)
    }

    pub(crate) fn retained_complete_daily_recipe_v8<'a>(&'a self,role:RoleBinding,
        profile:&'a crate::daily_complete::profile::Profile)->Result<CompleteDailyRecipeReplay<'a>>{
        let plan=self.retained_complete_daily_plan_v8(role.clone(),profile)?;
        Ok(CompleteDailyRecipeReplay{original:self,profile,role,plan})
    }
    pub(crate) fn complete_daily_plan_v8(&self,role:RoleBinding,profile:&crate::daily_complete::profile::Profile)->Result<Plan>{
        self.recheck()?;let plan=self.retained_complete_daily_plan_v8(role,profile)?;self.recheck()?;Ok(plan)
    }
    pub(crate) fn retained_complete_daily_plan_v8(&self,role:RoleBinding,profile:&crate::daily_complete::profile::Profile)->Result<Plan>{
        self.recheck_source_bytes()?;
        let plan=Plan::capture_complete_daily_v8(self.row.as_ref(),self.protected_row.as_ref(),&self.care_document,
            self.provenance(role)?,profile,self.saved_edits.is_some())?;
        self.recheck_source_bytes()?;Ok(plan)
    }
    pub(crate) fn source(&self) -> &Path {
        &self.source
    }

    pub(crate) fn workspace_origin(&self) -> Option<&Self> {
        self.workspace.as_ref().map(|_| self)
    }

    pub(crate) fn check_paid_source(&self) -> Result<()> {
        if self.partial.is_some() {
            return Err("派遣保留了先前导入的设置。要使用钻石刷新，请先接入含原派遣设置和账本的旧目录。".into());
        }
        Ok(())
    }

    pub(crate) fn check_workspace_owner(&self, owner: &recruit::LegacyCustody) -> Result<()> {
        let workspace = self.workspace.as_ref().ok_or("Original dispatch is not a workspace")?;
        if !owner.matches_workspace(&workspace.directory, &workspace.lock) {
            return Err("Local dispatch workspace owner changed".into());
        }
        self.recheck_source_bytes()
    }

    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    pub(crate) fn evidence(&self) -> Value {
        let kind = match (self.workspace.is_some(), self.partial.is_some(), self.saved_edits.is_some()) {
            (true, _, _) => LOCAL_CAPTURE,
            (_, true, true) => PARTIAL_SAVED_CAPTURE,
            (_, true, false) => PARTIAL_CAPTURE,
            (_, _, true) => SAVED_CAPTURE,
            _ => LEGACY_CAPTURE,
        };
        let mut value = json!({
            "kind":kind,
            "revision":self.revision,
            "archiveSha256":self.archive_hash,
            "sourceHashes":self.files.iter().map(|(name,file)|(
                name.clone(),file.as_ref().map(|file|digest(&file.raw))
            )).collect::<BTreeMap<_,_>>(),
            "originalRow":self.row,
            "protectedRow":self.protected_row,
            "protectedRowIsImporterDefault":self.imported_default,
            "originalCaretakerDocument":self.original_care,
            "careDocument":self.care_document,
            "grantsSendAdmission":false,
            "grantsFinanceAdmission":false
        });
        if let Some(saved) = &self.saved_edits {
            value["savedOverrides"] = json!(saved);
        }
        value
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_settings_tests.rs"]
mod tests;

#[path = "dispatch_receipt_settings.rs"]
pub(crate) mod receipt_snapshot;
