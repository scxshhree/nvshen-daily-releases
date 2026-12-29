//! Global plan preference and reuse of the existing retained settings/source custody.
use super::*;
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormationPlan {
    pub revision: Option<String>,
    pub plan: u8,
}
fn effective(document: &Document) -> Result<u8> {
    if let Some(plan) = document.global_formation {
        return (plan <= 30).then_some(plan).ok_or_else(storage_error);
    }
    let Some(value) = document
        .archive
        .get("gui_state.json")
        .and_then(|v| v.get("formation_no"))
    else {
        return Ok(0);
    };
    if value.is_null() || value == &json!(false) || value == &json!("") {
        return Ok(0);
    }
    let value = value
        .as_u64()
        .or_else(|| value.as_str().and_then(|v| v.parse::<u64>().ok()))
        .filter(|v| *v <= 30)
        .ok_or("原全局阵容编号无效，未替换为默认方案")?;
    Ok(value as u8)
}
impl Store {
    pub fn formation_plan(&self) -> Result<FormationPlan> {
        let raw = read(&self.path)?;
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        view(document.clone(), None)?;
        Ok(FormationPlan {
            revision: raw.as_ref().map(|v| digest(v)),
            plan: effective(&document)?,
        })
    }
    pub fn save_formation_plan(&self, revision: Option<&str>, plan: u8) -> Result<FormationPlan> {
        if plan > 30 {
            return Err("全局阵容方案必须为0至30".into());
        }
        let snapshot = self.update(revision, |document| {
            document.global_formation = Some(plan);
            Ok(())
        })?;
        Ok(FormationPlan {
            revision: snapshot.revision,
            plan,
        })
    }
    pub(crate) fn formation_original(
        &self,
        revision: Option<&str>,
        mutation: bool,
    ) -> Result<Original> {
        let (_, source) = self.task_admission(revision)?;
        let shared = super::usegift::Original::capture(self, revision, source.as_deref())?;
        let lease = if mutation {
            Some(shared.mutation_lease()?)
        } else {
            None
        };
        let value = Original {
            shared,
            lease,
            store: self.clone(),
            revision: revision.map(str::to_owned),
            journal: self
                .path
                .parent()
                .ok_or_else(storage_error)?
                .join("free-rewards-v1.sqlite3"),
        };
        value.current()?;
        Ok(value)
    }
}
pub(crate) struct Original {
    shared: super::usegift::Original,
    lease: Option<super::usegift::MutationSettingsLease>,
    store: Store,
    revision: Option<String>,
    journal: PathBuf,
}
impl Original {
    pub(crate) fn current(&self) -> Result<()> {
        self.shared.current()?;
        if let Some(lease) = &self.lease {
            lease.current()?;
        }
        let _ = self.store.task_admission(self.revision.as_deref())?;
        Ok(())
    }
    pub(crate) fn journal(&self) -> &Path {
        &self.journal
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"revision":self.revision,"retainedSource":self.shared.evidence(),"grantsWire":false})
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn saved_global_plan_preserves_imported_and_unknown_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("settings-v1.protected"));
        store
            .update(None, |d| {
                d.archive.insert(
                    "gui_state.json".into(),
                    json!({"formation_no":17,"unknown":false,"zero":0,"null":null}),
                );
                Ok(())
            })
            .unwrap();
        let first = store.formation_plan().unwrap();
        assert_eq!(first.plan, 17);
        let changed = store
            .save_formation_plan(first.revision.as_deref(), 0)
            .unwrap();
        assert_eq!(changed.plan, 0);
        let raw = read(&store.path).unwrap().unwrap();
        let document = decode(Some(&raw)).unwrap();
        assert_eq!(
            document.archive["gui_state.json"],
            json!({"formation_no":17,"unknown":false,"zero":0,"null":null})
        );
        assert_eq!(
            Store::new(store.path.clone())
                .formation_plan()
                .unwrap()
                .plan,
            0
        );
        let before = fs::read(&store.path).unwrap();
        assert!(store
            .save_formation_plan(first.revision.as_deref(), 4)
            .is_err());
        assert!(store
            .save_formation_plan(changed.revision.as_deref(), 31)
            .is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }
    #[test]
    fn malformed_legacy_global_plan_is_not_silently_turned_into_default() {
        let mut d = default_document();
        d.archive
            .insert("gui_state.json".into(), json!({"formation_no":99}));
        assert!(effective(&d).is_err());
    }
}
