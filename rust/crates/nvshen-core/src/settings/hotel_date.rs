use super::*;
use crate::free_rewards::hotel_date::rules::Plan;
use source_files::{Directory, SourceFile};

#[derive(Clone)]
pub(crate) struct Original {
    store: Store,
    revision: Option<String>,
    source: Option<PathBuf>,
    files: BTreeMap<String, Option<String>>,
    row: Option<Value>,
    plan: Plan,
}
impl Original {
    pub(crate) fn capture(
        store: &Store,
        revision: Option<&str>,
        source: Option<&Path>,
    ) -> Result<Self> {
        let raw = read(&store.path)?;
        let actual = raw.as_ref().map(|bytes| digest(bytes));
        if actual.as_deref() != revision {
            return Err("Original date revision changed".into());
        }
        let doc = decode(raw.as_deref().map(Vec::as_slice))?;
        if doc.legacy_source.as_deref() != source {
            return Err("Original date source changed".into());
        }
        let row = doc.params.get("date").cloned();
        let plan = Plan::parse(row.as_ref())?;
        let mut files = BTreeMap::new();
        if let Some(folder) = source {
            TowerPaidOrigin::check_source(folder)?;
            let directory = Directory::capture(folder)?;
            for name in ["task_params.json", "unattended_settings.json"] {
                let path = folder.join(name);
                publication::check_clear(&path)?;
                let file = SourceFile::capture(&path, MAX_BYTES as u64)?;
                source_files::verify_source_config(&doc, &directory, name, file.as_ref())
                    .map_err(|_| "Original date source differs from protected archive")?;
                files.insert(name.into(), file.map(|file| file.mark().hash().to_owned()));
            }
            directory.recheck()?;
        }
        Ok(Self {
            store: store.clone(),
            revision: actual,
            source: source.map(Path::to_path_buf),
            files,
            row,
            plan,
        })
    }
    pub(crate) fn recheck(&self) -> Result<()> {
        let fresh = Self::capture(
            &self.store,
            self.revision.as_deref(),
            self.source.as_deref(),
        )?;
        if fresh.row != self.row || fresh.files != self.files || fresh.plan != self.plan {
            return Err("Original date row/source changed".into());
        }
        Ok(())
    }
    pub(crate) fn plan(&self) -> &Plan {
        &self.plan
    }
    pub(crate) fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"revision":self.revision,"sourceHashes":self.files,"plan":self.plan,"row":self.row})
    }
}
#[cfg(test)]
#[path = "hotel_date_tests.rs"]
mod tests;
