//! Retained original settings and archive custody, without mutation authority.
use super::source_files::{Directory, SourceFile, CONFIGS};
use super::*;
use std::sync::Arc;

pub(super) const LOCAL_PAID: &str = "allow_local_paid";

fn bad() -> String {
    "Original guildboss source/settings changed".into()
}
fn checked<T>(v: std::result::Result<T, impl std::fmt::Display>) -> Result<T> {
    v.map_err(|_| bad())
}
struct Held {
    path: PathBuf,
    parent: Option<Directory>,
    protected: Option<SourceFile>,
    revision: Option<String>,
    source: Option<Directory>,
    configs: BTreeMap<String, Option<SourceFile>>,
    local_lock: Option<SourceFile>,
    workspace_policy: Option<recruit_policy::Captured>,
    options: Value,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>);
// Only the real update owner initializes its settings directory and lock.
// Capture before settings/source capsules, retaining physical parent identity.
struct UpdateSettingsOwner {directory:Directory,lease:SourceFile}
impl UpdateSettingsOwner {
    fn capture(store:&Store)->Result<Self> {
        let path=checked(std::path::absolute(&store.path))?;
        publication::check_clear(&path)?;
        checked(crate::accounts::no_redirect(&path))?;
        let parent=path.parent().ok_or_else(bad)?;
        // Bind the nearest original existing ancestor across directory creation.
        // A missing default parent is initialized, never captured as None and
        // later silently adopted by the original source proof.
        let mut ancestor=parent;
        let anchor=loop {
            if let Some(directory)=checked(Directory::optional(ancestor))? {break directory;}
            ancestor=ancestor.parent().ok_or_else(bad)?;
        };
        checked(anchor.recheck())?;
        checked(fs::create_dir_all(parent))?;
        checked(anchor.recheck())?;
        let directory=checked(Directory::capture(parent))?;
        let lock=path.with_extension("lock");
        checked(crate::accounts::no_redirect(&lock))?;
        let opened=checked(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock))?;
        drop(opened);
        checked(directory.recheck())?;
        let lease=checked(SourceFile::capture(&lock,4096))?.ok_or_else(bad)?;
        checked(lease.hold_shared_lock())?;
        let owner=Self {directory,lease};
        owner.current()?;checked(anchor.recheck())?;
        publication::check_clear(&path)?;
        Ok(owner)
    }
    fn current(&self)->Result<()> {
        checked(self.directory.recheck())?;
        checked(self.lease.recheck())?;
        checked(self.directory.recheck())
    }
}
pub struct ReplacementGuard {
    blackshop:super::blackshop::PythonRoot,
    settings_owner:UpdateSettingsOwner,
    rewards:Option<crate::receipts::replacement::Fence>,
    original: Original,
    native: crate::economic::guildboss::ReplacementGuard,
    settings_lease:Option<super::usegift::MutationSettingsLease>,
    source_namespace:super::source_files::ReplacementNamespace,
    initialization:Option<super::stonedun::InitializedSourceLock>,
    story:super::source_files::StoryRootCustody,
    guildbox_root:super::guildbox::PaidRoot,
    pyramid:super::source_files::PyramidRootCustody,
    labyrinth:super::labyrinth_exploration::ReplacementOrigin,
}
impl ReplacementGuard {
    pub(crate) fn protected_settings(&self) -> Option<&[u8]> {
        self.original.0.protected.as_ref().map(SourceFile::raw)
    }

    pub(crate) fn update_source(&self)->Result<Value> {
        self.recheck()?;
        let binding=self.original.update_source(Some(&self.source_namespace))?;
        if let Some(rewards)=&self.rewards{if binding["rewardJournalIdentity"]!=rewards.physical_identity()?{return Err(bad());}}
        let captured=self.rewards.as_ref().map(|guard|guard.physical_identity()).transpose()?.unwrap_or_else(||json!({"parentExists":false,"path":self.original.0.path.parent().unwrap().join("free-rewards-v1.sqlite3")}));
        if binding["freeRewardIdentity"]!=captured{return Err(bad());}
        // Bind the parent guard's held physical DB, not a newly found file at
        // the same path. Mutable SQLite contents are deliberately not hashed.
        if binding["journalIdentity"] != self.native.physical_identity().map_err(|e|e.to_string())? {
            return Err(bad());
        }
        self.recheck()?;Ok(binding)
    }
    pub fn recheck(&self) -> Result<()> {
        self.labyrinth.current()?;
        self.blackshop.current()?;
        if let Some(fence)=&self.rewards{fence.current()?;}
        if let Some(initialization)=&self.initialization {initialization.current_for_replacement(&self.source_namespace)?;}
        self.settings_owner.current()?;
        if let Some(lease)=&self.settings_lease{lease.current()?;}
        self.source_namespace.current()?;self.original.current_for_replacement(&self.source_namespace)?;
        self.story.current()?;self.pyramid.current()?;self.guildbox_root.clear()?;
        self.native.current().map_err(|e|e.to_string())?;
        if let Some(guard)=&self.rewards{guard.recheck()?;}
        self.story.current()?;self.pyramid.current()?;self.guildbox_root.clear()?;
        self.original.current_for_replacement(&self.source_namespace)?;self.source_namespace.current()?;
        if let Some(lease)=&self.settings_lease{lease.current()?;}
        self.settings_owner.current()?;if let Some(fence)=&self.rewards{fence.current()?;}self.labyrinth.current()?;Ok(())
    }
}
impl Store {
    // This is produced only from the actual protected Store, never from a
    // frontend journal path. The helper compares every physical source mark.
    pub(crate) fn guildboss_update_source(&self) -> Result<Value> {
        let saved = self.snapshot()?;
        let source = self.legacy_source()?;
        let original = Original::capture(self, saved.revision.as_deref(), source.as_deref())?;
        original.update_source(None)
    }
    pub(crate) fn guildboss_update_source_current(binding: &Value) -> Result<()> {
        let path = binding["settingsPath"].as_str().ok_or_else(bad)?;
        let store = Store::new(PathBuf::from(path));
        if store.guildboss_update_source()? != *binding { return Err(bad()); }
        Ok(())
    }
    pub(crate) fn guildboss_update_replacement_guard(binding: &Value) -> Result<ReplacementGuard> {
        // Refuse a changed capsule before initializing any replacement path.
        Self::guildboss_update_source_current(binding)?;
        let path = binding["settingsPath"].as_str().ok_or_else(bad)?;
        let store = Store::new(PathBuf::from(path));
        // Obtain the same real Store's original source and DB only after the
        // parent has exited. Its BEGIN IMMEDIATE stays held by the return value.
        let free_original=crate::receipts::Journal::replacement_identity_for_settings(&store.path)?;
        if binding["freeRewardIdentity"]!=free_original{return Err(bad());}
        let guard = store.guildboss_replacement_guard()?;
        if guard.update_source()? != *binding { return Err(bad()); }
        guard.recheck()?;
        Ok(guard)
    }
    pub fn guildboss_replacement_guard(&self) -> Result<ReplacementGuard> {
        let settings_owner=UpdateSettingsOwner::capture(self)?;
        let rewards=self.reward_replacement_fence()?;
        let saved = self.snapshot()?;
        let source = self.legacy_source()?;
        let original = Original::capture(self, saved.revision.as_deref(), source.as_deref())?;
        // The update settings owner already holds the Store's mutation lock.
        // A local workspace does not have a legacy usegift import to retain.
        let settings_lease=if original.0.local_lock.is_some(){None}else{
            let gift_original=super::usegift::Original::capture(self,saved.revision.as_deref(),source.as_deref())?;
            Some(gift_original.mutation_lease()?)
        };
        let journal=original.journal_path();
        let initialization=super::stonedun::capture_initialized_source_lock(self,saved.revision.as_deref())?;
        let source_namespace=super::source_files::ReplacementNamespace::capture(journal.parent().ok_or_else(bad)?)?;
        let story=super::source_files::StoryRootCustody::capture(journal.parent().ok_or_else(bad)?)?;
        let guildbox_root=super::guildbox::PaidRoot::capture(journal.parent().ok_or_else(bad)?)?;guildbox_root.clear()?;
        let pyramid=super::source_files::PyramidRootCustody::capture(journal.parent().ok_or_else(bad)?)?;
        let labyrinth=super::labyrinth_exploration::ReplacementOrigin::capture(journal.parent().ok_or_else(bad)?)?;
        let native = crate::economic::guildboss::replacement_guard(&journal)
            .map_err(|e| format!("公會Boss原生尝试未结清或账本未确认，未替换或回退：{e}"))?;
        let blackshop=super::blackshop::PythonRoot::capture(journal.parent().ok_or_else(bad)?)?;
        let guard = ReplacementGuard { blackshop,settings_owner,rewards,original,native,settings_lease,source_namespace,story,initialization,guildbox_root,pyramid,labyrinth };
        guard.recheck()?;
        Ok(guard)
    }
}
#[cfg(test)]
#[test]
fn guildboss_archived_purchase_only_permits_a_new_service_day() {
    let root=tempfile::tempdir().unwrap();
    let folder=root.path().join("guildboss_paid_receipts");
    std::fs::create_dir(&folder).unwrap();
    let path=folder.join(format!("{}.json",crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()));
    let mut value=json!({"role":[7,"ns_300"],"schema":1,"pending":null,"administrativeDispositions":[{
        "disposition":"abandonedUnknownNotConfirmed","settlementEstablished":false,"replayAllowed":false,
        "authority":"automatic-expired-2026-11-27","recordedAt":"2026-12-12T23:25:26+08:00","originalSha256":"a".repeat(64),
        "original":{"day":20797,"boss":10701,"max_gold":20,"gold":1000,"before":{"count":0,"buy_count":0}}}]});
    std::fs::write(&path,serde_json::to_vec(&value).unwrap()).unwrap();
    let receipt=PaidReceipt::capture(root.path(),7,"ns_300").unwrap();
    assert!(receipt.blocks_day(20797));
    assert!(!receipt.blocks_day(20808));
    assert!(PaidReceipt::validate(&value,8,"ns_300").is_err());
    value["pending"]=json!({"day":20808});
    assert!(PaidReceipt::validate(&value,7,"ns_300").unwrap().0);
    value["administrativeDispositions"][0]["replayAllowed"]=json!(true);
    assert!(PaidReceipt::validate(&value,7,"ns_300").is_err());
}
pub(crate) struct PaidReceipt {
    folder: PathBuf,
    directory: Option<Directory>,
    path: PathBuf,
    file: Option<SourceFile>,
    pending: bool,
    archived_day: Option<i64>,
}
impl PaidReceipt {
    pub(super) fn validate(value:&Value,rid:u32,server:&str)->Result<(bool,Option<i64>)>{
        let object=value.as_object().ok_or_else(bad)?;
        if object.len()!=3+usize::from(object.contains_key("administrativeDispositions"))
            || value["schema"]!=1 || value["role"]!=json!([rid,server]) || !object.contains_key("pending"){
            return Err(bad());
        }
        let mut latest=None;
        for old in crate::historical_other_terminal::archives(value)? {
            let day=old["day"].as_i64().filter(|v|*v>0).ok_or_else(bad)?;
            if old["max_gold"]!=20 || old["boss"].as_u64().is_none_or(|n|n==0)
                || old["gold"].as_u64().is_none_or(|n|n<20) || old["before"]["count"]!=0
                || old["before"]["buy_count"]!=0 {
                return Err(bad());
            }
            latest=Some(latest.map_or(day,|v:i64|v.max(day)));
        }
        Ok((!value["pending"].is_null(),latest))
    }
    pub(crate) fn capture(source: &Path, rid: u32, server: &str) -> Result<Self> {
        let folder = source.join("guildboss_paid_receipts");
        let directory = checked(Directory::optional(&folder))?;
        let name = crate::legacy_giftcode::role_digest(rid, server)?;
        let path = folder.join(format!("{name}.json"));
        checked(source_files::absent(&path.with_extension("lock")))?;
        let file = checked(SourceFile::capture(&path, MAX_BYTES as u64))?;
        let (pending,archived_day) = if let Some(file) = &file {
            let value = checked(source_files::object(file.raw()))?;
            Self::validate(&value,rid,server)?
        } else {
            (false,None)
        };
        let value = Self {
            folder,
            directory,
            path,
            file,
            pending,
            archived_day,
        };
        value.current()?;
        Ok(value)
    }
    pub(crate) fn pending(&self) -> bool {
        self.pending
    }
    pub(crate) fn blocks_day(&self,day:i64)->bool {
        self.pending || self.archived_day.is_some_and(|old|day<=old)
    }
    pub(crate) fn current(&self) -> Result<()> {
        match &self.directory {
            Some(d) => checked(d.recheck())?,
            None => checked(source_files::absent(&self.folder))?,
        }
        checked(source_files::absent(&self.path.with_extension("lock")))?;
        checked(source_files::recheck_file(&self.path, self.file.as_ref()))
    }
}
impl Original {
    pub(crate) fn capture(
        store: &Store,
        expected: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        publication::check_clear(&store.path)?;
        let path = checked(std::path::absolute(&store.path))?;
        let parent = checked(Directory::optional(path.parent().ok_or_else(bad)?))?;
        let protected = checked(SourceFile::capture(&path, MAX_BYTES as u64))?;
        let revision = protected.as_ref().map(|f| digest(f.raw()));
        if revision.as_deref() != expected {
            return Err(bad());
        }
        let document = if let Some(file) = &protected {
            let text = checked(std::str::from_utf8(file.raw()))?;
            let plain = checked(credentials::unprotect(text))?;
            checked(serde_json::from_value::<Document>(checked(
                source_files::object(&plain),
            )?))?
        } else {
            default_document()
        };
        view(document.clone(), revision.clone())?;
        if document.legacy_source.as_deref() != source {
            return Err(bad());
        }
        let mut configs = BTreeMap::new();
        let source = if let Some(source) = source {
            if !source.is_absolute() || checked(source.canonicalize())?.as_path() != source {
                return Err(bad());
            }
            let dir = checked(Directory::capture(source))?;
            let mut any = false;
            for name in CONFIGS {
                let file_path = source.join(name);
                publication::check_clear(&file_path)?;
                let file = checked(SourceFile::capture(&file_path, MAX_BYTES as u64))?;
                any |= file.is_some();
                configs.insert(name.into(), file);
            }
            checked(source_files::verify_source_configs(&document, &dir, &configs))?;
            if !any && document.local_workspace.is_none() {
                return Err(bad());
            }
            Some(dir)
        } else {
            if !document.archive.is_empty() {
                return Err(bad());
            }
            None
        };
        let local_lock = checked(local_workspace::retain_task_lock(store, &document, source.as_ref()))?;
        let mut options = document
            .params
            .get("guildboss")
            .cloned()
            .unwrap_or(Value::Null);
        let local_paid = local_lock.is_some() && options[LOCAL_PAID] == Value::Bool(true);
        let workspace_policy = if local_paid {
            Some(recruit_policy::Captured::capture(&document, &path, revision.as_deref())?)
        } else {
            None
        };
        if local_lock.is_some() && !local_paid {
            if let Some(row) = options.as_object_mut() {
                row.insert("buy_limit".into(), json!(0));
            }
        }
        let original = Self(Arc::new(Held {
            path,
            parent,
            protected,
            revision,
            source,
            configs,
            local_lock,
            workspace_policy,
            options,
        }));
        original.current()?;
        Ok(original)
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn options(&self) -> &Value {
        &self.0.options
    }
    pub(crate) fn workspace_policy(&self, identity: &str) -> Result<Option<crate::spending::Policy>> {
        let Some(saved) = &self.0.workspace_policy else { return Ok(None); };
        Ok(saved.select(identity)?
            .filter(|origin| origin.kind() == recruit_policy::OriginKind::ExplicitGuiSave)
            .map(|origin| origin.policy().clone())
            .filter(|policy| policy.day_limit >= 20 && policy.categories["guildboss"] >= 20))
    }
    pub(crate) fn source(&self) -> Option<&Path> {
        self.0.source.as_ref().map(Directory::path)
    }
    pub(crate) fn is_local_workspace(&self) -> bool {
        self.0.local_lock.is_some()
    }
    pub(crate) fn check_workspace_owner(&self, owner: &super::recruit::LegacyCustody) -> Result<()> {
        if let Some(lock) = &self.0.local_lock {
            let source = self.0.source.as_ref().ok_or_else(bad)?;
            if !owner.matches_workspace(source, lock) {
                return Err(bad());
            }
            self.current()?;
        }
        Ok(())
    }
    pub(crate) fn journal_path(&self) -> PathBuf {
        self.source()
            .unwrap_or_else(|| self.0.path.parent().expect("absolute settings parent"))
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self) -> Result<()> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("settings.original");
        if !self.0.path.is_absolute()
            || self.0.protected.as_ref().map(|f| f.mark().hash()) != self.0.revision.as_deref()
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn current(&self) -> Result<()> {
        self.current_with_namespace(None)
    }
    fn current_for_replacement(&self, namespace: &source_files::ReplacementNamespace) -> Result<()> {
        self.current_with_namespace(Some(namespace))
    }
    fn current_with_namespace(&self, namespace: Option<&source_files::ReplacementNamespace>) -> Result<()> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("settings.current");
        self.original()?;
        #[cfg(all(test, windows))]
        let deep_publication1 = crate::transport::guildboss::cost_test("settings.publication1");
        publication::check_clear(&self.0.path)?;
        #[cfg(all(test, windows))]
        drop(deep_publication1);
        let parent = self.0.path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            source_files::recheck_protected_pair235(directory,&self.0.path,self.0.protected.as_ref(),bad,|| {
                if let Some(source)=&self.0.source {source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;}Ok(())
            })?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.path,self.0.protected.as_ref()))?;
            if let Some(source)=&self.0.source {source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;}
            checked(source_files::recheck_file(&self.0.path,self.0.protected.as_ref()))?;
            publication::check_clear(&self.0.path)?;
        }
        if let Some(lock) = &self.0.local_lock {
            let source = self.0.source.as_ref().ok_or_else(bad)?;
            if let Some(namespace) = namespace {
                checked(namespace.current_for_mark(source.path(), lock.mark()))?;
            } else {
                checked(lock.recheck())?;
            }
            checked(lock.diagnostic_raw())?;
            checked(source.recheck())?;
        }
        Ok(())
    }
    fn update_source(&self, namespace: Option<&source_files::ReplacementNamespace>) -> Result<Value> {
        self.current_with_namespace(namespace)?;
        let configs = self.0.configs.iter().map(|(name,file)|
            Ok((name.clone(), file.as_ref().map(|f| serde_json::to_value(f.mark()))
                .transpose().map_err(|_|bad())?.unwrap_or(Value::Null))))
            .collect::<Result<BTreeMap<String,Value>>>()?;
        let mut value = json!({"schema":1,"settingsPath":self.0.path,
            "settingsParent":self.0.parent.as_ref().map(Directory::id),
            "settingsMark":self.0.protected.as_ref().map(SourceFile::mark),
            "settingsRevision":self.0.revision,"source":self.source(),
            "sourceDirectory":self.0.source.as_ref().map(Directory::id),
            "configs":configs,"journalPath":self.journal_path(),
            "journalIdentity":crate::economic::guildboss::replacement_path_identity(&self.journal_path()).map_err(|e|e.to_string())?});
        if let Some(lock) = &self.0.local_lock {
            value["localWorkspaceLock"] = serde_json::to_value(lock.mark()).map_err(|_|bad())?;
        }
        let rewards=self.0.path.parent().ok_or_else(bad)?.join("free-rewards-v1.sqlite3");
        value["rewardJournalIdentity"]=if self.0.parent.is_some(){crate::settings::daily_complete::FreeJournalCustody::capture(&rewards)?.physical_identity()?}else{
            for suffix in["","-journal","-wal","-shm"]{let mut path=rewards.as_os_str().to_owned();path.push(suffix);let path=Path::new(&path);checked(crate::accounts::no_redirect(path))?;if !matches!(fs::symlink_metadata(path),Err(e)if e.kind()==std::io::ErrorKind::NotFound){return Err(bad());}}
            json!({"exists":false,"path":rewards})
        };
        value["freeRewardIdentity"]=crate::receipts::Journal::replacement_identity_for_settings(&self.0.path)?;
        value["guildboxPaidRoot"]=super::guildbox::PaidRoot::capture(self.journal_path().parent().ok_or_else(bad)?)?.evidence()?;
        self.current_with_namespace(namespace)?;
        Ok(value)
    }
    pub(crate) fn evidence(&self, options: &Value) -> Value {
        json!({"settingsPath":self.0.path,"settingsRevision":self.0.revision,
        "source":self.source(),"guildboss":options,"grantsWire":false})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy_admission::guildboss::GuildGuard;

    #[cfg(windows)]
    #[test]
    fn guildboss_current_partial_source_preserves_earlier_archive_without_admitting_replacements() {
        use crate::migration;

        let sender = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let receiver = tempfile::tempdir().unwrap();
        let settings = sender.path().join("settings-v1.protected");
        let archived_gui = br#"{"checked":["guildboss","sweep"],"concurrency":4}"#;
        let current_params = br#"{"guildboss":{"want":2,"buy_limit":0},"guildwar":{"fight":false}}"#;
        fs::write(first.path().join("gui_state.json"), archived_gui).unwrap();
        fs::write(first.path().join("unattended.lock"), b"").unwrap();
        fs::write(second.path().join("task_params.json"), current_params).unwrap();
        fs::write(second.path().join("unattended.lock"), b"").unwrap();

        let store = Store::new(settings);
        let first_saved = store.import_folder(None, first.path()).unwrap();
        let saved = store.import_folder(first_saved.revision.as_deref(), second.path()).unwrap();
        let source = store.legacy_source().unwrap().unwrap();
        assert_eq!(saved.selected, first_saved.selected);
        assert_eq!(saved.batch_concurrency, 4);
        let current = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        assert_eq!(current.options()["want"], 2);
        assert_eq!(current.options()["buy_limit"], 0);
        current.current().unwrap();
        drop(current);

        const PASS: &str = "offline-guild-source-test";
        let mut package = Vec::new();
        migration::export(sender.path(), PASS, |bytes| {
            package.extend_from_slice(bytes);
            Ok(())
        }).unwrap();
        migration::import(receiver.path(), &package, PASS).unwrap();
        let data = migration::generation::folder(receiver.path()).unwrap();
        let store = Store::new(data.join("settings-v1.protected"));
        let received = store.snapshot().unwrap();
        let revision = received.revision.as_deref();
        let source = store.legacy_source().unwrap().unwrap();
        assert_eq!(received.selected, first_saved.selected);
        assert_eq!(received.batch_concurrency, 4);
        let original = Original::capture(&store, revision, Some(&source)).unwrap();
        super::super::guild_modes::Original::capture(&store, revision, Some(&source)).unwrap();
        super::super::story_sweep::Original::capture(&store, revision, Some(&source)).unwrap();
        super::super::daily_complete::Original::capture(&store, revision, Some(&source)).unwrap();
        super::super::crossarena::Original::capture(&store, revision, Some(&source)).unwrap();
        super::super::usegift::Original::capture(&store, revision, Some(&source)).unwrap();
        let backup = store.backup_files(revision).unwrap();
        let params: Value = serde_json::from_slice(&backup["task_params.json"]).unwrap();
        assert_eq!(params["guildboss"]["want"], 2);
        let gui = source.join("gui_state.json");
        assert!(!gui.exists());
        fs::write(&gui, archived_gui).unwrap();
        assert!(original.current().is_err());
        assert!(Original::capture(&store, revision, Some(&source)).is_err());
        assert!(store.backup_files(revision).is_err());
        fs::remove_file(&gui).unwrap();

        let params = source.join("task_params.json");
        fs::rename(&params, source.join("prior_params.json")).unwrap();
        fs::write(params, current_params).unwrap();
        assert!(Original::capture(&store, revision, Some(&source)).is_err());
        assert_eq!(fs::read(first.path().join("gui_state.json")).unwrap(), archived_gui);
        assert!(!original.journal_path().exists());
    }

    #[test]
    fn guildboss_local_workspace_requires_explicit_budget_for_the_bound_role() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.create_local_workspace(None).unwrap();
        let source = store.local_workspace_path().unwrap();
        let identity = crate::spending::identity("guildboss-local", "gjx", 7, "ns_300").unwrap();
        let other = crate::spending::identity("guildboss-other", "gjx", 8, "ns_300").unwrap();
        let saved = store.save_task(saved.revision.as_deref(), "guildboss",
            json!({"allow_local_paid":true})).unwrap();
        let capture = |saved: &Snapshot| Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        assert!(capture(&saved).workspace_policy(&identity).unwrap().is_none());
        let mut care = care::defaults();
        let saved = store.save_care(saved.revision.as_deref(), None, care.clone()).unwrap();
        assert_eq!(capture(&saved).workspace_policy(&identity).unwrap().unwrap().categories["guildboss"], 20);
        care["spending"]["day_limit"] = json!(19);
        let saved = store.save_care(saved.revision.as_deref(), Some(&identity), care).unwrap();
        let original = capture(&saved);
        assert!(original.workspace_policy(&identity).unwrap().is_none());
        assert!(original.workspace_policy(&other).unwrap().is_some());
        assert!(!original.journal_path().exists());
    }

    #[test]
    fn guildboss_local_workspace_presets_and_legacy_zip_do_not_grant_purchase() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let initial = store.create_local_workspace(None).unwrap();
        let source = store.local_workspace_path().unwrap();
        let zip = BTreeMap::from([("task_params.json".into(),
            serde_json::to_vec(&json!({"guildboss":{"buy_limit":1,"allow_local_paid":true}})).unwrap())]);
        assert!(store.preview_backup_restore(initial.revision.as_deref(), &zip).is_err());

        let saved = store.save_parameter_preset(initial.revision.as_deref(), "Boss", "guildboss",
            json!({"want":2,"allow_local_paid":true})).unwrap();
        assert_eq!(saved.presets["parameters:Boss"].params["guildboss"], json!({"want":2}));
        let saved = store.apply_parameter_preset_scope(saved.revision.as_deref(), "parameters:Boss",
            &["guildboss".into()]).unwrap().settings;
        assert_eq!(saved.params["guildboss"]["want"], 2);
        assert_eq!(saved.params["guildboss"][LOCAL_PAID], false);

        let saved = store.save_task(saved.revision.as_deref(), "guildboss",
            json!({"allow_local_paid":true})).unwrap();
        let preset = store.save_preset(saved.revision.as_deref(), "Boss daily".into()).unwrap();
        let (key, row) = preset.presets.iter().find(|(_, value)| value.name == "Boss daily").unwrap();
        assert!(row.params["guildboss"].get(LOCAL_PAID).is_none());
        let reset = store.reset_task_parameter_defaults(preset.revision.as_deref()).unwrap().settings;
        let saved = store.apply_preset(reset.revision.as_deref(), key).unwrap();
        assert_eq!(saved.params["guildboss"][LOCAL_PAID], false);
        let original = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        assert_eq!(original.options()["buy_limit"], 0);
        assert!(!original.journal_path().exists());
    }

    #[test]
    fn guildboss_local_workspace_refuses_missing_or_replaced_owner_lock() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.create_local_workspace(None).unwrap();
        let source = store.local_workspace_path().unwrap();
        let original = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        let identity = crate::spending::identity("guildboss-local", "gjx", 7, "ns_300").unwrap();
        GuildGuard::capture(&original, &identity, 7, "ns_300").unwrap();
        let lock = source.join("unattended.lock");
        fs::rename(&lock, source.join("prior.lock")).unwrap();
        assert!(GuildGuard::capture(&original, &identity, 7, "ns_300").is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(GuildGuard::capture(&original, &identity, 7, "ns_300").is_err());
        assert!(Original::capture(&store, saved.revision.as_deref(), Some(&source)).is_err());
        assert!(!original.journal_path().exists());
    }
}
