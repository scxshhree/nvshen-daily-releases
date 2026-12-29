//! Child of saved dispatch admission, retaining the SAME initial and selection owners.
use super::*;
use crate::dispatch_execute::Draft;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredSelection {
    pub(crate) source: PathBuf,
    pub(crate) journal: PathBuf,
    pub(crate) identity: String,
    pub(crate) rid: u32,
    pub(crate) server: String,
    pub(crate) name: String,
    pub(crate) settings: Value,
    pub(crate) plan: Value,
}

impl StoredSelection {
    pub(crate) fn validate(&self) -> Result<(), String> {
        #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.stored-selection.validate");
        if self.rid == 0 || !crate::login::directory::valid_server_id(&self.server)
            || self.name.trim().is_empty() || self.name.len() > 512
            || self.name.chars().any(char::is_control)
            || !crate::migration_lineage::historical_absolute(&self.source) || !crate::migration_lineage::historical_absolute(&self.journal)
            || crate::migration_lineage::historical_file_name(&self.journal)
                != Some("free-rewards-v1.sqlite3")
            || self.plan["identity"].as_str() != Some(self.identity.as_str())
        {
            return Err("Stored dispatch selection role or original path changed".into());
        }
        crate::dispatch_plan::receipt_replay::replay_saved(&self.settings, &self.plan)?;
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct ReceiptSelection {
    saved: SavedDispatchPlan,
    draft: Draft,
    stored: Arc<StoredSelection>,
}

impl SavedDispatchPlan {
    pub(crate) fn receipt_selection(&self, draft: &Draft) -> Result<ReceiptSelection, String> {
        self.recheck()?;
        if !draft.receipt_uses_plan(self.plan()) {
            return Err("The action draft does not retain this entire saved plan".into());
        }
        if draft.kind() == crate::dispatch_execute::ActionKind::DiamondRefresh30 {
            self.check_paid_source()?;
        }
        let role = self.role();
        if draft.context().role().rid != role.rid
            || draft.context().role().server_id != role.server_id
            || draft.context().role().name != role.name
        {
            return Err("Saved selection and native draft name/role differ".into());
        }
        let original = self.execution.retained_dispatch_original()?;
        let stored = StoredSelection {
            source: original.source().to_path_buf(),
            journal: self.execution.reward.journal_path.clone(),
            identity: self.identity().into(),
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            settings: original.receipt_snapshot()?,
            plan: self.plan().evidence(),
        };
        stored.validate()?;
        let selection = ReceiptSelection {
            saved:self.clone(),
            draft:draft.clone(),
            stored: Arc::new(stored),
        };
        selection.recheck()?;
        Ok(selection)
    }
}

impl ReceiptSelection {
    pub(crate) fn uses_saved(&self, saved: &SavedDispatchPlan) -> bool {
        self.saved.same(saved)
    }

    pub(crate) fn recheck(&self) -> Result<(), String> {
        #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.receipt-selection.recheck");
        self.saved.recheck()?;
        self.require_checked_saved(&self.saved)
    }

    // The snapshot was validated before being sealed. Callers still have to
    // check the current saved owner; this only checks its exact receipt binding.
    pub(crate) fn require_checked_saved(&self, saved: &SavedDispatchPlan) -> Result<(), String> {
        let original = saved.execution.retained_dispatch_original()?;
        if !self.uses_saved(saved)
            || !self.draft.receipt_uses_plan(saved.plan())
            || self.stored.source.as_path() != original.source()
            || self.stored.journal != saved.execution.reward.journal_path
            || self.stored.identity != saved.identity()
            || self.stored.rid != saved.role().rid
            || self.stored.server != saved.role().server_id
            || self.stored.name != saved.role().name
            || self.stored.plan != saved.plan().evidence()
        {
            return Err("Original dispatch selection/source/journal changed".into());
        }
        Ok(())
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.saved.same(&other.saved) && self.draft.same(&other.draft)
            && self.stored == other.stored
    }
    pub(crate) fn draft(&self) -> &Draft { &self.draft }
    pub(crate) fn stored(&self) -> &StoredSelection { &self.stored }
    pub(crate) fn journal_path(&self) -> &Path { &self.stored.journal }
    pub(crate) fn complete_daily_custody(&self)->Result<Option<std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>>,String>{
        self.saved.complete_daily_owner_v8().map(|joint|joint.receipt_custody()).transpose()
    }
    pub(crate) fn check_result_custody(&self)->Result<(),String>{
        #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.receipt-selection.result-custody");
        self.saved.check_result_custody()?;
        self.require_checked_saved(&self.saved)
    }
}

#[cfg(all(test, windows))]
pub(crate) mod fixture {
    use super::*;
    pub(crate) struct Input {
        pub(crate) source: tempfile::TempDir,
        pub(crate) destination: tempfile::TempDir,
        pub(crate) execution: ExecutionAdmission,
        pub(crate) saved: SavedDispatchPlan,
    }
    pub(crate) fn imported(row: Value, entry: Entry) -> Input {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("task_params.json"),
            serde_json::to_vec(&serde_json::json!({"dispatch":row})).unwrap()).unwrap();
        std::fs::write(source.path().join("unattended_settings.json"),
            serde_json::to_vec(&crate::care::defaults()).unwrap()).unwrap();
        let store = crate::settings::Store::new(destination.path().join("settings.protected"));
        let snapshot = store.import_folder(None, source.path()).unwrap();
        let execution = ExecutionAdmission::load(&store, snapshot.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3")).unwrap();
        let role = Role { rid:7,server_id:"ns_300".into(),
            name:"Dispatch execution fixture".into(),level:30 };
        let saved = match entry {
            Entry::CompleteDailyV8=>Err("This old fixture does not construct an original complete DAILY joint owner".into()),
            Entry::ManualDaily => Err("This old fixture does not construct a manual daily joint owner".into()),
            Entry::Manual => execution.saved_dispatch_manual("account","gjx",&role),
            Entry::Maintenance => execution.saved_dispatch_maintenance("account","gjx",&role),
            Entry::Daily => execution.saved_dispatch_daily("account","gjx",&role,
                &serde_json::json!({"finish":0,"progress":[{"value":0,"target":3}]})),
        }.unwrap();
        Input { source,destination,execution,saved }
    }
}
