#![cfg(windows)]
use super::*;

struct Fixture {
    source: tempfile::TempDir,
    _output: tempfile::TempDir,
    store: Store,
    saved: Snapshot,
}

fn identity() -> String {
    crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
}

fn row() -> Value {
    json!({"times":5,"stop_on_empty":true,"buy_50":true})
}

impl Fixture {
    fn new(params: Value, care: Option<Value>) -> Self {
        let source = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
        if let Some(care) = care {
            fs::write(
                source.path().join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
        }
        let store = Store::new(output.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        Self {
            source,
            _output: output,
            store,
            saved,
        }
    }

    fn original(&self) -> Result<Original> {
        self.original_at(&self.saved)
    }

    fn original_at(&self, saved: &Snapshot) -> Result<Original> {
        Original::capture(
            &self.store,
            saved.revision.as_deref(),
            Some(&self.source.path().canonicalize().unwrap()),
        )
    }
}

#[test]
fn original_zero_false_hidden_dry_and_opaque_values_are_not_gui_defaults() {
    for patch in [
        json!({"times":0}),
        json!({"buy_50":false}),
        json!({"dry_run":true}),
    ] {
        let mut saved_row = row();
        saved_row
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        saved_row["stop_on_empty"] = json!(false);
        saved_row["opaque"] = json!({"future":17});
        let fixture = Fixture::new(json!({"fastcombat":saved_row}), None);
        let protected = fs::read(&fixture.store.path).unwrap();
        let original = fixture.original().unwrap();
        assert!(!original.options().stop_on_empty);
        assert_eq!(original.row, Some(saved_row));
        assert!(original.policy(&identity()).unwrap().is_none());
        original.recheck().unwrap();
        assert_eq!(fs::read(&fixture.store.path).unwrap(), protected);
    }
}

#[test]
fn missing_current_row_keeps_parse_defaults_without_inventing_paid_authority() {
    let fixture = Fixture::new(json!({"sign":{}}), Some(care::defaults()));
    let saved = fixture
        .store
        .update(fixture.saved.revision.as_deref(), |document| {
            document.params.remove("fastcombat");
            Ok(())
        })
        .unwrap();
    let original = fixture.original_at(&saved).unwrap();
    assert_eq!(original.options().times, 5);
    assert!(original.options().stop_on_empty && original.options().buy_50);
    assert!(!original.options().dry);
    assert!(original.row.is_none());
    assert!(original.policy(&identity()).is_err());
    assert!(!fixture
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
}

#[test]
fn present_protected_row_does_not_require_an_old_imported_task_row() {
    let fixture = Fixture::new(json!({"sign":{}}), Some(care::defaults()));
    let original = fixture.original().unwrap();
    assert!(original.row.as_ref().unwrap().is_object());
    assert!(original
        .original_params
        .as_ref()
        .unwrap()
        .get("fastcombat")
        .is_none());
    assert!(original.policy(&identity()).unwrap().is_some());
}

#[test]
fn malformed_unselected_row_is_a_deferred_error_not_a_rewritten_setting() {
    for bad in [
        Value::Null,
        json!([]),
        json!({"times":true}),
        json!({"buy_50":1}),
        json!({"stop_on_empty":"false"}),
        json!({"dry_run":null}),
    ] {
        let fixture = Fixture::new(json!({"fastcombat":bad}), None);
        let before = fs::read(&fixture.store.path).unwrap();
        assert!(fixture
            .store
            .execution_admission(fixture.saved.revision.as_deref())
            .is_ok());
        assert!(fixture.original().is_err());
        assert_eq!(fs::read(&fixture.store.path).unwrap(), before);
    }
}

#[test]
fn paid_policy_uses_explicit_global_or_complete_role_profile_including_zero() {
    let mut global = care::defaults();
    global["spending"]["day_limit"] = json!(812);
    global["spending"]["reserve"] = json!(77);
    let mut role = care::defaults();
    role.as_object_mut().unwrap().remove("roles");
    role["spending"]["day_limit"] = json!(123);
    role["spending"]["categories"]["quickbattle"] = json!(0);
    global["roles"][identity().as_str()] = role;
    let fixture = Fixture::new(json!({"fastcombat":row()}), Some(global));
    let original = fixture.original().unwrap();
    let selected = original.policy(&identity()).unwrap().unwrap();
    assert_eq!(selected.day_limit, 123);
    assert_eq!(selected.categories["quickbattle"], 0);
    let other = crate::spending::identity("other", "gjx", 8, "ns_300").unwrap();
    let selected = original.policy(&other).unwrap().unwrap();
    assert_eq!((selected.day_limit, selected.reserve), (812, 77));
    assert!(original.policy("not-a-bound-role").is_err());
}

#[test]
fn missing_original_policy_or_category_never_uses_imported_care_defaults() {
    let mut no_global = care::defaults();
    no_global.as_object_mut().unwrap().remove("spending");
    let mut no_category = care::defaults();
    no_category["spending"]["categories"]
        .as_object_mut()
        .unwrap()
        .remove("quickbattle");
    let mut no_role = care::defaults();
    let mut profile = care::defaults();
    profile.as_object_mut().unwrap().remove("roles");
    profile.as_object_mut().unwrap().remove("spending");
    no_role["roles"][identity().as_str()] = profile;
    for original_care in [None, Some(no_global), Some(no_category), Some(no_role)] {
        let fixture = Fixture::new(json!({"fastcombat":row()}), original_care);
        assert!(fixture.saved.care["spending"].is_object());
        assert!(fixture.original().unwrap().policy(&identity()).is_err());
    }
}

#[test]
fn fresh_gui_saved_parameters_execute_without_rewriting_original_migration_evidence() {
    let mut imported = row();
    imported["dry_run"] = json!(false);
    imported["opaque"] = json!({"future":17});
    let fixture = Fixture::new(json!({"fastcombat":imported}), Some(care::defaults()));
    let before = fixture.original().unwrap();
    let original_params = fs::read(fixture.source.path().join("task_params.json")).unwrap();
    let original_care = fs::read(fixture.source.path().join("unattended_settings.json")).unwrap();
    let saved = fixture
        .store
        .save_task(
            fixture.saved.revision.as_deref(),
            "fastcombat",
            json!({"times":4,"stop_on_empty":false}),
        )
        .unwrap();
    assert!(before.recheck().is_err());
    assert!(before.policy(&identity()).is_err());
    let current = fixture.original_at(&saved).unwrap();
    assert_eq!(current.options().times, 4);
    assert!(!current.options().stop_on_empty);
    assert!(current.options().buy_50 && !current.options().dry);
    assert_eq!(
        current.row.as_ref().unwrap()["opaque"],
        json!({"future":17})
    );
    assert_eq!(
        current.original_params.as_ref().unwrap()["fastcombat"]["times"],
        5
    );
    assert!(current.policy(&identity()).unwrap().is_some());
    current.recheck().unwrap();
    assert_eq!(
        fs::read(fixture.source.path().join("task_params.json")).unwrap(),
        original_params
    );
    assert_eq!(
        fs::read(fixture.source.path().join("unattended_settings.json")).unwrap(),
        original_care
    );
}

#[test]
fn fresh_saved_zero_false_and_buy_fifty_toggles_replace_stale_admissions() {
    let fixture = Fixture::new(json!({"fastcombat":row()}), Some(care::defaults()));
    let mut revision = fixture.saved.revision.clone();
    let mut admission = fixture.original().unwrap();
    for (patch, times, stop_on_empty, buy_50) in [
        (
            json!({"buy_50":false,"stop_on_empty":false}),
            5,
            false,
            false,
        ),
        (json!({"times":0,"buy_50":true}), 0, false, true),
        (json!({"times":4}), 4, false, true),
        (json!({"buy_50":false}), 4, false, false),
        (json!({"buy_50":true,"stop_on_empty":true}), 4, true, true),
    ] {
        let saved = fixture
            .store
            .save_task(revision.as_deref(), "fastcombat", patch)
            .unwrap();
        assert!(admission.recheck().is_err());
        assert!(admission.policy(&identity()).is_err());
        admission = fixture.original_at(&saved).unwrap();
        assert_eq!(admission.options().times, times);
        assert_eq!(admission.options().stop_on_empty, stop_on_empty);
        assert_eq!(admission.options().buy_50, buy_50);
        assert_eq!(
            admission.policy(&identity()).unwrap().is_some(),
            times > 0 && buy_50
        );
        admission.recheck().unwrap();
        revision = saved.revision;
    }
}

#[test]
fn normal_gui_save_preserves_hidden_dry_and_opaque_saved_fields() {
    let mut imported = row();
    imported["dry_run"] = json!(true);
    imported["opaque"] = json!({"future":17});
    let fixture = Fixture::new(json!({"fastcombat":imported}), Some(care::defaults()));
    let before = fixture.original().unwrap();
    let saved = fixture
        .store
        .save_task(
            fixture.saved.revision.as_deref(),
            "fastcombat",
            json!({"times":4,"stop_on_empty":false,"buy_50":true}),
        )
        .unwrap();
    assert!(before.recheck().is_err());
    let current = fixture.original_at(&saved).unwrap();
    assert_eq!(current.options().times, 4);
    assert!(current.options().dry);
    assert!(!current.options().stop_on_empty && current.options().buy_50);
    assert_eq!(
        current.row.as_ref().unwrap()["opaque"],
        json!({"future":17})
    );
    assert!(current.policy(&identity()).unwrap().is_none());
}

#[test]
fn policy_refuses_spending_policy_or_archive_disagreement_after_new_capture() {
    for fault in ["care", "archive-missing", "archive-changed"] {
        let fixture = Fixture::new(json!({"fastcombat":row()}), Some(care::defaults()));
        let saved = fixture
            .store
            .update(fixture.saved.revision.as_deref(), |document| {
                match fault {
                    "care" => document.care["spending"]["reserve"] = json!(101),
                    "archive-missing" => {
                        document.archive.remove("task_params.json");
                    }
                    _ => {
                        document.archive.get_mut("task_params.json").unwrap()["fastcombat"]
                            ["times"] = json!(4);
                    }
                }
                Ok(())
            })
            .unwrap();
        let original = Original::capture(
            &fixture.store,
            saved.revision.as_deref(),
            Some(&fixture.source.path().canonicalize().unwrap()),
        );
        match original {
            Ok(original) => assert!(original.policy(&identity()).is_err(), "{fault}"),
            Err(_) => assert_ne!(fault, "care"),
        }
    }
}

#[test]
fn source_byte_revision_and_source_path_changes_invalidate_captured_admission() {
    for fault in ["params", "care", "settings", "source"] {
        let fixture = Fixture::new(json!({"fastcombat":row()}), Some(care::defaults()));
        let original = fixture.original().unwrap();
        match fault {
            "params" | "care" => {
                let name = if fault == "params" {
                    "task_params.json"
                } else {
                    "unattended_settings.json"
                };
                let path = fixture.source.path().join(name);
                let mut bytes = fs::read(&path).unwrap();
                bytes.push(b' ');
                fs::write(path, bytes).unwrap();
            }
            "settings" => {
                fixture
                    .store
                    .save_task(
                        fixture.saved.revision.as_deref(),
                        "fastcombat",
                        json!({"times":0,"buy_50":false}),
                    )
                    .unwrap();
            }
            _ => {
                let other = tempfile::tempdir().unwrap();
                assert!(Original::capture(
                    &fixture.store,
                    fixture.saved.revision.as_deref(),
                    Some(&other.path().canonicalize().unwrap())
                )
                .is_err());
                continue;
            }
        }
        assert!(original.recheck().is_err(), "{fault}");
        assert!(original.policy(&identity()).is_err(), "{fault}");
    }
}
