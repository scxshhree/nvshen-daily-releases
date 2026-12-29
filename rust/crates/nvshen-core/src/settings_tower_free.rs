//! Original unprojected free options; this never grants paid authority.
use super::*;
use source_files::{Directory, SourceFile};

pub(super) const LOCAL_PAID: &str = "allow_local_paid";

pub(super) fn strip_preset_authority(patch: &mut Map<String, Value>, is_local: bool) {
    patch.remove(LOCAL_PAID);
    if is_local {
        patch.remove("max_buy");
    }
}

#[derive(Clone)]
pub(super) struct TowerFreeOrigin {
    source: Directory,
    files: BTreeMap<&'static str, Option<SourceFile>>,
    fingerprint: String,
}

impl TowerFreeOrigin {
    pub(super) fn capture(document: &Document) -> Result<Self> {
        let source = document
            .legacy_source
            .as_ref()
            .ok_or("Import original settings before Tower mutations")?;
        TowerPaidOrigin::check_source(source)?;
        let source = Directory::capture(source)?;
        let mut files = BTreeMap::new();
        for name in ["task_params.json", "unattended_settings.json"] {
            let path = source.path().join(name);
            publication::check_clear(&path)?;
            let file = SourceFile::capture(&path, MAX_BYTES as u64)?;
            source_files::verify_source_config(document, &source, name, file.as_ref())
                .map_err(|_| "Original Tower source differs from its protected archive")?;
            files.insert(name, file);
        }
        let hashes: BTreeMap<_, _> = files.iter().map(|(&name, file)| {
            (name, file.as_ref().map(|file| file.mark().hash()))
        }).collect();
        let fingerprint = digest(&serde_json::to_vec(&hashes).map_err(|_| storage_error())?);
        let original = Self { source, files, fingerprint };
        original.recheck()?;
        Ok(original)
    }

    fn recheck(&self) -> Result<()> {
        let changed = |_| "Original Tower source changed".to_owned();
        self.source.recheck().map_err(changed)?;
        for (&name, file) in &self.files {
            let path = self.source.path().join(name);
            publication::check_clear(&path)?;
            source_files::recheck_file(&path, file.as_ref()).map_err(changed)?;
        }
        self.source.recheck().map_err(changed)
    }
}

impl EconomicAdmission {
    pub(crate) fn tower_options(
        &self,
        expected: Option<&str>,
    ) -> Result<crate::tower::TowerOptions> {
        if !self.matches_revision(expected) {
            return Err("Tower options belong to another saved revision".into());
        }
        let rows = self
            .tower
            .as_ref()
            .map_or_else(|| json!({}), |row| json!({"tower":row}));
        crate::tower::TowerOptions::canonical(&rows).map_err(|error| error.to_string())
    }

    pub(crate) fn tower_free_source(&self, expected: Option<&str>) -> Result<(&Path, &str)> {
        if !self.matches_revision(expected) {
            return Err("Tower source belongs to another saved revision".into());
        }
        let original = self.tower_free_origin.as_ref().map_err(Clone::clone)?;
        original.recheck()?;
        Ok((original.source.path(), &original.fingerprint))
    }
}
