//! Retained original Python exploration history for source switch and updater.
use super::*;
pub(crate) struct ReplacementOrigin{
    source:PathBuf,parent:Option<Directory>,folder:Option<Directory>,files:BTreeMap<String,SourceFile>,legacy:Option<SourceFile>,
}
impl ReplacementOrigin{
    pub(crate) fn capture(source:&Path)->Result<Self>{
        if !source.is_absolute(){return Err(fail());}
        let parent=check(Directory::optional(source))?;let path=source.join("exploration_receipts");
        let folder=if parent.is_some(){check(Directory::optional(&path))?}else{None};let mut files=BTreeMap::new();
        if folder.is_some(){for name in leaf_names(&path)?{
            let file=check(SourceFile::capture(&path.join(&name),128*1024*1024))?.ok_or_else(fail)?;
            let raw=check(super::super::source_files::object(file.raw()))?;let(identity,state,_,_)=row(&raw)?;
            let hash=format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(python_json(&identity)?.as_bytes()));
            if name!=format!("{hash}.json")||state!="confirmed"{return Err(fail());}files.insert(name,file);
        }}
        let legacy=if parent.is_some(){check(SourceFile::capture(&source.join("unattended.json"),512*1024*1024))?}else{None};
        if let Some(file)=&legacy{crate::settings::labyrinth_legacy::replacement_record(&check(super::super::source_files::object(file.raw()))?)?;}
        let value=Self{source:source.into(),parent,folder,files,legacy};value.current()?;Ok(value)
    }
    pub(crate) fn current(&self)->Result<()>{
        let Some(parent)=&self.parent else{return check(super::super::source_files::absent(&self.source));};
        check(parent.recheck())?;let path=self.source.join("exploration_receipts");
        if let Some(folder)=&self.folder{
            check(folder.recheck())?;if leaf_names(&path)?!=self.files.keys().cloned().collect::<Vec<_>>(){return Err(fail());}
            for file in self.files.values(){check(file.recheck())?;}check(folder.recheck())?;
        }else{check(super::super::source_files::absent(&path))?;}
        check(super::super::source_files::recheck_file(&self.source.join("unattended.json"),self.legacy.as_ref()))?;
        check(parent.recheck())
    }
}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    fn record(source:&Path,state:&str)->PathBuf{
        let folder=source.join("exploration_receipts");std::fs::create_dir_all(&folder).unwrap();let identity=json!([7,"ns_300","guess",[0,0],100,1,110022]);
        let hash=format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(python_json(&identity).unwrap().as_bytes()));let path=folder.join(format!("{hash}.json"));
        std::fs::write(&path,serde_json::to_vec(&json!({"schema":1,"identity":identity,"state":state,"history":[],"future":{"zero":0,"empty":[],"null":null}})).unwrap()).unwrap();path
    }
    #[test]fn labyrinth_original_exploration_pending_blocks_source_and_updater_without_rewriting_any_bytes(){
        let root=tempfile::tempdir().unwrap();let path=record(root.path(),"pending");let raw=std::fs::read(&path).unwrap();assert!(ReplacementOrigin::capture(root.path()).is_err());assert_eq!(std::fs::read(path).unwrap(),raw);
    }
    #[test]fn labyrinth_original_confirmed_history_same_byte_replacement_invalidates_held_update_owner(){
        let root=tempfile::tempdir().unwrap();let path=record(root.path(),"confirmed");let owner=ReplacementOrigin::capture(root.path()).unwrap();owner.current().unwrap();let raw=std::fs::read(&path).unwrap();let old=root.path().join("retained-original.json");std::fs::rename(&path,&old).unwrap();std::fs::write(&path,&raw).unwrap();assert!(owner.current().is_err());assert_eq!(std::fs::read(path).unwrap(),std::fs::read(old).unwrap());
    }
    #[test]fn labyrinth_original_role_state_blocked_is_not_hidden_by_generic_projection_during_update(){
        let root=tempfile::tempdir().unwrap();let identity="a".repeat(64);let mut raw=json!({"schema":1,"enabled":false,"roles":{}});raw["roles"][&identity]=json!({"labyrinth_state":"blocked","future":false});std::fs::write(root.path().join("unattended.json"),serde_json::to_vec(&raw).unwrap()).unwrap();assert!(ReplacementOrigin::capture(root.path()).is_err());
    }
}
