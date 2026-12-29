use super::*;
use crate::{
    accounts::{Binding, EditAccount, NewAccount},
    login::Channel,
};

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

fn receipt() -> Value {
    json!({"schema":1,"role":[7,"ns_300"],"pending":null,"confirmed":[]})
}

fn role_path(source: &Path) -> PathBuf {
    source.join(files::ROOT).join(format!(
        "{}.json", crate::legacy_admission::stonedun::receipt_key(7, "ns_300").unwrap()
    ))
}

fn write_receipt(source: &Path, value: &Value) -> PathBuf {
    let path = role_path(source);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    path
}

impl Fixture {
    fn new(row: Value, receipt_mode: &str) -> Self {
        Self::with_caretaker(row,receipt_mode,None,false)
    }

    fn with_caretaker(
        row: Value,
        receipt_mode: &str,
        caretaker: Option<Value>,
        caretaker_lock: bool,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&json!({"stonedun":row})).unwrap(),
        ).unwrap();
        match receipt_mode {
            "empty-root" => fs::create_dir(source.join(files::ROOT)).unwrap(),
            "clear" | "pending" | "lock" => {
                let mut value = receipt();
                if receipt_mode == "pending" {
                    value["pending"] = json!({
                        "day":1,"before":{"list":[{"type":6,"day_num":2}],"pass_list":[{"id":609}]},
                        "target":609,"cost":100,"gold":10000
                    });
                }
                let path = write_receipt(&source, &value);
                if receipt_mode == "lock" {
                    fs::write(path.with_extension("lock"), b"old-original-owner").unwrap();
                }
            }
            "missing-root" => {}
            _ => panic!("unknown fixture mode"),
        }
        if let Some(value) = caretaker {
            write_caretaker(&source,&value);
        }
        if caretaker_lock {
            fs::write(source.join("unattended.lock"),b"original-global-owner").unwrap();
        }
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        let account_path = root.path().join("accounts.json");
        let accounts = crate::accounts::Store::new(account_path.clone());
        let mut new = NewAccount::temporary(
            "stonedun-settings-fixture".into(), "synthetic-fixture-password".into(), Channel::Gjx,
        );
        new.binding = Some(Binding { rid:7, server_id:"ns_300".into(), name:"Fixture Seven".into() });
        let account_snapshot = accounts.add(None, new).unwrap();
        let id = account_snapshot.accounts[0].id.clone();
        let guard = accounts.select_batch(
            account_snapshot.revision.as_deref(), std::slice::from_ref(&id),
        ).unwrap().guard_for(&id).unwrap().unwrap();
        Self {
            root, source, store, revision:saved.revision.unwrap(),
            accounts, account_path, account_snapshot, guard,
            role:Role { rid:7, server_id:"ns_300".into(), name:"Fixture Seven".into(), level:50 },
        }
    }

    fn account(&self) -> &str { &self.account_snapshot.accounts[0].account }
    fn canonical(&self) -> PathBuf { self.source.canonicalize().unwrap() }
    fn load(&self) -> Result<Original> {
        Original::capture_at_load(&self.store, Some(&self.revision), Some(&self.canonical()))
    }
    fn bind(&self, original: &Original) -> Result<Admission> {
        original.bind(&self.guard, self.account(), "gjx", &self.role)
    }
}

fn source_tree(source: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(source: &Path, base: &Path, output: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(source).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                output.insert(path.strip_prefix(base).unwrap().into(), Vec::new());
                visit(&path, base, output);
            } else {
                output.insert(path.strip_prefix(base).unwrap().into(), fs::read(&path).unwrap());
            }
        }
    }
    let mut output = BTreeMap::new();
    visit(source, source, &mut output);
    output
}

#[test]
fn canonical_normalization_uses_contract_defaults_but_keeps_advanced_and_unknown_keys() {
    let row = json!({"max_sweep":4,"types":[6,1],"wait_seconds":180,
        "future":{"nested":[{"original":true}]}});
    let fixture = Fixture::new(row.clone(), "clear");
    let original = fixture.load().unwrap();
    assert_eq!(original.0.raw_row, row);
    assert_eq!(original.normalized_row()["max_sweep"], 4);
    assert_eq!(original.normalized_row()["star_full"], true);
    assert_eq!(original.normalized_row()["clear_free"], true);
    assert_eq!(original.normalized_row()["types"], json!([6,1]));
    assert_eq!(original.options().wait_seconds(), 180);
    assert_eq!(original.options().selected_kinds(), vec![1,6]);
    assert_eq!(original.options().saved_values()["future"], row["future"]);
    // The public projection omits advanced fields; this original owner does not.
    let public = fixture.store.snapshot().unwrap();
    assert!(public.params["stonedun"].get("types").is_none());
    assert!(public.params["stonedun"].get("future").is_none());
    let admission = fixture.bind(&original).unwrap();
    admission.recheck_current().unwrap();
}

#[test]
fn explicit_false_zero_and_empty_type_selection_are_not_replaced_by_defaults() {
    let row = json!({
        "star_full":false,"clear_free":false,"sweep":false,"do_challenge":false,
        "max_sweep":0,"dun_id":1,"dry_run":false,"wait_seconds":1,"types":[]
    });
    let fixture = Fixture::new(row.clone(), "clear");
    let original = fixture.load().unwrap();
    assert_eq!(original.normalized_row(), &row);
    assert!(!original.options().star_full());
    assert!(!original.options().clear_free());
    assert!(!original.options().sweep());
    assert!(!original.options().do_challenge());
    assert!(!original.options().dry_run());
    assert_eq!(original.options().max_sweep(), 0);
    assert!(original.options().selected_kinds().is_empty());
    assert!(original.options().non_consuming());
}

#[test]
fn malformed_known_advanced_and_contract_values_are_not_coerced_from_public_nulls() {
    for (key, value) in [
        ("star_full", json!(1)), ("max_sweep", json!(false)),
        ("max_sweep", json!(13)), ("dun_id", json!(2)),
        ("wait_seconds", json!(0)), ("wait_seconds", json!(181)),
        ("types", json!([6,6])), ("types", json!([7])),
        ("types", json!([true])), ("types", json!("6")),
    ] {
        let fixture = Fixture::new(json!({(key):value}), "clear");
        assert!(fixture.load().is_err(), "{key}");
    }
}

#[test]
fn missing_canonical_row_cannot_be_created_by_a_matching_alias_or_the_public_view() {
    let fixture = Fixture::new(json!({}), "clear");
    let saved = fixture.store.update(Some(&fixture.revision), |document| {
        document.params.remove("stonedun");
        document.params.insert("fx_stonedun".into(), json!({"star_full":true}));
        Ok(())
    }).unwrap();
    assert!(saved.params["stonedun"]["star_full"].as_bool().unwrap());
    assert!(Original::capture_at_load(
        &fixture.store, saved.revision.as_deref(), Some(&fixture.canonical())
    ).is_err());
}

#[test]
fn stonedun_full_approval_distinguishes_present_clear_receipt_from_absence() {
    for mode in ["clear","pending","lock","empty-root","missing-root"] {
        let fixture=Fixture::new(json!({}),mode);
        let original=fixture.load().unwrap();
        let tree=source_tree(&fixture.source);
        crate::spending::run_with_full_approval(true,||{
            let result=fixture.bind(&original).and_then(|a|a.recheck_current());
            assert_eq!(result.is_ok(),matches!(mode,"clear"|"empty-root"|"missing-root"),"{mode}: {result:?}");
        });
        assert_eq!(source_tree(&fixture.source),tree);
    }
}
#[test]
fn future_import_proves_absent_root_or_record_without_weakening_legacy01_refusal() {
    for mode in ["missing-root", "empty-root"] {
        let fixture = Fixture::new(json!({}), mode);
        let before = source_tree(&fixture.source);
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        admission.recheck_current().unwrap();
        assert!(admission.0.legacy.as_ref().unwrap().check_new_work(
            admission.identity(), 7, "ns_300"
        ).is_err());
        assert_eq!(original.evidence()["hasProtectedImportProof"], true);
        assert_eq!(admission.evidence()["grantsNativeAction"], false);
        drop(admission);
        drop(original);
        let reopened = fixture.load().unwrap();
        fixture.bind(&reopened).unwrap().recheck_current().unwrap();
        assert_eq!(source_tree(&fixture.source), before);
    }
}

#[test]
fn old_import_without_receipt_provenance_stays_readonly_across_reload_and_new_service_day() {
    let fixture = Fixture::new(json!({"star_full":true}), "missing-root");
    let saved = fixture.store.update(Some(&fixture.revision), |document| {
        document.stonedun_import = None;
        Ok(())
    }).unwrap();
    let before = fs::read(&fixture.store.path).unwrap();
    let source_before = source_tree(&fixture.source);
    for _ in 0..2 {
        let original = Original::capture_at_load(
            &fixture.store, saved.revision.as_deref(), Some(&fixture.canonical()),
        ).unwrap();
        assert!(original.options().star_full());
        original.recheck_current().unwrap();
        original.check_result_custody().unwrap();
        assert_eq!(original.evidence()["hasProtectedImportProof"], false);
        assert!(fixture.bind(&original).is_err());
        assert_eq!(fs::read(&fixture.store.path).unwrap(), before);
        assert_eq!(source_tree(&fixture.source), source_before);
    }
}

#[test]
fn old_import_with_present_clear_receipt_also_cannot_acquire_new_mutation_admission() {
    let fixture = Fixture::new(json!({}), "clear");
    let saved = fixture.store.update(Some(&fixture.revision), |document| {
        document.stonedun_import = None;
        Ok(())
    }).unwrap();
    let original = Original::capture_at_load(
        &fixture.store, saved.revision.as_deref(), Some(&fixture.canonical()),
    ).unwrap();
    assert!(fixture.bind(&original).is_err());
}

#[test]
fn pending_and_imported_lock_refuse_even_after_they_are_manually_removed_or_cleared() {
    for mode in ["pending", "lock"] {
        let fixture = Fixture::new(json!({}), mode);
        let before = source_tree(&fixture.source);
        for _ in 0..2 {
            assert!(fixture.bind(&fixture.load().unwrap()).is_err());
            assert_eq!(source_tree(&fixture.source), before);
        }
        if mode == "lock" {
            fs::remove_file(role_path(&fixture.source).with_extension("lock")).unwrap();
        } else {
            write_receipt(&fixture.source, &receipt());
        }
        let external = source_tree(&fixture.source);
        assert!(fixture.bind(&fixture.load().unwrap()).is_err());
        assert_eq!(source_tree(&fixture.source), external);
    }
}

#[test]
fn role_receipt_appearance_disappearance_and_bytes_drift_survive_new_source_load() {
    for fault in ["appear-root", "appear-record", "disappear", "edit", "new-lock"] {
        let mode = match fault {
            "appear-root" => "missing-root",
            "appear-record" => "empty-root",
            _ => "clear",
        };
        let fixture = Fixture::new(json!({}), mode);
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        match fault {
            "appear-root" | "appear-record" => { write_receipt(&fixture.source, &receipt()); }
            "disappear" => fs::remove_file(role_path(&fixture.source)).unwrap(),
            "new-lock" => fs::write(role_path(&fixture.source).with_extension("lock"), b"").unwrap(),
            _ => {
                let path = role_path(&fixture.source);
                let mut raw = fs::read(&path).unwrap();
                raw.push(b' ');
                fs::write(path, raw).unwrap();
            }
        }
        let external = source_tree(&fixture.source);
        assert!(admission.recheck_current().is_err(), "{fault}");
        admission.check_result_custody().unwrap();
        let next = fixture.load().unwrap();
        assert!(fixture.bind(&next).is_err(), "reloaded {fault}");
        assert_eq!(source_tree(&fixture.source), external);
    }
}

#[test]
fn same_bytes_from_another_source_or_an_independent_owner_do_not_replace_the_original() {
    let fixture = Fixture::new(json!({}), "clear");
    let one = fixture.load().unwrap();
    let two = fixture.load().unwrap();
    assert!(one.same(&one.clone()));
    assert!(!one.same(&two));
    let bound = fixture.bind(&one).unwrap();
    assert!(bound.same(&bound.clone()));
    assert!(bound.original_is(&one));
    assert!(!bound.original_is(&two));
    let other = fixture.root.path().join("other-source");
    fs::create_dir(&other).unwrap();
    fs::copy(fixture.source.join("task_params.json"), other.join("task_params.json")).unwrap();
    assert!(Original::capture_at_load(
        &fixture.store, Some(&fixture.revision), Some(&other.canonicalize().unwrap()),
    ).is_err());
}

#[test]
fn independent_or_copied_account_library_owner_is_not_the_bound_account_guard() {
    let fixture = Fixture::new(json!({}), "clear");
    let original = fixture.load().unwrap();
    let bound = fixture.bind(&original).unwrap();
    assert!(bound.account_is(&fixture.guard.clone()));
    let id = fixture.account_snapshot.accounts[0].id.clone();
    let independently_loaded = fixture.accounts.select_batch(
        fixture.account_snapshot.revision.as_deref(), std::slice::from_ref(&id),
    ).unwrap().guard_for(&id).unwrap().unwrap();
    assert!(!bound.account_is(&independently_loaded));
    let copied_path = fixture.root.path().join("equal-accounts.json");
    fs::copy(&fixture.account_path, &copied_path).unwrap();
    let copied = crate::accounts::Store::new(copied_path).select_batch(
        fixture.account_snapshot.revision.as_deref(), std::slice::from_ref(&id),
    ).unwrap().guard_for(&id).unwrap().unwrap();
    assert!(!bound.account_is(&copied));
    assert!(!bound.same(&original.bind(&copied, fixture.account(), "gjx", &fixture.role).unwrap()));
}

#[test]
fn exact_account_channel_rid_server_and_name_are_required_to_bind() {
    let fixture = Fixture::new(json!({}), "clear");
    let original = fixture.load().unwrap();
    assert!(original.bind(&fixture.guard, "other-account", "gjx", &fixture.role).is_err());
    assert!(original.bind(&fixture.guard, fixture.account(), "h365", &fixture.role).is_err());
    for role in [
        Role { rid:8, ..fixture.role.clone() },
        Role { server_id:"ns_301".into(), ..fixture.role.clone() },
        Role { name:"Other Seven".into(), ..fixture.role.clone() },
    ] {
        assert!(original.bind(&fixture.guard, fixture.account(), "gjx", &role).is_err());
    }
}

#[test]
fn account_edits_stop_new_work_but_original_known_result_custody_keeps_its_identity() {
    let fixture = Fixture::new(json!({}), "clear");
    let original = fixture.load().unwrap();
    let admission = fixture.bind(&original).unwrap();
    let row = &fixture.account_snapshot.accounts[0];
    fixture.accounts.edit(
        fixture.account_snapshot.revision.as_deref(), &row.id,
        EditAccount {
            account:row.account.clone(),channel:row.channel,note:"edited".into(),
            enabled:row.enabled,password:None,clear_binding:false,
        },
    ).unwrap();
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
    fs::write(&fixture.account_path, b"corrupt-current-account-library").unwrap();
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
}

#[test]
fn protected_settings_edits_deletion_and_source_edits_stop_only_current_work() {
    for fault in ["settings-edit", "settings-delete", "source-edit", "source-created", "source-delete"] {
        let fixture = Fixture::new(json!({"types":[6],"wait_seconds":80}), "clear");
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        match fault {
            "settings-edit" => {
                fixture.store.save_task(
                    Some(&fixture.revision), "stonedun", json!({"max_sweep":0,"star_full":false}),
                ).unwrap();
            }
            "settings-delete" => fs::remove_file(&fixture.store.path).unwrap(),
            "source-created" => fs::write(fixture.source.join("gui_state.json"), b"{}").unwrap(),
            "source-delete" => fs::remove_file(fixture.source.join("task_params.json")).unwrap(),
            _ => fs::write(fixture.source.join("task_params.json"), b"{} ").unwrap(),
        }
        assert!(admission.recheck_current().is_err(), "{fault}");
        admission.check_result_custody().unwrap();
        assert_eq!(admission.options().wait_seconds(), 80);
        assert_eq!(admission.options().selected_kinds(), vec![6]);
    }
}

#[test]
fn new_saved_row_after_explicit_store_save_preserves_advanced_keys_without_reimport() {
    let fixture = Fixture::new(json!({"types":[6],"wait_seconds":123,"future":{"x":1}}), "clear");
    let original = fixture.load().unwrap();
    let saved = fixture.store.save_task(
        Some(&fixture.revision), "stonedun", json!({"max_sweep":0,"star_full":false}),
    ).unwrap();
    assert!(original.recheck_current().is_err());
    let next = Original::capture_at_load(
        &fixture.store, saved.revision.as_deref(), Some(&fixture.canonical()),
    ).unwrap();
    assert_eq!(next.options().max_sweep(), 0);
    assert!(!next.options().star_full());
    assert_eq!(next.options().wait_seconds(), 123);
    assert_eq!(next.options().saved_values()["future"], json!({"x":1}));
    assert_eq!(next.normalized_row()["types"], json!([6]));
    fixture.bind(&next).unwrap();
}

#[test]
fn protected_archive_or_import_proof_tampering_is_not_a_new_source_permission() {
    for fault in ["archive", "proof-source", "proof-config", "proof-root"] {
        let fixture = Fixture::new(json!({}), "clear");
        let saved = fixture.store.update(Some(&fixture.revision), |document| {
            match fault {
                "archive" => {
                    document.archive.get_mut("task_params.json").unwrap()["stonedun"] = json!({"max_sweep":0});
                }
                _ => {
                    let mut value = serde_json::to_value(document.stonedun_import.clone().unwrap()).unwrap();
                    match fault {
                        "proof-source" => value["source"] = json!(fixture.root.path()),
                        "proof-config" => value["configs"]["task_params.json"]["sha256"] = json!("0".repeat(64)),
                        _ => value["receipts"] = json!({"state":"absent"}),
                    }
                    document.stonedun_import = Some(serde_json::from_value(value).unwrap());
                }
            }
            Ok(())
        }).unwrap();
        let result = Original::capture_at_load(
            &fixture.store, saved.revision.as_deref(), Some(&fixture.canonical()),
        );
        if fault == "proof-root" {
            assert!(fixture.bind(&result.unwrap()).is_err());
        } else {
            assert!(result.is_err(), "{fault}");
        }
    }
}

#[test]
fn reimporting_another_source_cannot_rebind_an_existing_admission() {
    let fixture = Fixture::new(json!({}), "clear");
    let original = fixture.load().unwrap();
    let admission = fixture.bind(&original).unwrap();
    let source = fixture.root.path().join("explicit-new-import");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"), b"{}").unwrap();
    let saved = fixture.store.import_folder(Some(&fixture.revision), &source).unwrap();
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
    assert!(Original::capture_at_load(
        &fixture.store, saved.revision.as_deref(), Some(&fixture.canonical()),
    ).is_err());
}

#[test]
fn equal_byte_source_or_receipt_replacement_is_detected_by_persisted_file_identity() {
    for target in ["config", "receipt", "protected"] {
        let fixture = Fixture::new(json!({}), "clear");
        let original = fixture.load().unwrap();
        let admission = fixture.bind(&original).unwrap();
        let path = match target {
            "config" => fixture.source.join("task_params.json"),
            "receipt" => role_path(&fixture.source),
            _ => fixture.store.path.clone(),
        };
        let old = fixture.root.path().join(format!("{target}-previous"));
        if fs::rename(&path, &old).is_err() {
            admission.recheck_current().unwrap();
            continue;
        }
        fs::copy(&old, &path).unwrap();
        assert!(admission.recheck_current().is_err(), "{target}");
        admission.check_result_custody().unwrap();
        if target != "protected" {
            let next = fixture.load();
            if target == "receipt" {
                assert!(fixture.bind(&next.unwrap()).is_err());
            } else {
                assert!(next.is_err());
            }
        }
    }
}

#[test]
fn import_capture_holds_full_inventory_through_the_final_store_commit_check() {
    let fixture = Fixture::new(json!({}), "empty-root");
    let parsed = json!({"stonedun":{}});
    let mut values = BTreeMap::new();
    values.insert("task_params.json".into(), parsed);
    let mut hashes = BTreeMap::new();
    hashes.insert("task_params.json", digest(&fs::read(fixture.source.join("task_params.json")).unwrap()));
    let capture = capture_import(&fixture.canonical(), &values, &hashes).unwrap();
    capture.recheck().unwrap();
    let extra = fixture.source.join(files::ROOT).join("late-original-file.lock");
    fs::write(&extra, b"external-original-write").unwrap();
    assert!(capture.recheck().is_err());
    assert_eq!(fs::read(&extra).unwrap(), b"external-original-write");
}

#[test]
fn final_store_commit_recheck_refuses_late_original_change_without_replacing_settings() {
    let fixture = Fixture::new(json!({}), "empty-root");
    let before = fs::read(&fixture.store.path).unwrap();
    let mut parsed = BTreeMap::new();
    parsed.insert("task_params.json".into(), json!({"stonedun":{}}));
    let mut hashes = BTreeMap::new();
    hashes.insert("task_params.json", digest(&fs::read(fixture.source.join("task_params.json")).unwrap()));
    let capture = capture_import(&fixture.canonical(), &parsed, &hashes).unwrap();
    let proof = capture.proof();
    let late = fixture.source.join(files::ROOT).join("late-original.lock");
    let result = fixture.store.update_checked(
        Some(&fixture.revision),
        |document| {
            document.stonedun_import = Some(proof);
            fs::write(&late, b"late-external-write").unwrap();
            Ok(())
        },
        || capture.recheck(),
    );
    assert!(result.is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(), before);
    assert_eq!(fs::read(&late).unwrap(), b"late-external-write");
}

#[test]
fn redirected_future_receipt_root_refuses_before_overwriting_protected_settings() {
    let fixture = Fixture::new(json!({}), "missing-root");
    let original = fs::read(&fixture.store.path).unwrap();
    let outside = fixture.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let output = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/j"])
        .arg(fixture.source.join(files::ROOT)).arg(&outside).output().unwrap();
    assert!(output.status.success(), "temporary junction setup failed");
    assert!(fixture.store.import_folder(Some(&fixture.revision), &fixture.source).is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(), original);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn economic_entry_uses_the_initial_settings_owner_and_the_same_selected_account_guard() {
    let fixture = Fixture::new(json!({"types":[6],"wait_seconds":80}), "empty-root");
    let journal = fixture.root.path().join("free-rewards-v1.sqlite3");
    let execution = crate::economic_callers::ExecutionAdmission::load(
        &fixture.store, Some(&fixture.revision), &journal,
    ).unwrap();
    let admission = execution.stonedun_admission(
        &fixture.guard, fixture.account(), "gjx", &fixture.role,
    ).unwrap();
    execution.recheck_stonedun_admission(&admission, &fixture.guard).unwrap();
    let independent = crate::economic_callers::ExecutionAdmission::load(
        &fixture.store, Some(&fixture.revision), &journal,
    ).unwrap();
    assert!(independent.recheck_stonedun_admission(&admission, &fixture.guard).is_err());
    assert_eq!(admission.options().wait_seconds(), 80);
    assert!(!journal.exists());
}

#[test]
fn economic_known_result_owner_remains_original_after_edits_and_rejects_reloaded_context() {
    let fixture = Fixture::new(json!({}), "empty-root");
    let journal = fixture.root.path().join("free-rewards-v1.sqlite3");
    let execution = crate::economic_callers::ExecutionAdmission::load(
        &fixture.store, Some(&fixture.revision), &journal,
    ).unwrap();
    let admission = execution.stonedun_admission(
        &fixture.guard, fixture.account(), "gjx", &fixture.role,
    ).unwrap();
    let changed = fixture.store.save_task(
        Some(&fixture.revision), "stonedun", json!({"max_sweep":0}),
    ).unwrap();
    let reloaded = crate::economic_callers::ExecutionAdmission::load(
        &fixture.store, changed.revision.as_deref(), &journal,
    ).unwrap();
    fs::write(&fixture.account_path, b"changed-current-account-store").unwrap();
    fs::write(fixture.source.join("task_params.json"), b"{}").unwrap();
    assert!(execution.recheck_stonedun_admission(&admission, &fixture.guard).is_err());
    execution.check_stonedun_result_owner(&admission, &fixture.guard).unwrap();
    assert!(reloaded.check_stonedun_result_owner(&admission, &fixture.guard).is_err());
    assert!(!journal.exists());
}

fn caretaker(row: Value) -> Value {
    let identity = crate::spending::identity(
        "stonedun-settings-fixture","gjx",7,"ns_300",
    ).unwrap();
    json!({"schema":1,"enabled":false,"roles":{(identity):row}})
}

fn write_caretaker(source: &Path, value: &Value) {
    fs::write(source.join("unattended.json"),serde_json::to_vec(value).unwrap()).unwrap();
}

fn replace_equal(path: &Path, old: &Path) {
    fs::rename(path,old).unwrap();
    fs::copy(old,path).unwrap();
}

fn import_inputs(source: &Path) -> (BTreeMap<String,Value>,BTreeMap<&'static str,String>) {
    let raw = fs::read(source.join("task_params.json")).unwrap();
    let mut values = BTreeMap::new();
    values.insert("task_params.json".into(),serde_json::from_slice(&raw).unwrap());
    let mut hashes = BTreeMap::new();
    hashes.insert("task_params.json",digest(&raw));
    (values,hashes)
}

fn assert_current_refused_and_unchanged(fixture: &Fixture) {
    let protected = fs::read(&fixture.store.path).unwrap();
    let source = source_tree(&fixture.source);
    for _ in 0..2 {
        if let Ok(original) = fixture.load() {
            assert!(fixture.bind(&original).is_err());
            original.check_result_custody().unwrap();
        }
        assert_eq!(fs::read(&fixture.store.path).unwrap(),protected);
        assert_eq!(source_tree(&fixture.source),source);
    }
}

fn assert_original_unknown_is_not_replaced(row: Value) {
    for fault in ["unchanged","clear","delete","replace-equal","replace-clear"] {
        let fixture = Fixture::with_caretaker(
            json!({}),"missing-root",Some(caretaker(row.clone())),false,
        );
        let original = fixture.load().unwrap();
        assert!(fixture.bind(&original).is_err());
        let path = fixture.source.join("unattended.json");
        match fault {
            "clear" => write_caretaker(&fixture.source,&caretaker(json!({"daily_state":"done"}))),
            "delete" => fs::remove_file(&path).unwrap(),
            "replace-equal" => replace_equal(&path,&fixture.root.path().join("original-state")),
            "replace-clear" => {
                fs::rename(&path,fixture.root.path().join("original-state")).unwrap();
                write_caretaker(&fixture.source,&caretaker(json!({"daily_state":"done"})));
            }
            _ => {}
        }
        let source = source_tree(&fixture.source);
        assert!(fixture.bind(&original).is_err(),"{fault}");
        original.check_result_custody().unwrap();
        assert_current_refused_and_unchanged(&fixture);
        assert_eq!(source_tree(&fixture.source),source);
    }
}

#[test]
fn imported_reserved_caretaker_cannot_clear_delete_or_replace_before_bind_or_reopen() {
    assert_original_unknown_is_not_replaced(json!({"daily_state":"reserved"}));
}

#[test]
fn imported_blocked_caretaker_cannot_clear_delete_or_replace_before_bind_or_reopen() {
    assert_original_unknown_is_not_replaced(json!({"daily_state":"blocked"}));
}

#[test]
fn imported_stonedun_free_unknown_cannot_clear_delete_or_replace_before_bind_or_reopen() {
    assert_original_unknown_is_not_replaced(json!({
        "daily_state":"done","daily_blocked":{"stonedun":"unknown-free-attempt"}
    }));
}

#[test]
fn imported_finalization_unknown_cannot_clear_delete_or_replace_before_bind_or_reopen() {
    assert_original_unknown_is_not_replaced(json!({
        "daily_state":"done","daily_finalization_blocked":true
    }));
}

#[test]
fn original_global_lock_presence_removal_and_equal_replacement_survive_first_bind_and_reload() {
    for fault in ["appear","remove","replace-equal"] {
        let fixture = Fixture::with_caretaker(
            json!({}),"missing-root",None,fault!="appear",
        );
        let original = fixture.load().unwrap();
        let path = fixture.source.join("unattended.lock");
        match fault {
            "appear" => fs::write(&path,b"new-global-owner").unwrap(),
            "remove" => fs::remove_file(&path).unwrap(),
            _ => replace_equal(&path,&fixture.root.path().join("old-global-lock")),
        }
        assert!(fixture.bind(&original).is_err(),"{fault}");
        original.check_result_custody().unwrap();
        assert_current_refused_and_unchanged(&fixture);
    }
}

#[test]
fn equal_byte_clear_caretaker_replacement_is_detected_even_without_an_unknown_projection() {
    let fixture = Fixture::with_caretaker(
        json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done"}))),false,
    );
    let original = fixture.load().unwrap();
    let admission = fixture.bind(&original).unwrap();
    replace_equal(
        &fixture.source.join("unattended.json"),&fixture.root.path().join("old-clear-state"),
    );
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
    assert_current_refused_and_unchanged(&fixture);
}

#[test]
fn original_exclusive_caretaker_writer_refuses_explicit_import_without_resetting_any_file() {
    let fixture = Fixture::with_caretaker(json!({}),"empty-root",None,true);
    let before = fs::read(&fixture.store.path).unwrap();
    let source = source_tree(&fixture.source);
    let lock = OpenOptions::new().read(true).write(true)
        .open(fixture.source.join("unattended.lock")).unwrap();
    fs2::FileExt::try_lock_exclusive(&lock).unwrap();
    assert!(fixture.store.import_folder(Some(&fixture.revision),&fixture.source).is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
    drop(lock);
    assert_eq!(source_tree(&fixture.source),source);
}

#[test]
fn final_import_commit_rechecks_caretaker_bytes_identity_presence_and_original_global_lock() {
    for fault in ["state-clear","state-delete","state-replace","lock-remove","lock-replace","lock-appear"] {
        let fixture = Fixture::with_caretaker(
            json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done"}))),fault!="lock-appear",
        );
        let before = fs::read(&fixture.store.path).unwrap();
        let (values,hashes) = import_inputs(&fixture.source);
        let capture = capture_import(&fixture.canonical(),&values,&hashes).unwrap();
        let proof = capture.proof();
        let result = fixture.store.update_checked(
            Some(&fixture.revision),
            |document| {
                document.stonedun_import = Some(proof);
                let state = fixture.source.join("unattended.json");
                let lock = fixture.source.join("unattended.lock");
                match fault {
                    "state-clear" => write_caretaker(&fixture.source,&caretaker(json!({}))),
                    "state-delete" => fs::remove_file(&state).unwrap(),
                    "state-replace" => replace_equal(&state,&fixture.root.path().join("old-state")),
                    "lock-remove" => fs::remove_file(&lock).unwrap(),
                    "lock-replace" => replace_equal(&lock,&fixture.root.path().join("old-lock")),
                    _ => fs::write(&lock,b"late-owner").unwrap(),
                }
                Ok(())
            },
            || capture.recheck(),
        );
        assert!(result.is_err(),"{fault}");
        assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
        let external = source_tree(&fixture.source);
        assert!(capture.recheck().is_err());
        assert_eq!(source_tree(&fixture.source),external);
    }
}

#[test]
fn schema_one_import_is_readonly_until_a_future_explicit_checked_upgrade() {
    let mut fixture = Fixture::with_caretaker(
        json!({"types":[6],"wait_seconds":121}),"clear",
        Some(caretaker(json!({"daily_state":"done"}))),false,
    );
    let old = fixture.store.update(Some(&fixture.revision),|document| {
        let mut value = serde_json::to_value(document.stonedun_import.as_ref().unwrap()).unwrap();
        value["schema"] = json!(1);
        value.as_object_mut().unwrap().remove("caretaker");
        document.stonedun_import = Some(serde_json::from_value(value).unwrap());
        Ok(())
    }).unwrap();
    fixture.revision = old.revision.unwrap();
    for _ in 0..2 {
        let original = fixture.load().unwrap();
        assert!(fixture.bind(&original).is_err());
        original.check_result_custody().unwrap();
    }
    let saved = fixture.store.save_task(Some(&fixture.revision),"stonedun",json!({"max_sweep":0})).unwrap();
    fixture.revision = saved.revision.unwrap();
    let still_old = fixture.load().unwrap();
    assert!(fixture.bind(&still_old).is_err());
    let source_before = source_tree(&fixture.source);
    let upgraded = fixture.store.import_folder(Some(&fixture.revision),&fixture.source).unwrap();
    fixture.revision = upgraded.revision.unwrap();
    let current = fixture.load().unwrap();
    assert_eq!(current.options().wait_seconds(),121);
    fixture.bind(&current).unwrap().recheck_current().unwrap();
    assert_eq!(source_tree(&fixture.source),source_before);
    assert!(still_old.recheck_current().is_err());
    still_old.check_result_custody().unwrap();
}

#[test]
fn legacy_none_or_schema_one_upgrade_refuses_actual_current_unknowns_without_modifying_them() {
    for old_proof in ["none","schema-one"] {
        for mode in ["caretaker","paid-pending","paid-lock"] {
            let mut fixture = Fixture::with_caretaker(
                json!({}),match mode {"paid-pending"=>"pending","paid-lock"=>"lock",_=>"missing-root"},
                (mode=="caretaker").then(||caretaker(json!({"daily_state":"reserved"}))),false,
            );
            let saved = fixture.store.update(Some(&fixture.revision),|document| {
                if old_proof=="none" { document.stonedun_import=None; }
                else {
                    let mut value = serde_json::to_value(document.stonedun_import.as_ref().unwrap()).unwrap();
                    value["schema"]=json!(1);
                    value.as_object_mut().unwrap().remove("caretaker");
                    document.stonedun_import=Some(serde_json::from_value(value).unwrap());
                }
                Ok(())
            }).unwrap();
            fixture.revision=saved.revision.unwrap();
            let before=fs::read(&fixture.store.path).unwrap();
            let source=source_tree(&fixture.source);
            assert!(fixture.store.import_folder(Some(&fixture.revision),&fixture.source).is_err());
            assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
            assert_eq!(source_tree(&fixture.source),source);
        }
    }
}

#[test]
fn explicit_reimport_cannot_discard_known_caretaker_unknown_for_the_same_or_another_source() {
    for row in [
        json!({"daily_state":"reserved"}),json!({"daily_state":"blocked"}),
        json!({"daily_blocked":{"stonedun":"unknown-free"}}),
        json!({"daily_finalization_blocked":true}),
    ] {
        for fault in ["unchanged","clear","delete","replace-clear"] {
            let fixture = Fixture::with_caretaker(
                json!({}),"missing-root",Some(caretaker(row.clone())),false,
            );
            let path=fixture.source.join("unattended.json");
            match fault {
                "clear"=>write_caretaker(&fixture.source,&caretaker(json!({}))),
                "delete"=>fs::remove_file(&path).unwrap(),
                "replace-clear"=>{
                    fs::rename(&path,fixture.root.path().join("known-original-unknown")).unwrap();
                    write_caretaker(&fixture.source,&caretaker(json!({})));
                }
                _=>{}
            }
            let other=fixture.root.path().join("new-import");
            fs::create_dir(&other).unwrap();
            fs::write(other.join("task_params.json"),b"{}").unwrap();
            let before=fs::read(&fixture.store.path).unwrap();
            let source=source_tree(&fixture.source);
            let other_before=source_tree(&other);
            for target in [&fixture.source,&other] {
                assert!(fixture.store.import_folder(Some(&fixture.revision),target).is_err(),"{fault}");
            }
            assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
            assert_eq!(source_tree(&fixture.source),source);
            assert_eq!(source_tree(&other),other_before);
        }
    }
}

#[test]
fn another_roles_unknown_is_not_discarded_by_reimport_of_a_clear_bound_role() {
    let mut state=caretaker(json!({"daily_state":"done"}));
    state["roles"]["another-original-role"]=json!({"daily_blocked":{"stonedun":"unknown"}});
    let fixture=Fixture::with_caretaker(json!({}),"empty-root",Some(state),false);
    let original=fixture.load().unwrap();
    let admission=fixture.bind(&original).unwrap();
    let before=fs::read(&fixture.store.path).unwrap();
    let source=source_tree(&fixture.source);
    assert!(fixture.store.import_folder(Some(&fixture.revision),&fixture.source).is_err());
    admission.recheck_current().unwrap();
    admission.check_result_custody().unwrap();
    assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
    assert_eq!(source_tree(&fixture.source),source);
}

#[test]
fn explicit_reimport_cannot_discard_original_paid_pending_or_lock_even_after_external_clear() {
    for mode in ["pending","lock"] {
        for fault in ["unchanged","clear","delete"] {
            let fixture=Fixture::new(json!({}),mode);
            let path=role_path(&fixture.source);
            match fault {
                "clear"=>{
                    if mode=="lock" { fs::remove_file(path.with_extension("lock")).unwrap(); }
                    else { write_receipt(&fixture.source,&receipt()); }
                }
                "delete"=>{
                    fs::remove_file(&path).unwrap();
                    if mode=="lock" { fs::remove_file(path.with_extension("lock")).unwrap(); }
                }
                _=>{}
            }
            let other=fixture.root.path().join("new-import");
            fs::create_dir(&other).unwrap();
            fs::write(other.join("task_params.json"),b"{}").unwrap();
            let before=fs::read(&fixture.store.path).unwrap();
            let source=source_tree(&fixture.source);
            assert!(fixture.store.import_folder(Some(&fixture.revision),&other).is_err());
            assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
            assert_eq!(source_tree(&fixture.source),source);
        }
    }
}

#[test]
fn previous_import_custody_rejects_late_original_changes_at_the_final_commit_boundary() {
    for fault in ["state-change","state-delete","lock-remove","lock-replace","new-paid-pending"] {
        let fixture=Fixture::with_caretaker(
            json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done"}))),true,
        );
        let previous=capture_previous(&fixture.store,Some(&fixture.revision)).unwrap();
        let other=fixture.root.path().join("new-import");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("task_params.json"),b"{}").unwrap();
        let other=other.canonicalize().unwrap();
        let (values,hashes)=import_inputs(&other);
        let next=capture_import(&other,&values,&hashes).unwrap();
        let proof=next.proof();
        let before=fs::read(&fixture.store.path).unwrap();
        let result=fixture.store.update_checked(
            Some(&fixture.revision),
            |document|{
                document.legacy_source=Some(other.clone());
                document.stonedun_import=Some(proof);
                match fault {
                    "state-change"=>write_caretaker(&fixture.source,&caretaker(json!({"daily_state":"reserved"}))),
                    "state-delete"=>fs::remove_file(fixture.source.join("unattended.json")).unwrap(),
                    "lock-remove"=>fs::remove_file(fixture.source.join("unattended.lock")).unwrap(),
                    "lock-replace"=>replace_equal(
                        &fixture.source.join("unattended.lock"),&fixture.root.path().join("old-lock"),
                    ),
                    _=>{
                        let mut value=receipt();
                        value["pending"]=json!({"external":"unknown"});
                        write_receipt(&fixture.source,&value);
                    }
                }
                Ok(())
            },
            ||{ previous.recheck()?; next.recheck() },
        );
        assert!(result.is_err(),"{fault}");
        assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
        let external=source_tree(&fixture.source);
        assert!(previous.recheck().is_err());
        assert_eq!(source_tree(&fixture.source),external);
    }
}

#[test]
fn previous_capture_requires_the_actual_protected_revision_and_original_file_identity() {
    let fixture=Fixture::new(json!({}),"clear");
    assert!(capture_previous(&fixture.store,None).is_err());
    assert!(capture_previous(&fixture.store,Some(&"0".repeat(64))).is_err());
    let previous=capture_previous(&fixture.store,Some(&fixture.revision)).unwrap();
    previous.recheck().unwrap();
    replace_equal(&fixture.store.path,&fixture.root.path().join("old-protected-settings"));
    let current=fs::read(&fixture.store.path).unwrap();
    assert!(previous.recheck().is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(),current);
}

#[test]
fn large_caretaker_import_serializes_only_small_presence_identity_hash_metadata() {
    let history="synthetic-original-history".repeat(300000);
    let fixture=Fixture::with_caretaker(
        json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done","history":history}))),false,
    );
    let state=fixture.source.join("unattended.json");
    assert!(state.metadata().unwrap().len()>MAX_BYTES as u64);
    let document=decode(Some(&fs::read(&fixture.store.path).unwrap())).unwrap();
    let proof=serde_json::to_value(document.stonedun_import.unwrap()).unwrap();
    assert_eq!(proof["schema"],2);
    assert_eq!(proof["caretaker"]["stateFile"]["state"],"present");
    assert_eq!(proof["caretaker"]["stateFile"]["mark"]["bytes"],state.metadata().unwrap().len());
    assert_eq!(proof["caretaker"]["clearAtImport"],true);
    let encoded=serde_json::to_vec(&proof).unwrap();
    assert!(encoded.len()<16384);
    assert!(!String::from_utf8(encoded).unwrap().contains("synthetic-original-history"));
    assert!(fs::read(&fixture.store.path).unwrap().len()<MAX_BYTES);
    fixture.bind(&fixture.load().unwrap()).unwrap();
}

#[test]
fn oversized_or_nonfile_caretaker_and_global_lock_refuse_without_replacing_settings() {
    for fault in ["large-state","state-directory","large-lock","lock-directory"] {
        let fixture=Fixture::new(json!({}),"missing-root");
        let path=fixture.source.join(if fault.contains("lock") {"unattended.lock"} else {"unattended.json"});
        if fault.contains("directory") { fs::create_dir(&path).unwrap(); }
        else {
            let file=File::create(&path).unwrap();
            file.set_len(if fault=="large-state" {files::MAX_CARETAKER+1} else {files::MAX_CARETAKER_LOCK+1}).unwrap();
        }
        let before=fs::read(&fixture.store.path).unwrap();
        assert!(fixture.store.import_folder(Some(&fixture.revision),&fixture.source).is_err(),"{fault}");
        assert_eq!(fs::read(&fixture.store.path).unwrap(),before);
        assert!(path.exists());
    }
}

#[test]
fn malformed_duplicate_or_unknown_original_caretaker_never_upgrades_to_clear_reimport_authority() {
    for raw in [
        r#"{"schema":1,"enabled":false,"roles":{"duplicate":{},"duplicate":{}}}"#,
        r#"{"schema":1,"enabled":false,"roles":{"other":{"daily_state":"done","daily_state":"reserved"}}}"#,
        r#"{"schema":1,"enabled":false,"roles":{"other":{"daily_state":"future"}}}"#,
        r#"{"schema":1,"enabled":false,"roles":{"other":{"daily_blocked":[]}}}"#,
        r#"{"schema":1,"enabled":false,"roles":{"other":{"history":[1,2"#,
    ] {
        let root=tempfile::tempdir().unwrap();
        let source=root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),b"{\"stonedun\":{}}").unwrap();
        fs::write(source.join("unattended.json"),raw).unwrap();
        let store=Store::new(root.path().join("settings.protected"));
        let saved=store.import_folder(None,&source).unwrap();
        let before=fs::read(&store.path).unwrap();
        let document=decode(Some(&before)).unwrap();
        let proof=serde_json::to_value(document.stonedun_import.unwrap()).unwrap();
        assert_eq!(proof["caretaker"]["clearAtImport"],false);
        let source_before=source_tree(&source);
        assert!(store.import_folder(saved.revision.as_deref(),&source).is_err());
        assert_eq!(fs::read(&store.path).unwrap(),before);
        assert_eq!(source_tree(&source),source_before);
    }
}

#[test]
fn schema_two_proof_cannot_omit_or_tamper_with_the_private_caretaker_marks() {
    for fault in ["omit","bad-hash","claim-absent","wrong-lock","old-schema-with-new-field"] {
        let fixture=Fixture::with_caretaker(
            json!({}),"clear",Some(caretaker(json!({"daily_state":"done"}))),true,
        );
        let saved=fixture.store.update(Some(&fixture.revision),|document|{
            let mut proof=serde_json::to_value(document.stonedun_import.as_ref().unwrap()).unwrap();
            match fault {
                "omit"=>{ proof.as_object_mut().unwrap().remove("caretaker"); }
                "bad-hash"=>proof["caretaker"]["stateFile"]["mark"]["sha256"]=json!("0".repeat(64)),
                "claim-absent"=>proof["caretaker"]["stateFile"]=json!({"state":"absent"}),
                "wrong-lock"=>proof["caretaker"]["lockFile"]=json!({"state":"absent"}),
                _=>proof["schema"]=json!(1),
            }
            document.stonedun_import=Some(serde_json::from_value(proof).unwrap());
            Ok(())
        }).unwrap();
        let before=source_tree(&fixture.source);
        assert!(Original::capture_at_load(
            &fixture.store,saved.revision.as_deref(),Some(&fixture.canonical()),
        ).is_err(),"{fault}");
        assert_eq!(source_tree(&fixture.source),before);
    }
}

#[test]
fn caretaker_and_global_lock_changes_stop_new_work_but_preserve_original_known_result_custody() {
    for fault in ["state-clear","state-delete","state-replace","lock-remove","lock-replace"] {
        let fixture=Fixture::with_caretaker(
            json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done"}))),true,
        );
        let original=fixture.load().unwrap();
        let admission=fixture.bind(&original).unwrap();
        match fault {
            "state-clear"=>write_caretaker(&fixture.source,&caretaker(json!({}))),
            "state-delete"=>fs::remove_file(fixture.source.join("unattended.json")).unwrap(),
            "state-replace"=>replace_equal(
                &fixture.source.join("unattended.json"),&fixture.root.path().join("old-state"),
            ),
            "lock-remove"=>fs::remove_file(fixture.source.join("unattended.lock")).unwrap(),
            _=>replace_equal(
                &fixture.source.join("unattended.lock"),&fixture.root.path().join("old-lock"),
            ),
        }
        let external=source_tree(&fixture.source);
        assert!(admission.recheck_current().is_err(),"{fault}");
        original.check_result_custody().unwrap();
        admission.check_result_custody().unwrap();
        assert_current_refused_and_unchanged(&fixture);
        assert_eq!(source_tree(&fixture.source),external);
    }
}

#[test]
fn explicit_reimport_can_update_configuration_only_while_previous_transaction_fences_remain_clear() {
    let mut fixture=Fixture::with_caretaker(
        json!({"types":[6],"wait_seconds":80}),"clear",
        Some(caretaker(json!({"daily_state":"done"}))),true,
    );
    let original=fixture.load().unwrap();
    let admission=fixture.bind(&original).unwrap();
    fs::write(fixture.source.join("task_params.json"),serde_json::to_vec(&json!({
        "stonedun":{"types":[1,6],"wait_seconds":140,"future":{"original":true}}
    })).unwrap()).unwrap();
    let source=source_tree(&fixture.source);
    let saved=fixture.store.import_folder(Some(&fixture.revision),&fixture.source).unwrap();
    fixture.revision=saved.revision.unwrap();
    let current=fixture.load().unwrap();
    assert_eq!(current.options().wait_seconds(),140);
    assert_eq!(current.options().selected_kinds(),vec![1,6]);
    assert_eq!(current.normalized_row()["future"],json!({"original":true}));
    fixture.bind(&current).unwrap().recheck_current().unwrap();
    assert!(admission.recheck_current().is_err());
    admission.check_result_custody().unwrap();
    assert_eq!(source_tree(&fixture.source),source);
}

#[test]
fn caretaker_projection_reads_the_retained_original_handle_not_a_named_clear_replacement() {
    let root=tempfile::tempdir().unwrap();
    let path=root.path().join("unattended.json");
    fs::write(&path,serde_json::to_vec(&caretaker(json!({"daily_state":"reserved"}))).unwrap()).unwrap();
    let held=files::FenceFile::capture(&path,files::MAX_CARETAKER).unwrap().unwrap();
    fs::rename(&path,root.path().join("original-unknown")).unwrap();
    fs::write(&path,serde_json::to_vec(&caretaker(json!({"daily_state":"done"}))).unwrap()).unwrap();
    assert!(!crate::legacy_admission::stonedun::caretaker_import::clear_caretaker(
        held.reader().unwrap(),
    ).unwrap());
    assert!(crate::legacy_admission::stonedun::caretaker_import::clear_caretaker(
        File::open(&path).unwrap(),
    ).unwrap());
    assert!(held.recheck().is_err());
}

fn mark_fixture() -> (tempfile::TempDir,files::FileId,files::FileMark) {
    let temp=tempfile::tempdir().unwrap();
    let directory=Directory::capture(temp.path()).unwrap();
    let path=temp.path().join("mark-fixture");
    fs::write(&path,b"original-metadata").unwrap();
    let file=SourceFile::capture(&path,1024).unwrap().unwrap();
    (temp,directory.id().clone(),file.mark().clone())
}

#[test]
fn admission04_reproduces_the_pinned_tagged_u128_decode_failure_without_masking_it() {
    #[derive(Serialize,Deserialize)]
    #[serde(tag="state",rename_all="camelCase")]
    enum OriginalTagged {
        Present {modified_nanos:u128},
    }
    let original=OriginalTagged::Present {modified_nanos:1_793_621_877_123_456_789};
    let raw=serde_json::to_vec(&original).unwrap();
    let failure=serde_json::from_slice::<OriginalTagged>(&raw).err().unwrap();
    assert!(failure.to_string().contains("u128 is not supported"),"{failure}");
}

#[test]
fn admission04_file_mark_roundtrip_retains_numeric_schema_one_nanoseconds_exactly() {
    let (_temp,id,mark)=mark_fixture();
    for nanos in [0,1,1_793_621_877_123_456_789,u128::from(u64::MAX)] {
        let mark=mark.at_nanos(nanos);
        let raw=serde_json::to_vec(&mark).unwrap();
        let value:Value=serde_json::from_slice(&raw).unwrap();
        assert_eq!(value["modifiedNanos"].as_u64(),Some(nanos as u64));
        assert_eq!(serde_json::from_slice::<files::FileMark>(&raw).unwrap(),mark);
        assert_eq!(serde_json::from_value::<files::FileMark>(value).unwrap(),mark);
        let proof=ImportProof::receipt_mark_for_test(id.clone(),mark.clone());
        let raw=serde_json::to_vec(&proof).unwrap();
        assert_eq!(serde_json::from_slice::<ImportProof>(&raw).unwrap(),proof);
        let value:Value=serde_json::from_slice(&raw).unwrap();
        assert_eq!(value["schema"],1);
        assert_eq!(value["receipts"]["files"]["fixture.json"]["modifiedNanos"].as_u64(),Some(nanos as u64));
        assert_eq!(serde_json::from_value::<ImportProof>(value).unwrap(),proof);
    }
}

#[test]
fn admission04_nested_presence_and_root_preserve_full_timestamp_precision() {
    let (_temp,id,mark)=mark_fixture();
    for nanos in [
        1_793_621_877_123_456_789,u128::from(u64::MAX),
        u128::from(u64::MAX)+1,u128::MAX,
    ] {
        let mark=mark.at_nanos(nanos);
        let one=ImportProof::receipt_mark_for_test(id.clone(),mark.clone());
        for proof in [one.clone(),one.presence_mark_for_test(mark.clone())] {
            let raw=serde_json::to_vec(&proof).unwrap();
            let value:Value=serde_json::from_slice(&raw).unwrap();
            let retained=&value["receipts"]["files"]["fixture.json"]["modifiedNanos"];
            if nanos<=u128::from(u64::MAX) {
                assert_eq!(retained.as_u64(),Some(nanos as u64));
            } else {
                assert_eq!(retained.as_str(),Some(nanos.to_string().as_str()));
            }
            assert_eq!(serde_json::from_slice::<ImportProof>(&raw).unwrap(),proof);
            assert_eq!(serde_json::from_value::<ImportProof>(value).unwrap(),proof);
        }
    }
}

#[test]
fn admission04_timestamp_decode_rejects_missing_negative_fractional_and_lossy_values() {
    let (_temp,id,mark)=mark_fixture();
    let proof=ImportProof::receipt_mark_for_test(id,mark);
    for bad in [
        json!(-1),json!(1.5),json!(true),Value::Null,json!(""),json!("01"),
        json!("+1"),json!("-1"),json!("1.0"),json!("1e3"),json!(" 1"),
        json!("340282366920938463463374607431768211456"),
    ] {
        let mut value=serde_json::to_value(&proof).unwrap();
        value["receipts"]["files"]["fixture.json"]["modifiedNanos"]=bad;
        assert!(serde_json::from_value::<ImportProof>(value).is_err());
    }
    let mut missing=serde_json::to_value(&proof).unwrap();
    missing["receipts"]["files"]["fixture.json"].as_object_mut().unwrap()
        .remove("modifiedNanos");
    assert!(serde_json::from_value::<ImportProof>(missing).is_err());
    let raw=serde_json::to_string(&proof).unwrap();
    let numeric=serde_json::from_str::<Value>(&raw).unwrap()
        ["receipts"]["files"]["fixture.json"]["modifiedNanos"].to_string();
    let lossy=raw.replace(
        &format!("\"modifiedNanos\":{numeric}"),
        "\"modifiedNanos\":18446744073709551616",
    );
    assert_ne!(lossy,raw);
    assert!(serde_json::from_str::<ImportProof>(&lossy).is_err());
}

#[test]
fn admission04_actual_store_reopens_after_schema_two_import_and_schema_one_roundtrip() {
    for mode in ["missing-root","empty-root","clear","pending","lock"] {
        let mut fixture=Fixture::with_caretaker(
            json!({"types":[6],"wait_seconds":121}),mode,
            Some(caretaker(json!({"daily_state":"done"}))),true,
        );
        let raw=fs::read(&fixture.store.path).unwrap();
        let document=decode(Some(&raw)).unwrap();
        assert!(document.stonedun_import.as_ref().unwrap().has_caretaker_provenance());
        let reopened=Store::new(fixture.store.path.clone());
        let snapshot=reopened.snapshot().unwrap();
        assert_eq!(snapshot.revision.as_deref(),Some(fixture.revision.as_str()));
        assert_eq!(snapshot.params["stonedun"]["star_full"],true);
        let saved=fixture.store.update(Some(&fixture.revision),|document|{
            let mut proof=serde_json::to_value(document.stonedun_import.as_ref().unwrap()).unwrap();
            proof["schema"]=json!(1);
            proof.as_object_mut().unwrap().remove("caretaker");
            document.stonedun_import=Some(serde_json::from_value(proof).unwrap());
            Ok(())
        }).unwrap();
        fixture.revision=saved.revision.unwrap();
        let raw=fs::read(&fixture.store.path).unwrap();
        let document=decode(Some(&raw)).unwrap();
        assert!(!document.stonedun_import.as_ref().unwrap().has_caretaker_provenance());
        assert_eq!(reopened.snapshot().unwrap().revision.as_deref(),Some(fixture.revision.as_str()));
        let original=fixture.load().unwrap();
        assert_eq!(original.options().wait_seconds(),121);
        assert!(fixture.bind(&original).is_err());
        original.check_result_custody().unwrap();
    }
}

struct FinalTargetHook;
impl Drop for FinalTargetHook {
    fn drop(&mut self) {
        import::FINAL_TARGET_CHECK_HOOK.with(|slot|{ slot.borrow_mut().take(); });
    }
}

fn final_target_hook(hook: impl FnOnce()+'static) -> FinalTargetHook {
    import::FINAL_TARGET_CHECK_HOOK.with(|slot|{
        assert!(slot.borrow_mut().replace(Box::new(hook)).is_none());
    });
    FinalTargetHook
}

fn final_target_hook_consumed() {
    import::FINAL_TARGET_CHECK_HOOK.with(|slot|assert!(slot.borrow().is_none()));
}

fn next_source(fixture: &Fixture) -> PathBuf {
    let source=fixture.root.path().join("next-import");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),b"{\"stonedun\":{}}").unwrap();
    write_caretaker(&source,&caretaker(json!({"daily_state":"done"})));
    source
}

#[test]
fn admission04_actual_final_new_target_stage_catches_prior_absent_lock_and_reserved_state() {
    let fixture=Fixture::with_caretaker(
        json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done"}))),false,
    );
    let next=next_source(&fixture);
    let protected=fs::read(&fixture.store.path).unwrap();
    let next_before=source_tree(&next);
    let previous_source=fixture.source.clone();
    let writer=std::rc::Rc::new(std::cell::RefCell::new(None::<File>));
    let original_writer=writer.clone();
    let observed=std::rc::Rc::new(std::cell::RefCell::new(None::<Vec<u8>>));
    let original_observed=observed.clone();
    let _hook=final_target_hook(move||{
        let lock=OpenOptions::new().read(true).write(true).create_new(true)
            .open(previous_source.join("unattended.lock")).unwrap();
        fs2::FileExt::try_lock_exclusive(&lock).unwrap();
        write_caretaker(&previous_source,&caretaker(json!({"daily_state":"reserved"})));
        *original_writer.borrow_mut()=Some(lock);
        *original_observed.borrow_mut()=Some(
            fs::read(previous_source.join("unattended.json")).unwrap(),
        );
    });
    assert!(fixture.store.import_folder(Some(&fixture.revision),&next).is_err());
    final_target_hook_consumed();
    assert!(writer.borrow().is_some());
    assert_eq!(fs::read(&fixture.store.path).unwrap(),protected);
    assert_eq!(fs::read(fixture.source.join("unattended.json")).unwrap(),
        *observed.borrow().as_ref().unwrap());
    assert_eq!(source_tree(&next),next_before);
    drop(writer.borrow_mut().take());
    assert!(fixture.source.join("unattended.lock").is_file());
    let external=source_tree(&fixture.source);
    assert!(fixture.store.import_folder(Some(&fixture.revision),&next).is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(),protected);
    assert_eq!(source_tree(&fixture.source),external);
}

#[test]
fn admission04_actual_final_new_target_stage_catches_prior_caretaker_change_without_lock() {
    let fixture=Fixture::with_caretaker(
        json!({}),"empty-root",Some(caretaker(json!({"daily_state":"done"}))),false,
    );
    let next=next_source(&fixture);
    let protected=fs::read(&fixture.store.path).unwrap();
    let previous_source=fixture.source.clone();
    let _hook=final_target_hook(move||{
        write_caretaker(&previous_source,&caretaker(json!({"daily_blocked":{"stonedun":"late-unknown"}})));
    });
    assert!(fixture.store.import_folder(Some(&fixture.revision),&next).is_err());
    final_target_hook_consumed();
    assert_eq!(fs::read(&fixture.store.path).unwrap(),protected);
    let external=source_tree(&fixture.source);
    assert!(!fixture.source.join("unattended.lock").exists());
    assert!(fixture.store.import_folder(Some(&fixture.revision),&next).is_err());
    assert_eq!(fs::read(&fixture.store.path).unwrap(),protected);
    assert_eq!(source_tree(&fixture.source),external);
}

#[test]
fn admission04_actual_final_new_target_stage_preserves_external_protected_file_changes() {
    for fault in ["edit","delete","replace-equal"] {
        let fixture=Fixture::new(json!({}),"clear");
        let next=next_source(&fixture);
        let protected=fs::read(&fixture.store.path).unwrap();
        let source_before=source_tree(&fixture.source);
        let path=fixture.store.path.clone();
        let previous=fixture.root.path().join("original-protected-at-final");
        let old=protected.clone();
        let changed=std::rc::Rc::new(std::cell::Cell::new(false));
        let hook_changed=changed.clone();
        let _hook=final_target_hook(move||{
            match fault {
                "edit"=>fs::write(&path,b"external-final-settings-edit").unwrap(),
                "delete"=>fs::remove_file(&path).unwrap(),
                _=>{
                    fs::rename(&path,&previous).unwrap();
                    fs::write(&path,&old).unwrap();
                },
            }
            hook_changed.set(true);
        });
        assert!(fixture.store.import_folder(Some(&fixture.revision),&next).is_err(),"{fault}");
        final_target_hook_consumed();
        assert!(changed.get());
        match fault {
            "edit"=>assert_eq!(fs::read(&fixture.store.path).unwrap(),b"external-final-settings-edit"),
            "delete"=>assert!(!fixture.store.path.exists()),
            _=>assert_eq!(fs::read(&fixture.store.path).unwrap(),protected),
        }
        assert_eq!(source_tree(&fixture.source),source_before);
    }
}

#[test]
fn admission04_actual_final_new_target_change_is_still_refused_before_prior_commit() {
    let fixture=Fixture::new(json!({}),"clear");
    let next=next_source(&fixture);
    let protected=fs::read(&fixture.store.path).unwrap();
    let source_before=source_tree(&fixture.source);
    let changed=next.clone();
    let _hook=final_target_hook(move||{
        fs::write(changed.join("task_params.json"),b"{\"stonedun\":{\"max_sweep\":0}}").unwrap();
    });
    assert!(fixture.store.import_folder(Some(&fixture.revision),&next).is_err());
    final_target_hook_consumed();
    assert_eq!(fs::read(&fixture.store.path).unwrap(),protected);
    assert_eq!(source_tree(&fixture.source),source_before);
    assert_eq!(fs::read(next.join("task_params.json")).unwrap(),
        b"{\"stonedun\":{\"max_sweep\":0}}");
}

#[test]
fn admission04_actual_final_hook_runs_only_after_import_merge_and_new_target_capture() {
    let mut fixture=Fixture::new(json!({"types":[6],"wait_seconds":121}),"clear");
    let old=fixture.load().unwrap();
    let next=next_source(&fixture);
    let previous_bytes=fs::read(&fixture.store.path).unwrap();
    let path=fixture.store.path.clone();
    let entered=std::rc::Rc::new(std::cell::Cell::new(false));
    let hook_entered=entered.clone();
    let _hook=final_target_hook(move||{
        assert_eq!(fs::read(&path).unwrap(),previous_bytes);
        hook_entered.set(true);
    });
    let saved=fixture.store.import_folder(Some(&fixture.revision),&next).unwrap();
    final_target_hook_consumed();
    assert!(entered.get());
    fixture.revision=saved.revision.unwrap();
    assert!(old.recheck_current().is_err());
    old.check_result_custody().unwrap();
    assert_eq!(fixture.store.legacy_source().unwrap().unwrap(),next.canonicalize().unwrap());
    assert!(Store::new(fixture.store.path.clone()).snapshot().is_ok());
}
