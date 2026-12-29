use super::{decode, digest, read, Document, Snapshot, Store};
use serde_json::Value;
use std::path::PathBuf;

pub(crate) fn preserve_original_row(document: &Document, snapshot: &mut Snapshot) {
    if let Some(row) = document.params.get("dailytask") {
        snapshot.params.insert("dailytask".into(), row.clone());
    } else {
        snapshot.params.remove("dailytask");
    }
}

#[derive(Clone)]
pub(crate) struct Original {
    pub(crate) revision: Option<String>,
    pub(crate) source: Option<PathBuf>,
    pub(crate) row: Value,
}

impl Store {
    pub(crate) fn daily_submission_original(
        &self,
        expected: Option<&str>,
    ) -> Result<Original, String> {
        let raw = read(&self.path)?;
        let revision = raw.as_ref().map(|bytes| digest(bytes));
        if revision.as_deref() != expected {
            return Err("The original dailytask settings revision changed".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        let row = document
            .params
            .get("dailytask")
            .cloned()
            .ok_or("The original dailytask settings row is missing")?;
        crate::tasks::daily_submission::Options::from_original(Some(&row))?;
        Ok(Original {
            revision,
            source: document.legacy_source,
            row,
        })
    }
}

#[cfg(all(test, windows))]
#[path = "settings_daily_submission_tests.rs"]
mod tests;
