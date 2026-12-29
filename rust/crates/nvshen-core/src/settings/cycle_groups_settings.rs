//! The saved rows stay byte-bound; cadence/reset overrides have separate live custody.
use super::*;use super::source_files::SourceFile;use std::sync::Arc;
#[derive(Clone)]pub(crate) struct Original(Arc<Held>);
struct Held{base:crate::settings::festivalclaim::Original,files:Vec<(PathBuf,Option<SourceFile>)>,cadence:Value,reset:Value}
impl Original{
 pub(crate) fn capture(store:&Store,expected:Option<&str>,source:Option<&Path>)->Result<Self>{
    let base=super::festivalclaim::Original::capture(store,expected,source)?;
    base.current()?;
    let mut files=vec![];
    let override_source=base.source().filter(|_|!base.is_local_workspace());
    let mut load=|name:&str,bundled:&str|->Result<Value>{
      if let Some(source)=override_source {
        let path=source.join(name);
        let file=SourceFile::capture(&path,MAX_BYTES as u64).map_err(|_|crate::cycle_groups::bad())?;
        let value=file.as_ref().map(|file|source_files::object(file.raw())).transpose()
          .map_err(|_|crate::cycle_groups::bad())?;
        files.push((path,file));
        if let Some(value)=value{return Ok(value);}
      }
      serde_json::from_str(bundled).map_err(|_|crate::cycle_groups::bad())
    };
    let cadence=load("activity_cadence.json",include_str!("../cycle_groups_cadence.json"))?;
    let reset=load("reset_cycles.json",include_str!("../cycle_groups_reset.json"))?;
    let held=Self(Arc::new(Held{base,files,cadence,reset}));
    held.current()?;
    Ok(held)
 }
 pub(crate) fn current(&self)->Result<()>{self.0.base.current()?;for(path,file)in &self.0.files{source_files::recheck_file(path,file.as_ref()).map_err(|_|crate::cycle_groups::bad())?;}self.0.base.current()}
 pub(crate) fn options(&self,key:&str)->Result<crate::cycle_groups::Options>{
    self.current()?;
    crate::cycle_groups::Options::parse(key,self.0.base.tasks().get(key))
 }
 pub(crate) fn cadence(&self)->&Value{&self.0.cadence}pub(crate) fn reset(&self)->&Value{&self.0.reset}
 pub(crate) fn base(&self)->&crate::settings::festivalclaim::Original{&self.0.base}
}

#[cfg(all(test,windows))]
mod tests {
    use super::*;

    #[test]
    fn cycle_groups_local_workspace_uses_bundled_catalog_and_retains_owner() {
        let root=tempfile::tempdir().unwrap();
        let store=Store::new(root.path().join("settings.protected"));
        let saved=store.create_local_workspace(None).unwrap();
        let source=store.local_workspace_path().unwrap();
        fs::write(source.join("reset_cycles.json"),b"not an imported override").unwrap();
        let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
        assert!(original.base().is_local_workspace());
        assert!(!crate::cycle_groups::reset_rows("reset_daily",original.reset()).unwrap().is_empty());
        assert!(!original.options("reset_daily").unwrap().writes());
        let lock=source.join("unattended.lock");
        fs::rename(&lock,source.join("previous.lock")).unwrap();
        assert!(original.current().is_err());
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(!lock.exists());
        fs::File::create(&lock).unwrap();
        assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
        assert!(original.current().is_err());
    }
}
