//! Original arena preference/source custody only; never wire or financial authority.
use super::*;
use super::source_files::{Directory,SourceFile,CONFIGS};
use std::sync::Arc;
#[path="arena235_legacy_wins.rs"]
mod legacy_wins;

fn bad()->String {"Original arena source/account settings changed".into()}
fn checked<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T> {value.map_err(|_|bad())}
struct Held {
    protected_path:PathBuf,parent:Option<Directory>,protected:Option<SourceFile>,
    revision:Option<String>,source:Option<Directory>,configs:BTreeMap<String,Option<SourceFile>>,
    local_lock:Option<SourceFile>,
    options:Value,
    wins_path:PathBuf,wins_file:Option<SourceFile>,wins:legacy_wins::Wins235,
}
#[derive(Clone)]
pub(crate) struct Original(Arc<Held>,Option<crate::pvp::Selection>);
impl Original {
    pub(crate) fn with_pvp(mut self,parent:crate::settings::festivalclaim::Original)->Result<Self>{if self.1.is_some(){return Err(bad());}self.1=Some(crate::pvp::Selection::capture(parent,"arena",&self.0.options)?);self.current()?;Ok(self)}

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
            if !any&&document.local_workspace.is_none() {return Err(bad());}
            Some(directory)
        }else{
            if !document.archive.is_empty() {return Err(bad());}None
        };
        let local_lock=checked(local_workspace::retain_task_lock(store,&document,source.as_ref()))?;
        let options=document.params.get("arena").cloned().unwrap_or(Value::Null);
        let wins_path=source.as_ref().map(Directory::path).unwrap_or_else(||path.parent().expect("captured absolute parent"))
            .join("arena_daily_wins.sqlite3");
        let (wins_file,wins)=legacy_wins::capture(&wins_path)?;
        let original=Self(Arc::new(Held {protected_path:path,parent,protected,revision,source,configs,local_lock,options,wins_path,wins_file,wins}),None);
        original.current()?;Ok(original)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {self.1.as_ref().map_or(&self.0.options,crate::pvp::Selection::effective)}
    pub(crate) fn legacy_pending(&self,rid:u32,server:&str)->Result<bool> {
        self.current()?;Ok(self.0.wins.iter().any(|((owner,namespace,_),(_,pending))|*owner==rid&&namespace==server&&*pending))
    }
    pub(crate) fn legacy_wins(&self,rid:u32,server:&str,day:i64)->Result<u32> {
        self.current()?;
        if self.legacy_pending(rid,server)? {
            return Err("Original arena daily wins ledger has an unresolved battle".into());
        }
        Ok(self.0.wins.get(&(rid,server.into(),day)).map_or(0,|(wins,_)|*wins))
    }
    pub(crate) fn source(&self)->Option<&Path> {self.0.source.as_ref().map(Directory::path)}
    pub(crate) fn is_local_workspace(&self)->bool {self.0.local_lock.is_some()}
    pub(crate) fn check_workspace_owner(&self,owner:&recruit::LegacyCustody)->Result<()> {
        if let Some(lock)=&self.0.local_lock {
            let source=self.0.source.as_ref().ok_or_else(bad)?;
            if !owner.matches_workspace(source,lock) {return Err(bad());}
        }
        Ok(())
    }
    pub(crate) fn journal_path(&self)->PathBuf {
        self.source().unwrap_or_else(||self.0.protected_path.parent().expect("captured absolute parent"))
            .join("diamond_spending.sqlite3")
    }
    pub(crate) fn original(&self)->Result<()> {
        if let Some(parent)=&self.1{parent.current()?;}
        if !self.0.protected_path.is_absolute()
            ||self.0.protected.as_ref().map(|file|file.mark().hash())!=self.0.revision.as_deref() {return Err(bad());}
        Ok(())
    }
    pub(crate) fn current(&self)->Result<()> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("settings.current");
        self.original()?;publication::check_clear(&self.0.protected_path)?;
        let parent=self.0.protected_path.parent().ok_or_else(bad)?;
        if let Some(directory)=&self.0.parent {
            source_files::recheck_protected_pair235(directory,&self.0.protected_path,self.0.protected.as_ref(),bad,|| {
                if let Some(source)=&self.0.source {source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;}Ok(())
            })?;
        }else{
            checked(source_files::absent(parent))?;
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            if let Some(source)=&self.0.source {source_files::recheck_configs_with_source_error223(source,&self.0.configs,bad)?;}
            checked(source_files::recheck_file(&self.0.protected_path,self.0.protected.as_ref()))?;
            publication::check_clear(&self.0.protected_path)?;
        }
        if let Some(lock)=&self.0.local_lock {
            checked(lock.recheck())?;
            checked(lock.diagnostic_raw())?;
            checked(self.0.source.as_ref().ok_or_else(bad)?.recheck())?;
        }
        if let Some(directory)=self.0.source.as_ref().or(self.0.parent.as_ref()) {
            checked(source_files::recheck_arena_wins235(directory,&self.0.wins_path,self.0.wins_file.as_ref()))
        }else{legacy_wins::recheck(&self.0.wins_path,self.0.wins_file.as_ref())}
    }
    pub(crate) fn evidence(&self)->Value {
        let mut value=json!({"settingsPath":self.0.protected_path,"settingsRevision":self.0.revision,
            "source":self.source(),"arena":self.0.options,"legacyArenaWinsSha256":self.0.wins_file.as_ref().map(|file|file.mark().hash()),
            "legacyArenaWinsPath":self.0.wins_path,"grantsWire":false});
        if self.1.is_some() {value["arena"]=self.options().clone();}value
    }
}

#[cfg(all(test,windows))]
mod local_workspace_tests {
    use super::*;
    use crate::legacy_admission::{arena235::Guard235, crossarena::CrossarenaLegacy};

    #[test]
    fn arena_local_workspace_existing_owner_lock_is_required_by_both_routes() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings-v1.protected"));
        let saved = store.create_local_workspace(None).unwrap();
        let source = store.local_workspace_path().unwrap();
        let arena = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        let cross = super::super::crossarena::Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        let identity = crate::spending::identity("arena-local-primary", "gjx", 7, "ns_300").unwrap();
        Guard235::capture(&arena, &identity).unwrap();
        CrossarenaLegacy::capture(&cross, &identity).unwrap();
        let lock = source.join("unattended.lock");
        fs::rename(&lock, source.join("prior.lock")).unwrap();
        assert!(arena.current().is_err());
        assert!(cross.current().is_err());
        assert!(Guard235::capture(&arena, &identity).is_err());
        assert!(CrossarenaLegacy::capture(&cross, &identity).is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(Guard235::capture(&arena, &identity).is_err());
        assert!(CrossarenaLegacy::capture(&cross, &identity).is_err());
        assert!(!arena.journal_path().exists());
        assert!(!cross.journal_path().exists());
    }
}
