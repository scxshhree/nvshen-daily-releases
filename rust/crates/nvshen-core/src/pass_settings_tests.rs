#![cfg(windows)]
use super::*;

struct Fixture {
    source: tempfile::TempDir,
    output: tempfile::TempDir,
    store: Store,
    saved: Snapshot,
}

fn identity() -> String {
    crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
}

fn row() -> Value {
    json!({
        "claim":true,
        "meme_only":false,
        "unlock_profitable":true,
        "allow_meme_resources":true,
        "max_unlock_cost":200,
        "dry_run":false
    })
}

fn original_care() -> Value {
    let mut care = care::defaults();
    care["spending"]["day_limit"] = json!(812);
    care["spending"]["reserve"] = json!(77);
    care
}

#[test]
fn battlepass_local_workspace_never_recreates_or_adopts_a_replaced_lock() {
    use crate::legacy_admission::battlepass::{Entry, Mode, PassGuard};
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings-v1.protected"));
    let initial = store.create_local_workspace(None).unwrap();
    let saved = store.save_task(initial.revision.as_deref(), "battlepass", row()).unwrap();
    let source = store.local_workspace_path().unwrap();
    let original = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
    PassGuard::acquire_settings(&original, &identity(), 7, "ns_300", Mode::Preview, Entry::Canonical)
        .unwrap().check().unwrap();
    let lock = source.join("unattended.lock");
    fs::rename(&lock, source.join("retired.lock")).unwrap();
    for mode in [Mode::Preview, Mode::Execute] {
        assert!(PassGuard::acquire_settings(&original, &identity(), 7, "ns_300", mode, Entry::Canonical).is_err());
    }
    assert!(!lock.exists());
    fs::File::create(&lock).unwrap();
    assert!(Original::capture(&store, saved.revision.as_deref(), Some(&source)).is_err());
    assert!(!source.join("pass_unlock_receipts").exists());
    assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[test]
fn battlepass_local_workspace_only_direct_save_grants_activation() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings-v1.protected"));
    let workspace = store.create_local_workspace(None).unwrap();
    let source = store.local_workspace_path().unwrap();
    let options = json!({"unlock_profitable":true,"max_unlock_cost":200});
    let inspect = |saved: &Snapshot, switch, allowed| {
        let captured = Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        assert_eq!(captured.activation_policy(&identity()).unwrap().is_some(), allowed);
        assert_eq!(saved.params["battlepass"]["unlock_profitable"], switch);
    };
    inspect(&workspace, false, false);

    let saved = store.save_task(workspace.revision.as_deref(), "battlepass", options.clone()).unwrap();
    inspect(&saved, true, false);
    let saved = store.save_care(saved.revision.as_deref(), None, original_care()).unwrap();
    inspect(&saved, true, true);
    let preset = store.save_preset(saved.revision.as_deref(), "Paid fixture".into()).unwrap();
    let key = preset.presets.iter().find(|(_, row)| row.name == "Paid fixture").unwrap().0.clone();
    let reset = store.reset_task_parameter_defaults(preset.revision.as_deref()).unwrap().settings;
    inspect(&reset, false, false);

    let applied = store.apply_preset(reset.revision.as_deref(), &key).unwrap();
    inspect(&applied, false, false);
    let restored = store.save_task(applied.revision.as_deref(), "battlepass", options).unwrap();
    inspect(&restored, true, true);
    let cap_only = store.save_task(restored.revision.as_deref(), "battlepass", json!({"max_unlock_cost":199})).unwrap();
    inspect(&cap_only, false, false);
}

impl Fixture {
    fn new(params: Option<Value>, care: Option<Value>) -> Self {
        let source = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        for (name, value) in [
            ("task_params.json", params),
            ("unattended_settings.json", care),
        ] {
            if let Some(value) = value {
                fs::write(
                    source.path().join(name),
                    serde_json::to_vec(&value).unwrap(),
                )
                .unwrap();
            }
        }
        fs::write(source.path().join("daily_presets.json"), b"{}").unwrap();
        let store = Store::new(output.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        Self {
            source,
            output,
            store,
            saved,
        }
    }

    fn explicit() -> Self {
        Self::new(Some(json!({"battlepass":row()})), Some(original_care()))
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

    fn source_bytes(&self) -> BTreeMap<String, Option<Vec<u8>>> {
        [
            "task_params.json",
            "unattended_settings.json",
            "daily_presets.json",
        ]
        .into_iter()
        .map(|name| {
            let bytes = match fs::read(self.source.path().join(name)) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => panic!("fixture source read failed: {error}"),
            };
            (name.into(), bytes)
        })
        .collect()
    }

    fn assert_read_only(&self, sources: &BTreeMap<String, Option<Vec<u8>>>, protected: &[u8]) {
        assert_eq!(&self.source_bytes(), sources);
        assert_eq!(fs::read(&self.store.path).unwrap(), protected);
        for folder in [self.source.path(), self.output.path()] {
            assert!(!folder.join("diamond_spending.sqlite3").exists());
            assert!(!folder.join("pass_unlock_receipts").exists());
        }
    }
}

fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    let result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/j"])
        .arg(link)
        .arg(target)
        .creation_flags(0x08000000)
        .output()
        .unwrap();
    assert!(result.status.success(), "temporary junction setup failed");
}

#[test]
fn absent_store_keeps_runtime_defaults_without_saving_editor_purchase_defaults() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("settings.protected"));
    let original = Original::capture(&store, None, None).unwrap();
    assert_eq!(original.options(), &Options::parse(None).unwrap());
    assert!(!original.options().unlock_profitable);
    assert!(!original.options().allow_meme_resources);
    assert!(original.row.is_none());
    assert!(original.source().is_none());
    assert_eq!(original.evidence()["row"], Value::Null);
    assert!(original.activation_policy(&identity()).unwrap().is_none());
    original.recheck().unwrap();
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn protected_missing_row_is_not_the_visible_default_expanded_purchase_row() {
    let fixture = Fixture::new(Some(json!({})), None);
    let saved = fixture
        .store
        .update(fixture.saved.revision.as_deref(), |document| {
            document.params.remove("battlepass");
            Ok(())
        })
        .unwrap();
    assert_eq!(saved.params["battlepass"]["unlock_profitable"], true);
    assert_eq!(saved.params["battlepass"]["allow_meme_resources"], true);
    let original = fixture.original_at(&saved).unwrap();
    assert!(original.row.is_none());
    assert_eq!(original.options(), &Options::parse(None).unwrap());
    assert!(original.activation_policy(&identity()).unwrap().is_none());
}

#[test]
fn raw_absent_and_explicit_false_purchase_flags_do_not_acquire_gui_defaults() {
    for raw in [
        json!({}),
        json!({"unlock_profitable":false}),
        json!({"allow_meme_resources":false}),
        json!({"unlock_profitable":false,"allow_meme_resources":false}),
    ] {
        let fixture = Fixture::new(Some(json!({"battlepass":raw})), None);
        let source = fixture.source_bytes();
        let protected = fs::read(&fixture.store.path).unwrap();
        let original = fixture.original().unwrap();
        assert_eq!(original.row, Some(raw.clone()));
        assert!(!original.options().unlock_profitable);
        assert!(!original.options().allow_meme_resources);
        assert_eq!(original.options().max_unlock_cost, 200);
        assert_eq!(original.options().max_claim, 50);
        assert!(original.options().claim);
        assert!(!original.options().preview());
        assert!(original.activation_policy(&identity()).unwrap().is_none());
        original.recheck().unwrap();
        fixture.assert_read_only(&source, &protected);
    }
}

#[test]
fn exact_raw_false_zero_hidden_max_claim_and_query_scope_are_retained() {
    let raw = json!({
        "claim":false,
        "meme_only":true,
        "unlock_profitable":false,
        "allow_meme_resources":false,
        "max_unlock_cost":0,
        "dry_run":false,
        "max_claim":0
    });
    let fixture = Fixture::new(Some(json!({"battlepass":raw})), None);
    let original = fixture.original().unwrap();
    assert_eq!(original.row, Some(raw.clone()));
    assert_eq!(option_values(original.options()), raw);
    assert_eq!(original.options().queries(), &[29620]);
    assert!(original.options().preview());
    assert!(original.activation_policy(&identity()).unwrap().is_none());
}

#[test]
fn every_preview_or_disabled_activation_mode_yields_no_spending_policy() {
    for patch in [
        json!({"claim":false}),
        json!({"dry_run":true}),
        json!({"max_claim":0}),
        json!({"max_unlock_cost":0}),
        json!({"unlock_profitable":false}),
    ] {
        let mut raw = row();
        raw.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let fixture = Fixture::new(Some(json!({"battlepass":raw})), None);
        let original = fixture.original().unwrap();
        assert_eq!(original.row, Some(raw));
        original.recheck().unwrap();
        assert!(original.activation_policy(&identity()).unwrap().is_none());
    }
}

#[test]
fn meme_resource_permission_alone_is_not_outer_runtime_activation_permission() {
    for raw in [
        json!({"allow_meme_resources":true}),
        json!({"unlock_profitable":false,"allow_meme_resources":true,"meme_only":true}),
    ] {
        let fixture = Fixture::new(Some(json!({"battlepass":raw})), Some(original_care()));
        let original = fixture.original().unwrap();
        assert!(original.options().allow_meme_resources);
        assert!(!original.options().unlock_profitable);
        assert!(!original.options().preview());
        assert!(original.activation_policy(&identity()).unwrap().is_none());
    }
}

#[test]
fn malformed_raw_rows_switches_and_limits_refuse_without_rewrite() {
    let mut invalid = vec![
        Value::Null,
        json!(false),
        json!([]),
        json!("bad"),
    ];
    for name in [
        "claim",
        "meme_only",
        "unlock_profitable",
        "allow_meme_resources",
        "dry_run",
    ] {
        for value in [Value::Null, json!(0), json!(1), json!("false"), json!({})] {
            let mut raw = row();
            raw[name] = value;
            invalid.push(raw);
        }
    }
    for (name, values) in [
        (
            "max_unlock_cost",
            vec![
                Value::Null,
                json!(true),
                json!(-1),
                json!(10001),
                json!(1.5),
            ],
        ),
        (
            "max_claim",
            vec![Value::Null, json!(false), json!(-1), json!(51), json!("0")],
        ),
    ] {
        for value in values {
            let mut raw = row();
            raw[name] = value;
            invalid.push(raw);
        }
    }
    for raw in invalid {
        let fixture = Fixture::new(Some(json!({"battlepass":raw})), None);
        let sources = fixture.source_bytes();
        let protected = fs::read(&fixture.store.path).unwrap();
        assert!(fixture.original().is_err(), "{raw}");
        fixture.assert_read_only(&sources, &protected);
    }
}

#[test]
fn paid_boundary_selects_explicit_role_override_or_root_including_zero_limits() {
    let mut care = original_care();
    let mut profile = care.clone();
    profile.as_object_mut().unwrap().remove("roles");
    profile["spending"]["day_limit"] = json!(123);
    profile["spending"]["categories"]["pass"] = json!(0);
    let role_policy = profile["spending"].clone();
    let root_policy = care["spending"].clone();
    care["roles"][identity().as_str()] = profile;
    let fixture = Fixture::new(Some(json!({"battlepass":row()})), Some(care));
    let sources = fixture.source_bytes();
    let protected = fs::read(&fixture.store.path).unwrap();
    let original = fixture.original().unwrap();
    let policy = original.activation_policy(&identity()).unwrap().unwrap();
    assert_eq!(serde_json::to_value(policy).unwrap(), role_policy);
    let other = crate::spending::identity("other", "gjx", 8, "ns_300").unwrap();
    let policy = original.activation_policy(&other).unwrap().unwrap();
    assert_eq!(serde_json::to_value(policy).unwrap(), root_policy);
    for bad in ["not-a-role".to_string(), "A".repeat(64), "a".repeat(63)] {
        assert!(original.activation_policy(&bad).is_err());
    }
    fixture.assert_read_only(&sources, &protected);
}

#[test]
fn missing_original_selected_policy_never_uses_normalized_saved_care_defaults() {
    let mut no_root = original_care();
    no_root.as_object_mut().unwrap().remove("spending");
    let mut no_category = original_care();
    no_category["spending"]["categories"]
        .as_object_mut()
        .unwrap()
        .remove("quickbattle");
    let mut no_role = original_care();
    let mut profile = original_care();
    profile.as_object_mut().unwrap().remove("roles");
    profile.as_object_mut().unwrap().remove("spending");
    no_role["roles"][identity().as_str()] = profile;
    for original_care in [None, Some(no_root), Some(no_category), Some(no_role)] {
        let fixture = Fixture::new(Some(json!({"battlepass":row()})), original_care);
        assert!(fixture.saved.care["spending"].is_object());
        let original = fixture.original().unwrap();
        original.recheck().unwrap();
        assert!(original.activation_policy(&identity()).is_err());
    }
    let mut missing_pass = original_care();
    missing_pass["spending"]["categories"]
        .as_object_mut()
        .unwrap()
        .remove("pass");
    assert!(explicit_policy(&missing_pass, &identity()).is_err());
}

#[test]
fn earned_only_read_admission_does_not_require_activation_spending_policy() {
    for unlock in [false, true] {
        let mut raw = row();
        raw["unlock_profitable"] = json!(unlock);
        let fixture = Fixture::new(Some(json!({"battlepass":raw})), None);
        let sources = fixture.source_bytes();
        let protected = fs::read(&fixture.store.path).unwrap();
        let original = fixture.original().unwrap();
        assert!(original.options().claim);
        assert!(!original.options().preview());
        original.recheck().unwrap();
        assert_eq!(
            original.source(),
            Some(fixture.source.path().canonicalize().unwrap().as_path())
        );
        if unlock {
            assert!(original.activation_policy(&identity()).is_err());
        } else {
            assert!(original.activation_policy(&identity()).unwrap().is_none());
        }
        fixture.assert_read_only(&sources, &protected);
    }
}

#[test]
fn fresh_gui_saves_replace_stale_capture_without_matching_old_archived_row() {
    let mut old = row();
    old["unlock_profitable"] = json!(false);
    let fixture = Fixture::new(Some(json!({"battlepass":old})), Some(original_care()));
    let before = fixture.original().unwrap();
    let sources = fixture.source_bytes();
    let saved = fixture
        .store
        .save_task(
            fixture.saved.revision.as_deref(),
            "battlepass",
            json!({"unlock_profitable":true,"max_unlock_cost":150,"meme_only":true}),
        )
        .unwrap();
    assert!(before.recheck().is_err());
    assert!(before.activation_policy(&identity()).is_err());
    assert!(fixture.original().is_err());
    let current = fixture.original_at(&saved).unwrap();
    assert!(current.options().unlock_profitable);
    assert_eq!(current.options().max_unlock_cost, 150);
    assert_eq!(current.options().queries(), &[29620]);
    assert_eq!(
        current.original_params.as_ref().unwrap()["battlepass"]["unlock_profitable"],
        false
    );
    assert!(current.activation_policy(&identity()).unwrap().is_some());
    current.recheck().unwrap();
    assert_eq!(fixture.source_bytes(), sources);
}

#[test]
fn fresh_gui_toggle_sequence_and_hidden_max_claim_preserve_exact_saved_intent() {
    let mut raw = row();
    raw["max_claim"] = json!(7);
    let fixture = Fixture::new(Some(json!({"battlepass":raw})), Some(original_care()));
    let sources = fixture.source_bytes();
    let mut revision = fixture.saved.revision.clone();
    let mut previous = fixture.original().unwrap();
    for (patch, enabled) in [
        (
            json!({"unlock_profitable":false,"allow_meme_resources":true}),
            false,
        ),
        (json!({"unlock_profitable":true,"max_unlock_cost":0}), false),
        (json!({"max_unlock_cost":200,"claim":false}), false),
        (json!({"claim":true,"dry_run":true}), false),
        (json!({"dry_run":false,"allow_meme_resources":false}), true),
    ] {
        let saved = fixture
            .store
            .save_task(revision.as_deref(), "battlepass", patch)
            .unwrap();
        assert!(previous.recheck().is_err());
        assert!(previous.activation_policy(&identity()).is_err());
        previous = fixture.original_at(&saved).unwrap();
        assert_eq!(previous.options().max_claim, 7);
        assert_eq!(previous.row.as_ref().unwrap()["max_claim"], 7);
        assert_eq!(
            previous.activation_policy(&identity()).unwrap().is_some(),
            enabled
        );
        revision = saved.revision;
    }
    assert_eq!(fixture.source_bytes(), sources);
}

#[test]
fn source_byte_content_and_deletion_drift_invalidates_captured_admission() {
    for name in ["task_params.json", "unattended_settings.json"] {
        for fault in ["bytes", "content", "missing"] {
            let fixture = Fixture::explicit();
            let original = fixture.original().unwrap();
            let protected = fs::read(&fixture.store.path).unwrap();
            let path = fixture.source.path().join(name);
            match fault {
                "bytes" => {
                    let mut bytes = fs::read(&path).unwrap();
                    bytes.push(b' ');
                    fs::write(&path, bytes).unwrap();
                }
                "content" => fs::write(&path, b"{}").unwrap(),
                _ => fs::remove_file(&path).unwrap(),
            }
            assert!(original.recheck().is_err(), "{name}/{fault}");
            assert!(
                original.activation_policy(&identity()).is_err(),
                "{name}/{fault}"
            );
            if fault != "bytes" {
                assert!(fixture.original().is_err(), "{name}/{fault}");
            }
            assert_eq!(fs::read(&fixture.store.path).unwrap(), protected);
        }
    }
}

#[test]
fn missing_or_changed_original_archive_refuses_a_new_capture() {
    for name in ["task_params.json", "unattended_settings.json"] {
        for missing in [false, true] {
            let fixture = Fixture::explicit();
            let sources = fixture.source_bytes();
            let saved = fixture
                .store
                .update(fixture.saved.revision.as_deref(), |document| {
                    if missing {
                        document.archive.remove(name);
                    } else {
                        document.archive.insert(name.into(), json!({}));
                    }
                    Ok(())
                })
                .unwrap();
            assert!(fixture.original_at(&saved).is_err(), "{name}/{missing}");
            assert_eq!(fixture.source_bytes(), sources);
        }
    }
}

#[test]
fn saved_policy_disagreement_refuses_only_paid_boundary_after_fresh_capture() {
    for fault in ["reserve", "day", "category", "missing"] {
        let fixture = Fixture::explicit();
        let old = fixture.original().unwrap();
        let saved = fixture
            .store
            .update(fixture.saved.revision.as_deref(), |document| {
                match fault {
                    "reserve" => document.care["spending"]["reserve"] = json!(78),
                    "day" => document.care["spending"]["day_limit"] = json!(813),
                    "category" => document.care["spending"]["categories"]["pass"] = json!(0),
                    _ => {
                        document.care.as_object_mut().unwrap().remove("spending");
                    }
                }
                Ok(())
            })
            .unwrap();
        assert!(old.recheck().is_err());
        let current = fixture.original_at(&saved).unwrap();
        current.recheck().unwrap();
        assert!(current.options().claim);
        assert!(current.activation_policy(&identity()).is_err(), "{fault}");
    }
}

#[test]
fn role_policy_changes_or_removal_do_not_fall_back_to_unmatched_root_policy() {
    for remove in [false, true] {
        let mut care = original_care();
        let mut profile = care.clone();
        profile.as_object_mut().unwrap().remove("roles");
        profile["spending"]["reserve"] = json!(22);
        care["roles"][identity().as_str()] = profile;
        let fixture = Fixture::new(Some(json!({"battlepass":row()})), Some(care));
        let old = fixture.original().unwrap();
        assert_eq!(
            old.activation_policy(&identity()).unwrap().unwrap().reserve,
            22
        );
        let saved = fixture
            .store
            .update(fixture.saved.revision.as_deref(), |document| {
                if remove {
                    document.care["roles"]
                        .as_object_mut()
                        .unwrap()
                        .remove(&identity());
                } else {
                    document.care["roles"][identity().as_str()]["spending"]["reserve"] = json!(23);
                }
                Ok(())
            })
            .unwrap();
        assert!(old.recheck().is_err());
        assert!(fixture
            .original_at(&saved)
            .unwrap()
            .activation_policy(&identity())
            .is_err());
    }
}

#[test]
fn full_saved_caretaker_and_archive_changes_invalidate_an_old_capture() {
    for fault in ["caretaker", "unselected-role", "archive"] {
        let fixture = Fixture::explicit();
        let original = fixture.original().unwrap();
        fixture
            .store
            .update(fixture.saved.revision.as_deref(), |document| {
                match fault {
                    "caretaker" => document.care["concurrency"] = json!(11),
                    "unselected-role" => {
                        let mut profile = original_care();
                        profile.as_object_mut().unwrap().remove("roles");
                        document.care["roles"]["b".repeat(64)] = profile;
                    }
                    _ => {
                        document
                            .archive
                            .insert("daily_presets.json".into(), json!({"other":{}}));
                    }
                }
                Ok(())
            })
            .unwrap();
        assert!(original.recheck().is_err(), "{fault}");
        assert!(original.activation_policy(&identity()).is_err(), "{fault}");
    }
}

#[test]
fn source_identity_mismatch_and_later_rebinding_refuse_stale_capture() {
    let fixture = Fixture::explicit();
    let other = Fixture::explicit();
    let original = fixture.original().unwrap();
    assert!(Original::capture(&fixture.store, fixture.saved.revision.as_deref(), None).is_err());
    assert!(Original::capture(
        &fixture.store,
        fixture.saved.revision.as_deref(),
        Some(&other.source.path().canonicalize().unwrap()),
    )
    .is_err());
    let saved = fixture
        .store
        .import_folder(fixture.saved.revision.as_deref(), other.source.path())
        .unwrap();
    assert!(original.recheck().is_err());
    assert!(Original::capture(
        &fixture.store,
        saved.revision.as_deref(),
        Some(&other.source.path().canonicalize().unwrap()),
    )
    .is_ok());
}

#[test]
fn malformed_oversized_and_nonfile_original_sources_refuse_without_store_changes() {
    for fault in ["bad-json", "nonobject", "oversized", "directory"] {
        let fixture = Fixture::explicit();
        let protected = fs::read(&fixture.store.path).unwrap();
        let path = fixture.source.path().join("task_params.json");
        match fault {
            "bad-json" => fs::write(&path, b"{").unwrap(),
            "nonobject" => fs::write(&path, b"[]").unwrap(),
            "oversized" => fs::write(&path, vec![b' '; MAX_BYTES + 1]).unwrap(),
            _ => {
                fs::remove_file(&path).unwrap();
                fs::create_dir(&path).unwrap();
            }
        }
        assert!(fixture.original().is_err(), "{fault}");
        assert_eq!(fs::read(&fixture.store.path).unwrap(), protected);
    }
}

#[test]
fn source_root_and_ancestor_redirects_are_refused_with_matching_claimed_identity() {
    for nested in [false, true] {
        let fixture = Fixture::explicit();
        let aliases = tempfile::tempdir().unwrap();
        let alias = aliases.path().join("source-alias");
        let claimed = if nested {
            let child = fixture.source.path().join("child");
            fs::create_dir(&child).unwrap();
            for name in ["task_params.json", "unattended_settings.json"] {
                fs::copy(fixture.source.path().join(name), child.join(name)).unwrap();
            }
            junction(&alias, fixture.source.path());
            alias.join("child")
        } else {
            junction(&alias, fixture.source.path());
            alias.clone()
        };
        let saved = fixture
            .store
            .update(fixture.saved.revision.as_deref(), |document| {
                document.legacy_source = Some(claimed.clone());
                Ok(())
            })
            .unwrap();
        let sources = fixture.source_bytes();
        let protected = fs::read(&fixture.store.path).unwrap();
        assert!(
            Original::capture(&fixture.store, saved.revision.as_deref(), Some(&claimed)).is_err()
        );
        fixture.assert_read_only(&sources, &protected);
        fs::remove_dir(&alias).unwrap();
    }
}

#[test]
fn protected_store_parent_redirect_is_refused_without_touching_real_store() {
    let fixture = Fixture::explicit();
    let aliases = tempfile::tempdir().unwrap();
    let alias = aliases.path().join("store-alias");
    junction(&alias, fixture.output.path());
    let redirected = Store::new(alias.join("settings.protected"));
    let sources = fixture.source_bytes();
    let protected = fs::read(&fixture.store.path).unwrap();
    assert!(Original::capture(
        &redirected,
        fixture.saved.revision.as_deref(),
        Some(&fixture.source.path().canonicalize().unwrap()),
    )
    .is_err());
    fixture.assert_read_only(&sources, &protected);
    fs::remove_dir(&alias).unwrap();
}

#[test]
fn source_file_redirect_after_capture_invalidates_admission() {
    let fixture = Fixture::explicit();
    let original = fixture.original().unwrap();
    let target = tempfile::tempdir().unwrap();
    let path = fixture.source.path().join("task_params.json");
    let protected = fs::read(&fixture.store.path).unwrap();
    fs::remove_file(&path).unwrap();
    junction(&path, target.path());
    assert!(original.recheck().is_err());
    assert!(original.activation_policy(&identity()).is_err());
    assert!(fixture.original().is_err());
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
    assert_eq!(fs::read(&fixture.store.path).unwrap(), protected);
    fs::remove_dir(&path).unwrap();
}

#[test]
fn protected_defaults_without_original_source_do_not_grant_paid_policy() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("settings.protected"));
    let saved = store.save_task(None, "battlepass", row()).unwrap();
    let protected = fs::read(&store.path).unwrap();
    let original = Original::capture(&store, saved.revision.as_deref(), None).unwrap();
    assert!(original.options().unlock_profitable);
    original.recheck().unwrap();
    assert!(original.activation_policy(&identity()).is_err());
    assert_eq!(fs::read(&store.path).unwrap(), protected);
    assert!(!folder.path().join("diamond_spending.sqlite3").exists());
}

#[test]
fn exact_audit_value_keeps_raw_row_all_options_and_complete_source_hashes() {
    let mut raw = row();
    raw["max_claim"] = json!(17);
    raw["meme_only"] = json!(true);
    let fixture = Fixture::new(Some(json!({"battlepass":raw})), Some(original_care()));
    let sources = fixture.source_bytes();
    let protected = fs::read(&fixture.store.path).unwrap();
    let original = fixture.original().unwrap();
    let evidence = original.evidence();
    assert_eq!(evidence["row"], raw);
    assert_eq!(evidence["options"], raw);
    assert_eq!(evidence["revision"], json!(fixture.saved.revision));
    assert_eq!(evidence["sourceHashes"].as_object().unwrap().len(), 2);
    for name in ["task_params.json", "unattended_settings.json"] {
        assert_eq!(
            evidence["sourceHashes"][name],
            digest(sources[name].as_ref().unwrap())
        );
    }
    assert_eq!(original.evidence(), original.clone().evidence());
    fixture.assert_read_only(&sources, &protected);
}

#[test]
fn original_extension_fields_survive_capture_activation_policy_and_historical_replay(){
    let mut raw=row();raw["max_claim"]=json!(17);raw["future"]=json!({"false":false,"zero":0,"empty":[],"opaque":{"unlock":true}});
    let f=Fixture::new(Some(json!({"battlepass":raw})),Some(original_care()));let source=f.source_bytes();let protected=fs::read(&f.store.path).unwrap();
    let original=f.original().unwrap();assert_eq!(original.row.as_ref(),Some(&raw));assert_eq!(original.evidence()["row"],raw);assert_eq!(original.options().max_claim,17);
    let policy=original.activation_policy(&identity()).unwrap().unwrap();assert_eq!(policy.day_limit,812);assert_eq!(policy.reserve,77);
    assert_eq!(Options::replay_original_settings(&original.evidence()).unwrap(),*original.options());original.recheck().unwrap();f.assert_read_only(&source,&protected);
    let mut changed=raw;changed["future"]["zero"]=json!(1);fs::write(f.source.path().join("task_params.json"),serde_json::to_vec(&json!({"battlepass":changed})).unwrap()).unwrap();assert!(original.recheck().is_err());
}
#[test]
fn unknown_original_metadata_never_creates_activation_permission_or_changes_known_type_checks(){
    let raw=json!({"future":{"unlock_profitable":true,"allow_meme_resources":true},"max_claim":0,"claim":false,"dry_run":false});
    let f=Fixture::new(Some(json!({"battlepass":raw})),None);let original=f.original().unwrap();assert_eq!(original.evidence()["row"],raw);assert!(!original.options().unlock_profitable&&!original.options().allow_meme_resources);assert_eq!(original.options().max_claim,0);assert!(original.activation_policy(&identity()).unwrap().is_none());
    for key in ["claim","dry_run","meme_only","unlock_profitable","allow_meme_resources"]{let f=Fixture::new(Some(json!({"battlepass":{key:0,"future":[]}})),None);assert!(f.original().is_err());}
}
