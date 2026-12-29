//! Original guildbox preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;

fn bad()->String {"Original guildbox source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    options:Value,
    workspace_lock:Option<SourceFile>,
    workspace_policy:Option<recruit_policy::Captured>,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>);
impl Original {
    pub(crate) fn capture(store:&Store,expected:Option<&str>,source:Option<&Path>)->Result<Self> {
        publication::check_clear(&store.path)?;
        let path=checked(std::path::absolute(&store.path))?;
        let parent=checked(Directory::optional(path.parent().ok_or_else(bad)?))?;
        let protected=checked(SourceFile::capture(&path,MAX_BYTES as u64))?;
        let revision=protected.as_ref().map(|file|digest(file.raw()));
        if revision.as_deref()!=expected {return Err(bad());}
        let document=match protected.as_ref() {
            Some(file)=>{
                let text=checked(std::str::from_utf8(file.raw()))?;
                let plain=checked(credentials::unprotect(text))?;
                checked(serde_json::from_value::<Document>(checked(source_files::object(&plain))?))?
            },
            None=>default_document(),
        };
        view(document.clone(),revision.clone())?;
        if document.legacy_source.as_deref()!=source {return Err(bad());}
        let mut configs=BTreeMap::new();
        let source=if let Some(source)=source {
            if !source.is_absolute()||checked(source.canonicalize())?.as_path()!=source {return Err(bad());}
            let directory=checked(Directory::capture(source))?;
            let mut any=false;
            for name in CONFIGS {
                let path=source.join(name);publication::check_clear(&path)?;
                let file=checked(SourceFile::capture(&path,MAX_BYTES as u64))?;
                any|=file.is_some();configs.insert(name.into(),file);
            }
            checked(source_files::verify_source_configs(&document, &directory, &configs))?;
            if !any && document.local_workspace.is_none() {return Err(bad());}
            Some(directory)
        }else{
            if !document.archive.is_empty() {return Err(bad());}None
        };
        let workspace_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let options=document.params.get("guildbox").cloned().unwrap_or_else(||json!({}));
        let workspace_policy=workspace_lock.as_ref()
            .map(|_|recruit_policy::Captured::capture(&document,&path,revision.as_deref()))
            .transpose()?;
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,options,workspace_lock,workspace_policy}));
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {&self.0.options}
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.workspace_lock.is_some()}
    pub(crate) fn check_workspace_owner(&self,owner:&super::recruit::LegacyCustody)->Result<()> {
        if let Some(lock)=&self.0.workspace_lock {
            if !owner.matches_workspace(self.0.source.as_ref().ok_or_else(bad)?,lock) {return Err(bad());}
            self.current()?;
        }
        Ok(())
    }
    pub(crate) fn workspace_spending_policy(&self,identity:&str)->Result<crate::spending::Policy> {
        self.current()?;
        let saved=self.0.workspace_policy.as_ref().ok_or_else(bad)?;
        let origin=saved.select(identity)?
            .filter(|origin|origin.kind()==recruit_policy::OriginKind::ExplicitGuiSave)
            .ok_or("本机公会宝箱的付费操作需要先保存该角色适用的钻石预算")?;
        Ok(origin.policy().clone())
    }
    pub(crate) fn journal_path(&self)->PathBuf {
        self.source().unwrap_or_else(||self.0.protected_path.parent().expect("captured absolute parent"))
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self)->Result<()> {
        if !self.0.protected_path.is_absolute()
            ||self.0.protected.as_ref().map(|file|file.mark().hash())!=self.0.revision.as_deref() {return Err(bad());}
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        self.original()?;publication::check_clear(&self.0.protected_path)?;
        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        match &self.0.parent {Some(directory)=>checked(directory.recheck())?,None=>checked(source_files::absent(parent))?}
        checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        if let Some(source)=&self.0.source {
            source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;
            if let Some(lock)=&self.0.workspace_lock {
                checked(lock.recheck())?;
                checked(lock.diagnostic_raw())?;
                checked(source.recheck())?;
            }
        }
        checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
        publication::check_clear(&self.0.protected_path)?;
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"guildbox":self.0.options,"grantsWire":false})
    }
}

/// Uses the same native lock file as Store::update_checked. It prevents a
/// cooperative source switch from racing an absent gift journal into existence.
pub(crate) struct MutationSettingsLease {file:SourceFile,workspace_lock:Option<SourceFile>}
impl MutationSettingsLease {
    pub(crate) fn current(&self)->Result<()> {
        checked(self.file.recheck())?;
        if let Some(lock)=&self.workspace_lock {
            checked(lock.recheck())?;
            checked(lock.diagnostic_raw())?;
        }
        Ok(())
    }
}
impl Original {
    pub(crate) fn mutation_lease(&self)->Result<MutationSettingsLease> {
        self.current()?;let path=self.0.protected_path.with_extension("lock");
        checked(crate::accounts::no_redirect(&path))?;
        let created=checked(OpenOptions::new().read(true).write(true).create(!self.is_local_workspace()).truncate(false).open(&path))?;drop(created);
        let file=checked(SourceFile::capture(&path,4096))?.ok_or_else(bad)?;
        checked(file.hold_shared_lock())?;
        let workspace_lock=self.0.workspace_lock.as_ref().map(|lock|
            checked(local_workspace::lease_task_lock(self.0.source.as_ref().ok_or_else(bad)?,lock))).transpose()?;
        let lease=MutationSettingsLease {file,workspace_lock};lease.current()?;self.current()?;Ok(lease)
    }
}

#[cfg(test)]
mod local_workspace_tests {
    use super::*;

    #[test]
    fn guildbox_local_workspace_refuses_missing_and_replaced_owner_lock() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("settings.protected"));
        let saved=store.create_local_workspace(None).unwrap();
        let source=store.local_workspace_path().unwrap();
        let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
        original.mutation_lease().unwrap();
        let lock=source.join("unattended.lock");
        fs::rename(&lock,source.join("prior.lock")).unwrap();
        assert!(original.current().is_err());
        assert!(original.mutation_lease().is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(!original.journal_path().exists());
    }
}

/// Pin all old per-role paid receipts and the directory census. Python publishes
/// with an unscoped NamedTemporaryFile, so an unknown leaf cannot be adopted.
pub(crate) struct PaidRoot {source_path:PathBuf,source:Option<Directory>,path:PathBuf,directory:Option<Directory>,files:BTreeMap<String,SourceFile>,archive:Option<Directory>,archived:BTreeMap<String,SourceFile>,pending:bool}
impl PaidRoot {
    fn names(path:&Path)->Result<Vec<String>> {
        let mut names=Vec::new();for entry in checked(fs::read_dir(path))? {let entry=checked(entry)?;
            let name=entry.file_name().into_string().map_err(|_|bad())?;if names.len()>=100000 {return Err(bad());}
            if name=="expired" && checked(entry.file_type())?.is_dir(){continue;}
            if !name.is_ascii()||name.len()!=69||!name.ends_with(".json")||!name[..64].bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase()) {return Err("旧公会付费收据存在锁、临时文件或未知文件，未继续".into());}
            names.push(name);
        }names.sort();if names.windows(2).any(|pair|pair[0]==pair[1]) {return Err(bad());}Ok(names)
    }
    pub(crate) fn capture(source:&Path)->Result<Self> {
        let source_path=source.to_path_buf();let source=checked(Directory::optional(&source_path))?;let path=source_path.join("guildboss_paid_receipts");let directory=checked(Directory::optional(&path))?;
        let mut files=BTreeMap::new();let mut pending=false;
        let mut archived=BTreeMap::new();
        let archive=checked(Directory::optional(&path.join("expired")))?;
        if directory.is_some() {for name in Self::names(&path)? {
            let file=checked(SourceFile::capture(&path.join(&name),MAX_BYTES as u64))?.ok_or_else(bad)?;
            let value=checked(source_files::object(file.raw()))?;let role=value["role"].as_array().ok_or_else(bad)?;
            if role.len()!=2 {return Err(bad());}
            let rid=role[0].as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or_else(bad)?;
            let server=role[1].as_str().filter(|s|!s.trim().is_empty()&&s.len()<=256&&!s.chars().any(char::is_control)).ok_or_else(bad)?;
            if name!=format!("{}.json",crate::legacy_giftcode::role_digest(rid,server)?) {return Err(bad());}
            pending|=super::guildboss::PaidReceipt::validate(&value,rid,server)?.0;
            for row in value["administrativeDispositions"].as_array().into_iter().flatten(){
                let hash=row["originalSha256"].as_str().ok_or_else(bad)?;
                let leaf=format!("{}-{hash}.json",&name[..64]);
                let prior=checked(SourceFile::capture(&path.join("expired").join(&leaf),MAX_BYTES as u64))?.ok_or_else(bad)?;
                let original=checked(source_files::object(prior.raw()))?;
                if digest(prior.raw())!=hash||original["role"]!=value["role"]||original["pending"]!=row["original"]
                    || original["schema"]!=1 || archived.insert(leaf,prior).is_some(){return Err(bad());}
            }
            files.insert(name,file);
        }}
        let root=Self {source_path,source,path,directory,files,archive,archived,pending};root.current()?;Ok(root)
    }
    pub(crate) fn current(&self)->Result<()> {
        if let Some(source)=&self.source {checked(source.recheck())?;}else{checked(source_files::absent(&self.source_path))?;}
        match &self.directory {
            None=>checked(source_files::absent(&self.path))?,
            Some(directory)=>{checked(directory.recheck())?;if Self::names(&self.path)?!=self.files.keys().cloned().collect::<Vec<_>>() {return Err(bad());}
                for file in self.files.values() {checked(file.recheck())?;}
                let path=self.path.join("expired");
                if let Some(archive)=&self.archive {
                    checked(archive.recheck())?;
                    let mut seen=0;
                    for entry in checked(fs::read_dir(&path))? {
                        let leaf=checked(entry)?.file_name().into_string().map_err(|_|bad())?;
                        checked(self.archived.get(&leaf).ok_or_else(bad)?.recheck())?;
                        seen+=1;
                    }
                    if seen!=self.archived.len(){return Err(bad());}
                    checked(archive.recheck())?;
                }else{checked(source_files::absent(&path))?;}
                checked(directory.recheck())?;
            },
        }if let Some(source)=&self.source {checked(source.recheck())}else{checked(source_files::absent(&self.source_path))}
    }
    pub(crate) fn clear(&self)->Result<()> {self.current()?;if self.pending {return Err("旧公会消费结果待核实，未更换来源、更新或回退".into());}self.current()}
    pub(crate) fn evidence(&self)->Result<Value> {self.current()?;let files=self.files.iter().map(|(name,file)|Ok((name.clone(),serde_json::to_value(file.mark()).map_err(|_|bad())?)))
        .collect::<Result<BTreeMap<_,_>>>()?;Ok(json!({"path":self.path,"directory":self.directory.as_ref().map(Directory::id),"files":files}))}
}

#[cfg(all(test,windows))]
#[path="guildbox_paid_root_tests.rs"]
mod tests;
