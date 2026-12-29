//! Retain the initial recruit settings result; never recapture on task selection.
use super::ExecutionAdmission;
#[path="recruit_service_preflight180.rs"]
mod service180;
use crate::{
    accounts::AccountGuard,
    login::gateway::Role,
    recruit_domain::RecruitOptions,
    settings::recruit::{Admission, Original},
};

impl ExecutionAdmission {
    fn recruit_original(&self) -> Result<&Original, String> {
        let original = self.origin.recruit.as_ref().map_err(Clone::clone)?;
        if !original.matches_context(
            self.revision.as_deref(),
            self.reward.legacy_source.as_deref(),
        ) {
            return Err("Recruit settings belong to another original execution owner".into());
        }
        Ok(original)
    }

    pub(crate) fn recruit_options(&self) -> Result<RecruitOptions, String> {
        self.recheck_settings()?;
        let original = self.recruit_original()?;
        original.recheck_current()?;
        Ok(original.options().clone())
    }

    pub(crate) fn recruit_admission(
        &self,
        guard: &AccountGuard,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<Admission, String> {
        self.recheck_settings()?;
        let admission = self
            .recruit_original()?
            .bind(guard, account, channel, role)?;
        self.recheck_recruit_admission(&admission, guard)?;
        Ok(admission)
    }

    pub(crate) fn recheck_recruit_admission(
        &self,
        admission: &Admission,
        guard: &AccountGuard,
    ) -> Result<(), String> {
        self.check_recruit_result_owner(admission, guard)?;
        admission.recheck_current()
    }

    /// Original result attribution remains available after current files change.
    pub(crate) fn check_recruit_result_owner(
        &self,
        admission: &Admission,
        guard: &AccountGuard,
    ) -> Result<(), String> {
        if !admission.original_is(self.recruit_original()?) || !admission.account_is(guard) {
            return Err("Recruit result belongs to another original account/settings owner".into());
        }
        admission.check_result_custody()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{
        accounts::{Binding, NewAccount},
        login::Channel,
        settings::Store,
    };
    use serde_json::{json, Value};
    use std::{fs, path::PathBuf};

    struct Fixture {
        root: tempfile::TempDir,
        source: PathBuf,
        store: Store,
        revision: String,
        guard: AccountGuard,
        account: String,
        role: Role,
    }

    impl Fixture {
        fn new(row: Value) -> Self {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("legacy");
            fs::create_dir(&source).unwrap();
            fs::write(
                source.join("task_params.json"),
                serde_json::to_vec(&json!({"recruit":row})).unwrap(),
            )
            .unwrap();
            let store = Store::new(root.path().join("settings.protected"));
            let saved = store.import_folder(None, &source).unwrap();
            let role = Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Recruit Caller Fixture".into(),
                level: 50,
            };
            let account = "recruit-caller-fixture".to_owned();
            let accounts = crate::accounts::Store::new(root.path().join("accounts.protected"));
            let mut new = NewAccount::temporary(
                account.clone(),
                "synthetic-fixture-password".into(),
                Channel::Gjx,
            );
            new.binding = Some(Binding::from(&role));
            let snapshot = accounts.add(None, new).unwrap();
            let id = &snapshot.accounts[0].id;
            let guard = accounts
                .select_batch(snapshot.revision.as_deref(), std::slice::from_ref(id))
                .unwrap()
                .guard_for(id)
                .unwrap()
                .unwrap();
            Self {
                root,
                source,
                store,
                revision: saved.revision.unwrap(),
                guard,
                account,
                role,
            }
        }

        fn load(&self, revision: Option<&str>) -> ExecutionAdmission {
            ExecutionAdmission::load(
                &self.store,
                revision,
                &self.root.path().join("free-rewards-v1.sqlite3"),
            )
            .unwrap()
        }

        fn bind(&self, execution: &ExecutionAdmission) -> Result<Admission, String> {
            execution.recruit_admission(&self.guard, &self.account, "gjx", &self.role)
        }
    }

    #[test]
    fn recruit_caller_captures_once_and_clones_keep_the_original_owner() {
        let fixture = Fixture::new(json!({"high_times":0,"allow_gold":false}));
        let execution = fixture.load(Some(&fixture.revision));
        let clone = execution.clone();
        let second = fixture.load(Some(&fixture.revision));
        let bound = fixture.bind(&execution).unwrap();
        assert!(execution
            .recruit_original()
            .unwrap()
            .same(clone.recruit_original().unwrap()));
        assert!(!execution
            .recruit_original()
            .unwrap()
            .same(second.recruit_original().unwrap()));
        assert_eq!(
            execution.recruit_options().unwrap().original_values()["high_times"],
            0
        );
        clone
            .recheck_recruit_admission(&bound, &fixture.guard)
            .unwrap();
        assert!(second
            .recheck_recruit_admission(&bound, &fixture.guard)
            .is_err());
        clone
            .check_recruit_result_owner(&bound, &fixture.guard)
            .unwrap();
        assert!(second
            .check_recruit_result_owner(&bound, &fixture.guard)
            .is_err());
        assert!(!fixture.root.path().join("free-rewards-v1.sqlite3").exists());
    }

    #[test]
    fn recruit_caller_cached_capture_error_does_not_block_unrelated_tasks_or_recapture() {
        let fixture = Fixture::new(json!({"high_times":-1,"allow_gold":false}));
        let execution = fixture.load(Some(&fixture.revision));
        let original_error = execution.origin.recruit.as_ref().err().unwrap().clone();
        assert!(crate::tasks::ENABLED.contains(&"sign"));
        execution.select(&["sign".into()]).unwrap();
        assert_eq!(execution.recruit_options().unwrap_err(), original_error);
        assert!(fixture.bind(&execution).is_err());

        let source_before = fs::read(fixture.source.join("task_params.json")).unwrap();
        let saved = fixture
            .store
            .save_task(Some(&fixture.revision), "recruit", json!({"high_times":1}))
            .unwrap();
        assert_eq!(
            execution.origin.recruit.as_ref().err(),
            Some(&original_error)
        );
        assert!(execution.recruit_options().is_err());
        assert!(fixture.bind(&execution).is_err());
        let fresh = fixture.load(saved.revision.as_deref());
        assert_eq!(
            fresh.recruit_options().unwrap().normalized_values()["high_times"],
            1
        );
        fixture.bind(&fresh).unwrap();
        assert_eq!(
            fs::read(fixture.source.join("task_params.json")).unwrap(),
            source_before
        );
    }

    #[test]
    fn recruit_caller_current_edits_stop_work_but_keep_old_result_and_account_owner() {
        let fixture = Fixture::new(json!({"high_times":0,"allow_gold":false}));
        let execution = fixture.load(Some(&fixture.revision));
        let bound = fixture.bind(&execution).unwrap();
        let saved = fixture
            .store
            .save_task(Some(&fixture.revision), "recruit", json!({"high_times":1}))
            .unwrap();
        assert!(execution.recruit_options().is_err());
        assert!(execution
            .recheck_recruit_admission(&bound, &fixture.guard)
            .is_err());
        execution
            .check_recruit_result_owner(&bound, &fixture.guard)
            .unwrap();
        let fresh = fixture.load(saved.revision.as_deref());
        assert!(fresh
            .check_recruit_result_owner(&bound, &fixture.guard)
            .is_err());
        let replacement = fixture.bind(&fresh).unwrap();
        assert!(!bound.original_is(replacement.original()));
        assert!(!bound.same(&replacement));
        assert!(replacement.account_is(&fixture.guard));
        assert_eq!(bound.options().normalized_values()["high_times"], 0);
        assert_eq!(replacement.options().normalized_values()["high_times"], 1);
    }
}
