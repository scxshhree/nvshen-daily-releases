use super::*;
#[path="recruit_config_set223_tests.rs"]
mod config_set223;
use crate::{
    accounts::{Binding, NewAccount},
    login::Channel,
};
use serde_json::json;
use std::fs;

struct Fixture {
    root: tempfile::TempDir,
    source: PathBuf,
    store: Store,
    revision: String,
    accounts: crate::accounts::Store,
    account_path: PathBuf,
    account_snapshot: crate::accounts::Snapshot,
    guard: AccountGuard,
    role: Role,
}

impl Fixture {
    fn new(row: Option<Value>) -> Self {
        Self::with_care(row, None)
    }

    fn with_care(row: Option<Value>, care: Option<Value>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        let mut params = json!({"unrelated_task":{"retained":true}});
        if let Some(row) = row {
            params["recruit"] = row;
        }
        fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
        if let Some(care) = care {
            fs::write(
                source.join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
        }
        let store = Store::new(root.path().join("settings.protected"));
        let imported = store.import_folder(None, &source).unwrap();
        // Recruit must not inherit the unrelated stonedun import/receipt provenance requirement.
        let saved = store
            .update(imported.revision.as_deref(), |document| {
                document.stonedun_import = None;
                Ok(())
            })
            .unwrap();
        let account_directory = root.path().join("account-library");
        fs::create_dir(&account_directory).unwrap();
        let account_path = account_directory.join("accounts.protected");
        let accounts = crate::accounts::Store::new(account_path.clone());
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Recruit Fixture".into(),
            level: 50,
        };
        let mut new = NewAccount::temporary(
            "recruit-settings-fixture".into(),
            "synthetic-fixture-password".into(),
            Channel::Gjx,
        );
        new.binding = Some(Binding::from(&role));
        let account_snapshot = accounts.add(None, new).unwrap();
        let id = account_snapshot.accounts[0].id.clone();
        let guard = accounts
            .select_batch(
                account_snapshot.revision.as_deref(),
                std::slice::from_ref(&id),
            )
            .unwrap()
            .guard_for(&id)
            .unwrap()
            .unwrap();
        Self {
            root,
            source,
            store,
            revision: saved.revision.unwrap(),
            accounts,
            account_path,
            account_snapshot,
            guard,
            role,
        }
    }

    fn account(&self) -> &str {
        &self.account_snapshot.accounts[0].account
    }
    fn canonical(&self) -> PathBuf {
        self.source.canonicalize().unwrap()
    }
    fn load(&self) -> Result<Original> {
        Original::capture_at_load(&self.store, Some(&self.revision), Some(&self.canonical()))
    }
    fn load_revision(&self, revision: Option<&str>) -> Result<Original> {
        Original::capture_at_load(&self.store, revision, Some(&self.canonical()))
    }
    fn bind(&self, original: &Original) -> Result<Admission> {
        original.bind(&self.guard, self.account(), "gjx", &self.role)
    }
    fn fresh_guard(&self) -> AccountGuard {
        let id = self.account_snapshot.accounts[0].id.clone();
        self.accounts
            .select_batch(
                self.account_snapshot.revision.as_deref(),
                std::slice::from_ref(&id),
            )
            .unwrap()
            .guard_for(&id)
            .unwrap()
            .unwrap()
    }
}

fn tree(path: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(path: &Path, base: &Path, output: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                output.insert(path.strip_prefix(base).unwrap().into(), Vec::new());
                visit(&path, base, output);
            } else {
                output.insert(
                    path.strip_prefix(base).unwrap().into(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut output = BTreeMap::new();
    visit(path, path, &mut output);
    output
}

fn rewrite_protected(store: &Store, plain: &Value) {
    let protected = credentials::protect(&serde_json::to_vec(plain).unwrap()).unwrap();
    fs::write(&store.path, protected).unwrap();
}

fn equal_byte_replace(path: &Path) -> PathBuf {
    let bytes = fs::read(path).unwrap();
    let old = path.with_extension("retained-original");
    fs::rename(path, &old).unwrap();
    fs::write(path, &bytes).unwrap();
    assert_eq!(fs::read(path).unwrap(), bytes);
    old
}

#[test]
fn recruit_settings_keeps_raw_hidden_false_zero_and_normalized_defaults() {
    let row = json!({"high_times":0,"normal_times":0,"friend_times":0,
        "allow_gold":false,"dry_run":false,"future":{"nested":[0,false,"kept"]}});
    let fixture = Fixture::new(Some(row.clone()));
    let before = tree(fixture.root.path());
    let original = fixture.load().unwrap();
    assert_eq!(original.raw_protected_row(), Some(&row));
    assert_eq!(original.raw_imported_row(), Some(&row));
    assert_eq!(original.row_source(), RowSource::ImportedExact);
    assert_eq!(original.options().original_values(), row);
    assert_eq!(original.options().normalized_values(), row);
    let admission = fixture.bind(&original).unwrap();
    assert_eq!(
        admission.identity(),
        crate::spending::identity(fixture.account(), "gjx", 7, "ns_300",).unwrap()
    );
    assert_eq!(admission.options(), original.options());
    assert!(fixture.store.snapshot().unwrap().params["recruit"]
        .get("future")
        .is_none());
    admission.recheck_current().unwrap();
    admission.check_result_custody().unwrap();
    assert_eq!(tree(fixture.root.path()), before);
}

#[test]
fn recruit_settings_distinguishes_missing_original_row_from_importer_defaults() {
    let fixture = Fixture::new(None);
    let original = fixture.load().unwrap();
    let defaults = json!({"high_times":1,"normal_times":2,"friend_times":0,
        "allow_gold":false,"dry_run":false});
    assert_eq!(original.row_source(), RowSource::ImportedWithoutRow);
    assert_eq!(original.raw_imported_row(), None);
    assert_eq!(original.raw_protected_row(), Some(&defaults));
    assert_eq!(original.options().original_values(), defaults);
    fixture.bind(&original).unwrap().recheck_current().unwrap();

    let saved = fixture
        .store
        .update(Some(&fixture.revision), |document| {
            document.params.remove("recruit");
            document.params.insert(
                "fx_recruit".into(),
                json!({"high_times":10,"allow_gold":true}),
            );
            Ok(())
        })
        .unwrap();
    assert_eq!(saved.params["recruit"], defaults);
    let missing = fixture.load_revision(saved.revision.as_deref()).unwrap();
    assert_eq!(missing.raw_protected_row(), None);
    assert_eq!(missing.raw_imported_row(), None);
    assert_eq!(missing.row_source(), RowSource::ImportedWithoutRow);
    assert_eq!(missing.options().original_values(), json!({}));
    assert_eq!(missing.options().normalized_values(), defaults);
}

#[test]
fn recruit_settings_empty_original_row_is_not_confused_with_absence() {
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    assert_eq!(original.raw_protected_row(), Some(&json!({})));
    assert_eq!(original.raw_imported_row(), Some(&json!({})));
    assert_eq!(original.row_source(), RowSource::ImportedExact);
    assert_eq!(original.options().original_values(), json!({}));
    assert_eq!(original.options().normalized_values()["high_times"], 1);
    assert_eq!(original.options().normalized_values()["normal_times"], 2);
}

#[test]
fn recruit_settings_saved_gui_override_is_new_protected_intent_not_old_source_permission() {
    let row = json!({"high_times":0,"normal_times":2,"allow_gold":false,"hidden":"kept"});
    let fixture = Fixture::new(Some(row.clone()));
    let old = fixture.load().unwrap();
    let old_admission = fixture.bind(&old).unwrap();
    let source_before = tree(&fixture.source);
    let saved = fixture
        .store
        .save_task(
            Some(&fixture.revision),
            "recruit",
            json!({"high_times":1,"normal_times":0,"allow_gold":true}),
        )
        .unwrap();
    assert!(old.recheck_current().is_err());
    old_admission.check_result_custody().unwrap();
    let current = fixture.load_revision(saved.revision.as_deref()).unwrap();
    assert_eq!(current.row_source(), RowSource::ProtectedOverride);
    assert_eq!(current.raw_imported_row(), Some(&row));
    assert_eq!(current.raw_protected_row().unwrap()["hidden"], "kept");
    assert_eq!(current.options().normalized_values()["allow_gold"], true);
    assert!(!current.same(&old));
    assert!(old_admission.original_is(&old));
    assert!(!old_admission.original_is(&current));
    fixture.bind(&current).unwrap().recheck_current().unwrap();
    assert_eq!(tree(&fixture.source), source_before);
}

#[test]
fn recruit_settings_import_without_row_preserves_preexisting_saved_row_exactly() {
    let fixture = Fixture::new(Some(json!({"high_times":0,"allow_gold":false})));
    let saved = fixture
        .store
        .save_task(
            Some(&fixture.revision),
            "recruit",
            json!({"high_times":3,"allow_gold":true}),
        )
        .unwrap();
    let another = fixture.root.path().join("another-source");
    fs::create_dir(&another).unwrap();
    fs::write(another.join("task_params.json"), b"{}").unwrap();
    let imported = fixture
        .store
        .import_folder(saved.revision.as_deref(), &another)
        .unwrap();
    let original = Original::capture_at_load(
        &fixture.store,
        imported.revision.as_deref(),
        Some(&another.canonicalize().unwrap()),
    )
    .unwrap();
    assert_eq!(original.row_source(), RowSource::ImportedWithoutRow);
    assert_eq!(original.raw_imported_row(), None);
    assert_eq!(original.raw_protected_row().unwrap()["high_times"], 3);
    assert_eq!(original.raw_protected_row().unwrap()["allow_gold"], true);
}

#[test]
fn recruit_settings_clones_share_owner_but_recapture_rebind_and_reselection_do_not() {
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    let other = fixture.load().unwrap();
    assert!(original.same(&original.clone()));
    assert!(!original.same(&other));
    assert!(original.matches_context(Some(&fixture.revision), Some(&fixture.canonical())));
    assert!(!original.matches_context(None, Some(&fixture.canonical())));
    assert!(!original.matches_context(Some(&fixture.revision), None));
    let admission = fixture.bind(&original).unwrap();
    assert!(admission.same(&admission.clone()));
    assert!(!admission.same(&fixture.bind(&original).unwrap()));
    assert!(!admission.same(&fixture.bind(&other).unwrap()));
    assert!(admission.original_is(&original));
    assert!(admission.account_is(&fixture.guard));
    assert!(!admission.account_is(&fixture.fresh_guard()));
    assert!(admission.original().same(&original));
    let selected_custody = fixture
        .guard
        .recruit_source_custody(fixture.account(), "gjx", &fixture.role)
        .unwrap();
    assert!(admission.0.account_custody.same(&selected_custody));
    let separately_selected = fixture
        .fresh_guard()
        .recruit_source_custody(fixture.account(), "gjx", &fixture.role)
        .unwrap();
    assert!(!admission.0.account_custody.same(&separately_selected));
}

#[test]
fn recruit_settings_wrong_account_channel_role_and_revision_are_rejected() {
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    assert!(original
        .bind(&fixture.guard, "another-account", "gjx", &fixture.role)
        .is_err());
    assert!(original
        .bind(&fixture.guard, fixture.account(), "h365", &fixture.role)
        .is_err());
    for role in [
        Role {
            rid: 8,
            ..fixture.role.clone()
        },
        Role {
            server_id: "ns_301".into(),
            ..fixture.role.clone()
        },
        Role {
            name: "Another Name".into(),
            ..fixture.role.clone()
        },
    ] {
        assert!(original
            .bind(&fixture.guard, fixture.account(), "gjx", &role)
            .is_err());
    }
    assert!(fixture.load_revision(Some("wrong-revision")).is_err());
    assert!(Original::capture_at_load(&fixture.store, Some(&fixture.revision), None).is_err());
}

#[test]
fn recruit_settings_malformed_options_are_not_coerced_from_the_public_projection() {
    for row in [
        json!([]),
        json!(false),
        json!(null),
        json!({"high_times":-1}),
        json!({"normal_times":11}),
        json!({"friend_times":1.0}),
        json!({"allow_gold":1}),
        json!({"dry_run":"false"}),
    ] {
        let fixture = Fixture::new(Some(row));
        let before = tree(fixture.root.path());
        assert!(fixture.load().is_err());
        assert_eq!(tree(fixture.root.path()), before);
    }
}

#[test]
fn recruit_settings_malformed_protected_and_duplicate_source_json_are_rejected_without_repair() {
    for bytes in [
        b"not-json".as_slice(),
        b"[]".as_slice(),
        br#"{"recruit":{"high_times":1,"high_times":2}}"#.as_slice(),
    ] {
        let fixture = Fixture::new(Some(json!({})));
        fs::write(fixture.source.join("task_params.json"), bytes).unwrap();
        let before = tree(fixture.root.path());
        assert!(fixture.load().is_err());
        assert_eq!(tree(fixture.root.path()), before);
    }
    let fixture = Fixture::new(Some(json!({})));
    let plain = serde_json::to_value(fixture.load().unwrap().0.document.clone()).unwrap();
    let mut invalid = plain;
    invalid["params"]["recruit"] = json!({"normal_times":false});
    rewrite_protected(&fixture.store, &invalid);
    let raw = fs::read(&fixture.store.path).unwrap();
    let revision = digest(&raw);
    assert!(fixture.load_revision(Some(&revision)).is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(), raw);
}

#[test]
fn recruit_settings_all_captured_config_edits_deletions_and_new_files_stop_new_work() {
    for fault in ["edit", "delete", "appear"] {
        let fixture = Fixture::new(Some(json!({"allow_gold":true})));
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        match fault {
            "edit" => fs::write(fixture.source.join("task_params.json"), b"{}").unwrap(),
            "delete" => fs::remove_file(fixture.source.join("task_params.json")).unwrap(),
            "appear" => fs::write(fixture.source.join("gui_state.json"), b"{}").unwrap(),
            _ => unreachable!(),
        }
        let after_external_edit = tree(fixture.root.path());
        assert!(original.recheck_current().is_err(), "{fault}");
        assert!(admission.recheck_current().is_err(), "{fault}");
        original.check_result_custody().unwrap();
        admission.check_result_custody().unwrap();
        assert_eq!(tree(fixture.root.path()), after_external_edit);
    }
}

#[test]
fn recruit_settings_protected_or_account_bytes_drift_keeps_only_historical_custody() {
    for fault in [
        "settings-edit",
        "settings-delete",
        "account-edit",
        "account-delete",
    ] {
        let fixture = Fixture::new(Some(json!({})));
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        match fault {
            "settings-edit" => fs::write(&fixture.store.path, b"externally-edited").unwrap(),
            "settings-delete" => fs::remove_file(&fixture.store.path).unwrap(),
            "account-edit" => fs::write(&fixture.account_path, b"externally-edited").unwrap(),
            "account-delete" => fs::remove_file(&fixture.account_path).unwrap(),
            _ => unreachable!(),
        }
        let after_external_edit = tree(fixture.root.path());
        assert!(admission.recheck_current().is_err(), "{fault}");
        admission.check_result_custody().unwrap();
        assert_eq!(tree(fixture.root.path()), after_external_edit);
    }
}

#[test]
fn recruit_settings_equal_byte_file_replacements_do_not_rebaseline_original_evidence() {
    for fault in ["protected", "source", "account"] {
        let fixture = Fixture::new(Some(json!({})));
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        let path = match fault {
            "protected" => fixture.store.path.clone(),
            "source" => fixture.source.join("task_params.json"),
            "account" => fixture.account_path.clone(),
            _ => unreachable!(),
        };
        let retained = equal_byte_replace(&path);
        let after_replacement = tree(fixture.root.path());
        assert!(admission.recheck_current().is_err(), "{fault}");
        admission.check_result_custody().unwrap();
        assert!(retained.is_file());
        assert_eq!(tree(fixture.root.path()), after_replacement);
    }
}

#[test]
fn recruit_settings_absent_native_settings_remain_absent_until_an_external_file_appears() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("never-written.protected"));
    let before = tree(root.path());
    let original = Original::capture_at_load(&store, None, None).unwrap();
    assert_eq!(original.revision(), None);
    assert_eq!(original.source(), None);
    assert_eq!(original.row_source(), RowSource::ProtectedOnly);
    original.recheck_current().unwrap();
    assert_eq!(tree(root.path()), before);
    fs::write(&store.path, b"new-external-file").unwrap();
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();
    assert_eq!(fs::read(&store.path).unwrap(), b"new-external-file");
}

#[test]
fn recruit_settings_publication_marker_stops_new_work_without_clearing_marker_or_old_custody() {
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    let admission = fixture.bind(&original).unwrap();
    let path = fixture
        .store
        .path
        .with_file_name("settings.protected.publication-pending.json");
    fs::write(&path, b"malformed-pending-publication").unwrap();
    let after_external_edit = tree(fixture.root.path());
    assert!(fixture.load().is_err());
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
    assert_eq!(tree(fixture.root.path()), after_external_edit);
}

#[test]
fn recruit_settings_mismatching_archive_is_rejected_even_if_public_options_match() {
    let fixture = Fixture::new(Some(json!({"high_times":1})));
    let saved = fixture
        .store
        .update(Some(&fixture.revision), |document| {
            document.archive.get_mut("task_params.json").unwrap()["recruit"]["high_times"] =
                json!(2);
            Ok(())
        })
        .unwrap();
    let before = tree(fixture.root.path());
    assert!(fixture.load_revision(saved.revision.as_deref()).is_err());
    assert_eq!(tree(fixture.root.path()), before);
}

#[test]
fn recruit_settings_original_role_policy_does_not_inherit_global_budget_or_live_edits() {
    let fixture = Fixture::new(Some(json!({"allow_gold":true})));
    let identity = crate::spending::identity(fixture.account(), "gjx", 7, "ns_300").unwrap();
    let saved = fixture
        .store
        .update(Some(&fixture.revision), |document| {
            document.care["spending"]["categories"]["other"] = json!(999);
            let mut role = crate::care::defaults();
            role.as_object_mut().unwrap().remove("roles");
            role["spending"]["day_limit"] = json!(100);
            role["spending"]["categories"]["other"] = json!(0);
            document.care["roles"][&identity] = role;
            Ok(())
        })
        .unwrap();
    let original = fixture.load_revision(saved.revision.as_deref()).unwrap();
    let admission = fixture.bind(&original).unwrap();
    assert_eq!(admission.options().normalized_values()["allow_gold"], true);
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        100
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().categories["other"],
        0
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::NoCareFile
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().raw_spending(),
        None
    );
    let changed = fixture
        .store
        .update(saved.revision.as_deref(), |document| {
            document.care["roles"][&identity]["spending"]["categories"]["other"] = json!(999);
            Ok(())
        })
        .unwrap();
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
    assert_eq!(
        admission.captured_policy_preference().unwrap().categories["other"],
        0
    );
    let fresh = fixture.load_revision(changed.revision.as_deref()).unwrap();
    assert_eq!(
        fixture
            .bind(&fresh)
            .unwrap()
            .captured_policy_preference()
            .unwrap()
            .categories["other"],
        999
    );
    assert!(!admission.original_is(&fresh));
}

#[test]
fn recruit_settings_missing_explicit_role_policy_is_not_replaced_with_public_defaults() {
    let fixture = Fixture::new(Some(json!({"allow_gold":true})));
    let initial = fixture.load().unwrap();
    let initial_admission = fixture.bind(&initial).unwrap();
    assert_eq!(
        initial_admission
            .captured_policy_preference()
            .unwrap()
            .day_limit,
        3000
    );
    assert_eq!(
        initial_admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::NoCareFile
    );
    assert_eq!(
        initial_admission
            .raw_imported_policy()
            .unwrap()
            .raw_spending(),
        None
    );
    let identity = crate::spending::identity(fixture.account(), "gjx", 7, "ns_300").unwrap();
    let saved = fixture
        .store
        .update(Some(&fixture.revision), |document| {
            let mut role = crate::care::defaults();
            role.as_object_mut().unwrap().remove("roles");
            role.as_object_mut().unwrap().remove("spending");
            document.care["roles"][&identity] = role;
            Ok(())
        })
        .unwrap();
    assert!(saved.care["roles"][&identity]["spending"].is_object());
    let original = fixture.load_revision(saved.revision.as_deref()).unwrap();
    let admission = fixture.bind(&original).unwrap();
    admission.recheck_current().unwrap();
    // This private-update case has no imported care file. Normalized preference is not raw authority.
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        3000
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::NoCareFile
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().raw_spending(),
        None
    );
}

#[test]
fn recruit_settings_bounds_and_every_absent_source_config_are_real_checks() {
    for name in CONFIGS
        .into_iter()
        .filter(|name| *name != "task_params.json")
    {
        let fixture = Fixture::new(Some(json!({})));
        let original = fixture.load().unwrap();
        fs::write(fixture.source.join(name), b"{}").unwrap();
        assert!(original.recheck_current().is_err(), "{name}");
        original.check_result_custody().unwrap();
    }
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    fs::write(
        fixture.source.join("task_params.json"),
        vec![b' '; MAX_BYTES + 1],
    )
    .unwrap();
    let after_external_edit = tree(fixture.root.path());
    assert!(fixture.load().is_err());
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();
    assert_eq!(tree(fixture.root.path()), after_external_edit);
}

#[test]
fn recruit_settings_duplicate_keys_in_a_matching_protected_revision_are_rejected() {
    let fixture = Fixture::new(Some(json!({})));
    let raw = fs::read(&fixture.store.path).unwrap();
    let plain = credentials::unprotect(std::str::from_utf8(&raw).unwrap()).unwrap();
    let text = std::str::from_utf8(&plain).unwrap();
    let duplicate = format!("{{\"schema\":1,{}", &text[1..]);
    let protected = credentials::protect(duplicate.as_bytes()).unwrap();
    fs::write(&fixture.store.path, protected).unwrap();
    let raw = fs::read(&fixture.store.path).unwrap();
    let revision = digest(&raw);
    let before = tree(fixture.root.path());
    assert!(fixture.load_revision(Some(&revision)).is_err());
    assert_eq!(tree(fixture.root.path()), before);
}

#[test]
fn recruit_settings_duplicate_source_keys_are_rejected_even_with_a_matching_parsed_archive() {
    let fixture = Fixture::new(Some(json!({})));
    let raw = br#"{"recruit":{"high_times":1,"high_times":2}}"#;
    fs::write(fixture.source.join("task_params.json"), raw).unwrap();
    let collapsed: Value = serde_json::from_slice(raw).unwrap();
    let saved = fixture
        .store
        .update(Some(&fixture.revision), |document| {
            document
                .archive
                .insert("task_params.json".into(), collapsed.clone());
            document
                .params
                .insert("recruit".into(), collapsed["recruit"].clone());
            Ok(())
        })
        .unwrap();
    assert_eq!(saved.params["recruit"]["high_times"], 2);
    let before = tree(fixture.root.path());
    assert!(fixture.load_revision(saved.revision.as_deref()).is_err());
    assert_eq!(tree(fixture.root.path()), before);
}

#[test]
fn recruit_settings_real_save_task_repairs_invalid_historical_count_and_boolean_without_rewriting_source(
) {
    for (key, invalid_value, repair) in [
        ("high_times", json!(-1), json!(1)),
        ("normal_times", json!(11), json!(2)),
        ("allow_gold", json!("false"), json!(false)),
    ] {
        let row = json!({"high_times":1,"normal_times":2,"friend_times":0,
            "allow_gold":false,"dry_run":false,"hidden":{"raw":true}});
        let mut invalid_row = row.clone();
        invalid_row[key] = invalid_value;
        let fixture = Fixture::new(Some(invalid_row.clone()));
        assert!(fixture.load().is_err(), "{key}");
        let source_before = tree(&fixture.source);
        let archive_before = crate::settings::decode(Some(&fs::read(&fixture.store.path).unwrap()))
            .unwrap()
            .archive;
        let saved = fixture
            .store
            .save_task(Some(&fixture.revision), "recruit", json!({(key):repair}))
            .unwrap();
        let original = fixture.load_revision(saved.revision.as_deref()).unwrap();
        assert_eq!(original.row_source(), RowSource::ProtectedOverride);
        assert_eq!(original.raw_imported_row(), Some(&invalid_row));
        assert_eq!(original.raw_protected_row(), Some(&row));
        assert_eq!(original.options().normalized_values(), row);
        assert_eq!(original.0.document.archive, archive_before);
        fixture.bind(&original).unwrap().recheck_current().unwrap();
        assert_eq!(tree(&fixture.source), source_before);
    }
}

fn fixture_identity() -> String {
    crate::spending::identity("recruit-settings-fixture", "gjx", 7, "ns_300").unwrap()
}

fn raw_role(mut profile: Value) -> Value {
    profile.as_object_mut().unwrap().remove("roles");
    profile
}

#[test]
fn recruit_settings_real_import_absent_care_keeps_raw_absence_and_normalized_preference_separate() {
    let fixture = Fixture::with_care(Some(json!({"allow_gold":true})), None);
    let original = fixture.load().unwrap();
    let admission = fixture.bind(&original).unwrap();
    assert_eq!(
        admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::NoCareFile
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().raw_spending(),
        None
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        crate::spending::Policy::default().day_limit
    );
    assert_eq!(admission.options().normalized_values()["allow_gold"], true);
}

#[test]
fn recruit_settings_real_import_missing_global_spending_is_raw_missing_not_explicit_default() {
    let mut care = crate::care::defaults();
    care.as_object_mut().unwrap().remove("spending");
    let fixture = Fixture::with_care(Some(json!({})), Some(care.clone()));
    let original = fixture.load().unwrap();
    assert_eq!(
        original.0.document.archive["unattended_settings.json"],
        care
    );
    let admission = fixture.bind(&original).unwrap();
    assert_eq!(
        admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::Global
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().raw_spending(),
        None
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        3000
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().categories["quickbattle"],
        50
    );
}

#[test]
fn recruit_settings_real_import_role_without_spending_never_falls_back_to_raw_global_policy() {
    let mut care = crate::care::defaults();
    care["spending"]["day_limit"] = json!(9999);
    care["spending"]["categories"]["other"] = json!(999);
    let mut role = raw_role(crate::care::defaults());
    role.as_object_mut().unwrap().remove("spending");
    care["roles"][fixture_identity()] = role;
    let fixture = Fixture::with_care(Some(json!({"allow_gold":true})), Some(care.clone()));
    let admission = fixture.bind(&fixture.load().unwrap()).unwrap();
    assert_eq!(
        admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::Role
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().raw_spending(),
        None
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        3000
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().categories["other"],
        0
    );
    assert_eq!(
        admission.original().0.document.archive["unattended_settings.json"],
        care
    );
}

#[test]
fn recruit_settings_real_import_omitted_legacy_categories_stay_absent_in_raw_policy() {
    for selected_role in [false, true] {
        let mut care = crate::care::defaults();
        let mut policy = serde_json::to_value(crate::spending::Policy::default()).unwrap();
        policy["categories"]
            .as_object_mut()
            .unwrap()
            .remove("stargod");
        policy["categories"]
            .as_object_mut()
            .unwrap()
            .remove("quickbattle");
        if selected_role {
            let mut role = raw_role(crate::care::defaults());
            role["spending"] = policy.clone();
            care["roles"][fixture_identity()] = role;
        } else {
            care["spending"] = policy.clone();
        }
        let fixture = Fixture::with_care(Some(json!({})), Some(care));
        let admission = fixture.bind(&fixture.load().unwrap()).unwrap();
        let raw = admission.raw_imported_policy().unwrap();
        assert_eq!(
            raw.scope(),
            if selected_role {
                ImportedPolicyScope::Role
            } else {
                ImportedPolicyScope::Global
            }
        );
        assert_eq!(raw.raw_spending(), Some(&policy));
        assert_eq!(
            raw.raw_spending().unwrap()["categories"].get("stargod"),
            None
        );
        assert_eq!(
            raw.raw_spending().unwrap()["categories"].get("quickbattle"),
            None
        );
        assert_eq!(
            admission.captured_policy_preference().unwrap().categories["stargod"],
            700
        );
        assert_eq!(
            admission.captured_policy_preference().unwrap().categories["quickbattle"],
            50
        );
    }
}

#[test]
fn recruit_settings_real_import_explicit_role_zero_stays_zero_in_raw_and_preference() {
    let mut care = crate::care::defaults();
    care["spending"]["categories"]["quickbattle"] = json!(50);
    let mut role = raw_role(crate::care::defaults());
    role["spending"]["day_limit"] = json!(0);
    role["spending"]["categories"]["quickbattle"] = json!(0);
    care["roles"][fixture_identity()] = role.clone();
    let fixture = Fixture::with_care(Some(json!({"allow_gold":true})), Some(care));
    let admission = fixture.bind(&fixture.load().unwrap()).unwrap();
    let raw = admission.raw_imported_policy().unwrap();
    assert_eq!(raw.scope(), ImportedPolicyScope::Role);
    assert_eq!(raw.raw_spending(), role.get("spending"));
    assert_eq!(raw.raw_spending().unwrap()["day_limit"], 0);
    assert_eq!(raw.raw_spending().unwrap()["categories"]["quickbattle"], 0);
    assert_eq!(admission.captured_policy_preference().unwrap().day_limit, 0);
    assert_eq!(
        admission.captured_policy_preference().unwrap().categories["quickbattle"],
        0
    );
}

#[test]
fn recruit_settings_real_save_care_changes_fresh_preference_not_raw_import_or_old_owner() {
    let mut care = crate::care::defaults();
    let mut role = raw_role(crate::care::defaults());
    role.as_object_mut().unwrap().remove("spending");
    care["roles"][fixture_identity()] = role;
    let fixture = Fixture::with_care(Some(json!({"allow_gold":true})), Some(care.clone()));
    let old = fixture.load().unwrap();
    let old_admission = fixture.bind(&old).unwrap();
    let source_before = tree(&fixture.source);
    let archive_before = old.0.document.archive.clone();
    let mut desired = crate::care::defaults();
    desired["spending"]["day_limit"] = json!(440);
    desired["spending"]["categories"]["other"] = json!(440);
    let identity = fixture_identity();
    let saved = fixture
        .store
        .save_care(Some(&fixture.revision), Some(&identity), desired)
        .unwrap();
    assert!(old_admission.recheck_current().is_err());
    old_admission.check_result_custody().unwrap();
    assert_eq!(
        old_admission
            .captured_policy_preference()
            .unwrap()
            .day_limit,
        3000
    );
    let fresh = fixture.load_revision(saved.revision.as_deref()).unwrap();
    let admission = fixture.bind(&fresh).unwrap();
    assert_eq!(
        admission.captured_policy_preference().unwrap().day_limit,
        440
    );
    assert_eq!(
        admission.captured_policy_preference().unwrap().categories["other"],
        440
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().scope(),
        ImportedPolicyScope::Role
    );
    assert_eq!(
        admission.raw_imported_policy().unwrap().raw_spending(),
        None
    );
    assert_eq!(fresh.0.document.archive, archive_before);
    assert_eq!(tree(&fixture.source), source_before);
    assert!(old_admission.original_is(&old));
    assert!(!old_admission.original_is(&fresh));
}

#[test]
fn recruit_settings_retained_account_selection_rejects_equal_bytes_before_bind_without_rebaseline()
{
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    let source = fixture
        .guard
        .recruit_source_custody(fixture.account(), "gjx", &fixture.role)
        .unwrap();
    let retained = equal_byte_replace(&fixture.account_path);
    let after_replacement = tree(fixture.root.path());
    original.recheck_current().unwrap();
    fixture
        .guard
        .require_original(fixture.account(), "gjx", &fixture.role)
        .unwrap();
    source.check_result_custody().unwrap();
    assert!(source.check_current().is_err());
    assert!(fixture.bind(&original).is_err());
    assert!(fixture
        .guard
        .recruit_source_custody(fixture.account(), "gjx", &fixture.role)
        .is_err());
    assert!(retained.is_file());
    assert_eq!(tree(fixture.root.path()), after_replacement);
}

#[test]
fn recruit_settings_retained_account_directory_replacement_before_bind_keeps_only_old_result_custody(
) {
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    let old_admission = fixture.bind(&original).unwrap();
    let directory = fixture.account_path.parent().unwrap();
    let old_directory = fixture.root.path().join("retained-account-directory");
    let bytes = fs::read(&fixture.account_path).unwrap();
    let held_child = fixture.root.path().join("held-original-account.json");
    fs::rename(&fixture.account_path, &held_child).unwrap();
    fs::rename(directory, &old_directory).unwrap();
    fs::rename(&held_child, old_directory.join("accounts.protected")).unwrap();
    fs::create_dir(directory).unwrap();
    fs::write(&fixture.account_path, &bytes).unwrap();
    assert_eq!(fs::read(&fixture.account_path).unwrap(), bytes);
    let after_replacement = tree(fixture.root.path());
    original.recheck_current().unwrap();
    assert!(fixture.bind(&original).is_err());
    assert!(old_admission.recheck_current().is_err());
    old_admission.check_result_custody().unwrap();
    assert!(old_admission.original_is(&original));
    assert!(old_directory.join("accounts.protected").is_file());
    assert_eq!(tree(fixture.root.path()), after_replacement);
}

#[test]
fn recruit_settings_account_directory_replaced_before_first_bind_cannot_create_a_new_baseline() {
    let fixture = Fixture::new(Some(json!({})));
    let original = fixture.load().unwrap();
    let custody = fixture
        .guard
        .recruit_source_custody(fixture.account(), "gjx", &fixture.role)
        .unwrap();
    let directory = fixture.account_path.parent().unwrap();
    let retained = fixture.root.path().join("original-selection-directory");
    let bytes = fs::read(&fixture.account_path).unwrap();
    let held_child = fixture.root.path().join("held-original-account.json");
    fs::rename(&fixture.account_path, &held_child).unwrap();
    fs::rename(directory, &retained).unwrap();
    fs::rename(&held_child, retained.join("accounts.protected")).unwrap();
    fs::create_dir(directory).unwrap();
    fs::write(&fixture.account_path, &bytes).unwrap();
    let after_replacement = tree(fixture.root.path());
    original.recheck_current().unwrap();
    custody.check_result_custody().unwrap();
    assert!(custody.check_current().is_err());
    assert!(fixture.bind(&original).is_err());
    fixture
        .guard
        .require_original(fixture.account(), "gjx", &fixture.role)
        .unwrap();
    assert_eq!(
        fs::read(retained.join("accounts.protected")).unwrap(),
        bytes
    );
    assert_eq!(fs::read(&fixture.account_path).unwrap(), bytes);
    assert_eq!(tree(fixture.root.path()), after_replacement);
}
