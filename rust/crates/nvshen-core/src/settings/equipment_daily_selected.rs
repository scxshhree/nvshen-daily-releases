//! Raw protected row and original imported-file state, not a public projection.
use super::*;
use source_files::{Directory, SourceFile};

#[derive(Clone)]
pub(super) struct EquipmentDailyOrigin {
    source: Directory,
    task_params: Option<SourceFile>,
    fingerprint: String,
}
impl EquipmentDailyOrigin {
    pub(super) fn capture(document: &Document) -> Result<Option<Self>> {
        let Some(source) = document.legacy_source.as_ref() else {
            return Ok(None);
        };
        let source = Directory::capture(source)?;
        let name = "task_params.json";
        let path = source.path().join(name);
        publication::check_clear(&path)?;
        let task_params = SourceFile::capture(&path, MAX_BYTES as u64)?;
        source_files::verify_source_config(document, &source, name, task_params.as_ref())
            .map_err(|_| "Original equipment source differs from its protected archive")?;
        let files = BTreeMap::from([(name, task_params.as_ref().map(|file| file.mark().hash()))]);
        let fingerprint = digest(&serde_json::to_vec(&files).map_err(|_| storage_error())?);
        let origin = Self { source, task_params, fingerprint };
        origin.recheck()?;
        Ok(Some(origin))
    }
    fn recheck(&self) -> Result<()> {
        let path = self.source.path().join("task_params.json");
        let changed = |_| "Original equipment source changed".to_owned();
        self.source.recheck().map_err(changed)?;
        publication::check_clear(&path)?;
        source_files::recheck_file(&path, self.task_params.as_ref()).map_err(changed)?;
        self.source.recheck().map_err(changed)
    }
}
impl EconomicAdmission {
    pub(crate) fn equipment_daily_selected(
        &self,
        expected: Option<&str>,
    ) -> Result<(
        crate::equipment_daily_selected::Options,
        Option<(PathBuf, String)>,
    )> {
        if !self.matches_revision(expected) {
            return Err("Equipment daily options belong to another revision".into());
        }
        self.equipment(expected)?;
        let options = crate::equipment_daily_selected::Options::parse(self.equipment.as_ref())
            .map_err(|error| error.to_string())?;
        let origin = self.equipment_daily_origin.as_ref().map_err(Clone::clone)?;
        let source = origin
            .as_ref()
            .map(|origin| {
                origin.recheck()?;
                Ok::<_, String>((origin.source.path().to_path_buf(), origin.fingerprint.clone()))
            })
            .transpose()?;
        Ok((options, source))
    }
}

impl EconomicAdmission{
    pub(crate) fn complete_equipment_daily_v8(&self,expected:Option<&str>,parameters:&Value)->Result<(crate::equipment_daily_selected::Options,Option<(PathBuf,String)>)>{
        if !self.matches_revision(expected){return Err("Original DAILY equipment revision differs".into());}
        let options=crate::equipment_daily_selected::Options::complete_daily_v8(parameters).map_err(|e|e.to_string())?;
        let origin=self.equipment_daily_origin.as_ref().map_err(Clone::clone)?;let source=origin.as_ref().map(|origin|{origin.recheck()?;Ok::<_,String>((origin.source.path().to_path_buf(),origin.fingerprint.clone()))}).transpose()?;Ok((options,source))
    }
}

#[cfg(all(test, windows))]
#[test]
fn equipment_daily_partial_import_keeps_original_options_and_source_absence() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    let params = br#"{"equipmake":{"base_id":40102,"num":1,"times":1,"dry_run":true,"daily_only":true}}"#;
    fs::write(first.join("task_params.json"), params).unwrap();
    fs::write(second.join("gui_state.json"), br#"{"checked":["equipmake"]}"#).unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.import_folder(None, &first).unwrap();
    let saved = store.import_folder(saved.revision.as_deref(), &second).unwrap();
    let revision = saved.revision.as_deref();
    let load = || store.execution_admission(revision).unwrap().into_parts().2;
    let selected = load();
    let (options, source) = selected.equipment_daily_selected(revision).unwrap();
    assert_eq!(options.roots(), &[40102]);
    assert!(options.dry_run());
    assert_eq!(source.unwrap().0, second.canonicalize().unwrap());
    fs::write(second.join("task_params.json"), params).unwrap();
    assert!(selected.equipment_daily_selected(revision).is_err());
    assert!(load().equipment_daily_selected(revision).is_err());
}
