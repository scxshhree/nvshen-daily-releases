use super::*;
use serde_json::{json, Value};

const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NOW: i64 = 1793621877;

fn keys(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

#[cfg(windows)]
fn imported(params:Value)->(tempfile::TempDir,tempfile::TempDir,Store,crate::settings::Snapshot){imported_with_original_lock(params,false)}

#[cfg(windows)]
fn imported_with_original_lock(
    params: Value,
    seed_original_lock: bool,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Store,
    crate::settings::Snapshot,
) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    if seed_original_lock {std::fs::write(source.path().join("unattended.lock"),b"").unwrap();}
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&params).unwrap(),
    )
    .unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    (source, destination, store, saved)
}

#[cfg(windows)]
fn load(store: &Store, saved: &crate::settings::Snapshot, folder: &Path) -> ExecutionAdmission {
    ExecutionAdmission::load(
        store,
        saved.revision.as_deref(),
        &folder.join("free-rewards-v1.sqlite3"),
    )
    .unwrap()
}

#[cfg(windows)]
#[test]
fn standalone_local_donation_holds_original_workspace_lock_and_refuses_its_replacement() {
    use fs2::FileExt;
    use std::fs::{self, OpenOptions};

    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("settings.protected"));
    let saved = store.create_local_workspace(None).unwrap();
    let saved = store
        .save_task(
            saved.revision.as_deref(),
            "donate",
            json!({"do_donate":true,"claim":false}),
        )
        .unwrap();
    let original = load(&store, &saved, folder.path());
    let selected = original.select(&keys(&["donate"])).unwrap();
    let role = crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let identity = crate::spending::identity("fixture", "gjx", role.rid, &role.server_id).unwrap();
    let source = original.reward_admission().legacy_source.as_ref().unwrap();
    let lock = source.join("unattended.lock");
    let ledger = source.join("diamond_spending.sqlite3");
    let competing = OpenOptions::new().read(true).write(true).open(&lock).unwrap();

    FileExt::try_lock_exclusive(&competing).unwrap();
    assert!(original.prepare_economic_for_role(&selected, &identity, &role).is_err());
    assert!(!ledger.exists());
    FileExt::unlock(&competing).unwrap();
    let admitted = original
        .prepare_economic_for_role(&selected, &identity, &role)
        .unwrap()
        .unwrap();
    assert!(FileExt::try_lock_exclusive(&competing).is_err());
    assert!(admitted
        .recheck_before_reservation(&original, &selected, &identity, EconomicTask::Donation)
        .is_ok());
    drop(admitted);
    drop(competing);

    let moved = source.join("original-unattended.lock");
    fs::rename(&lock, &moved).unwrap();
    assert!(original.prepare_economic_for_role(&selected, &identity, &role).is_err());
    assert!(!lock.exists());
    fs::write(&lock, []).unwrap();
    assert!(original.prepare_economic_for_role(&selected, &identity, &role).is_err());
    assert!(fs::read(&lock).unwrap().is_empty());
    assert!(fs::read(&moved).unwrap().is_empty());
    assert!(!ledger.exists());
}

#[test]
fn missing_store_keeps_private_defaults_and_an_equipment_preview_writes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("absent.protected"));
    let admission =
        ExecutionAdmission::load(&store, None, &folder.path().join("free-rewards-v1.sqlite3"))
            .unwrap();
    let selection = admission.select(&keys(&["equipmake"])).unwrap();
    let request = selection.request(EconomicTask::EquipmentDaily).unwrap();
    assert!(!request.requests_mutation());
    assert!(request.requires_inspection());
    assert!(admission
        .prepare_economic(&selection, ID)
        .unwrap()
        .is_none());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    assert!(admission.select(&keys(&["donate"])).is_err());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn the_reward_path_contract_is_not_an_economic_path_argument() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("absent.protected"));
    for name in ["diamond_spending.sqlite3", "other.sqlite3", ""] {
        assert!(ExecutionAdmission::load(&store, None, &folder.path().join(name)).is_err());
    }
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn daily_dungeon_lobby_derives_endless_participation_without_changing_saved_options() {
    let params = json!({"endless2":{"daily_only":false,"resume_only":true,"dry_run":false,
        "formation":3,"want":4,"wait_seconds":400,"battle_speed":2}});
    let (source, destination, store, saved) = imported(params.clone());
    let path = source.path().join("task_params.json");
    let before = std::fs::read(&path).unwrap();
    let standard = load(&store, &saved, destination.path());
    assert_eq!(standard.endless2_options().unwrap().mode, crate::endless2::Mode::Resume);
    let options = standard.clone().for_daily_dungeon_lobby().endless2_options().unwrap();
    assert_eq!(options.mode, crate::endless2::Mode::Daily);
    assert_eq!(options.saved(), &params["endless2"]);
    assert_eq!((options.formation, options.want, options.speed), (3, 4, 2));
    assert_eq!(standard.endless2_options().unwrap().mode, crate::endless2::Mode::Resume);
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert_eq!(store.snapshot().unwrap().revision, saved.revision);
}

#[test]
fn task_selection_never_enables_a_task_or_silently_accepts_fast_alias_rows() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("absent.protected"));
    let admission =
        ExecutionAdmission::load(&store, None, &folder.path().join("free-rewards-v1.sqlite3"))
            .unwrap();
    assert!(admission
        .select(&keys(&["sign", "resources"]))
        .unwrap()
        .is_empty());
    assert!(admission.select(&keys(&["donate", "donate"])).is_err());
    for key in ["fx_guilddonate", "fx_equip"] {
        assert!(admission.select(&keys(&[key])).is_err());
    }
    assert!(crate::tasks::ENABLED.contains(&"donate"));
    assert!(!crate::receipts::TASKS.contains(&"donate"));
    assert!(crate::tasks::ENABLED.contains(&"equipmake"));
    for key in ["fx_guilddonate", "fx_equip"] {
        assert!(!crate::tasks::ENABLED.contains(&key));
    }
    for key in ["equipmake", "fx_guilddonate", "fx_equip"] {
        assert!(!crate::receipts::TASKS.contains(&key));
    }
}

#[cfg(windows)]
#[test]
fn standalone_and_batch_use_identical_original_rows_not_public_defaults() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"donate":true,"types":[1],"claim":false,"dry_run":false},
        "equipmake":{"base_id":40402,"num":1,"times":1,"one_key":false,"dry_run":false}
    }));
    let original = std::fs::read(source.path().join("task_params.json")).unwrap();
    let admission = load(&store, &saved, destination.path());
    assert_eq!(
        admission.reward_admission().params["donate"]["do_donate"],
        false
    );
    let selected = keys(&["donate", "equipmake"]);
    let one = crate::login::service::select_economic_tasks(&admission, &selected).unwrap();
    let batch = crate::batch::select_economic_tasks(&admission, &selected).unwrap();
    let (EconomicRequest::Donation(a), EconomicRequest::Donation(b)) = (
        one.request(EconomicTask::Donation).unwrap(),
        batch.request(EconomicTask::Donation).unwrap(),
    ) else {
        panic!("donation options missing")
    };
    assert_eq!(a, b);
    assert!(a.requests_coin_donation());
    assert!(!a.requests_box_claims());
    let (EconomicRequest::Equipment(a), EconomicRequest::Equipment(b)) = (
        one.request(EconomicTask::EquipmentDaily).unwrap(),
        batch.request(EconomicTask::EquipmentDaily).unwrap(),
    ) else {
        panic!("equipment options missing")
    };
    assert_eq!(a, b);
    assert_eq!(a.requested_base_id(), 40402);
    assert!(a.requests_synthesis());
    assert_eq!(
        std::fs::read(source.path().join("task_params.json")).unwrap(),
        original
    );
}

#[cfg(windows)]
#[test]
fn empty_types_disabled_flags_and_dry_paths_keep_inspection_without_admission_writes() {
    for row in [
        json!({"donate":true,"types":[],"claim":false}),
        json!({"do_donate":false,"claim":false}),
        json!({"donate":true,"claim":true,"dry_run":true}),
    ] {
        let (source, destination, store, saved) = imported(json!({"donate":row}));
        let admission = load(&store, &saved, destination.path());
        let selected = admission.select(&keys(&["donate"])).unwrap();
        let request = selected.request(EconomicTask::Donation).unwrap();
        assert!(request.requires_inspection());
        assert!(!request.requests_mutation());
        assert!(admission.prepare_economic(&selected, ID).unwrap().is_none());
        assert!(!source.path().join("unattended.lock").exists());
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
    }
}

#[cfg(windows)]
#[test]
fn hidden_invalid_options_are_lazy_but_cannot_be_erased_on_selection() {
    let (_source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":false,"donate":"bad","claim":false},
        "equipmake":{"num":0,"one_key":true}
    }));
    let admission = load(&store, &saved, destination.path());
    assert!(admission.select(&keys(&["sign"])).unwrap().is_empty());
    for selected in [keys(&["donate"]), keys(&["equipmake"])] {
        assert!(crate::login::service::select_economic_tasks(&admission, &selected).is_err());
        assert!(crate::batch::select_economic_tasks(&admission, &selected).is_err());
    }
}

#[cfg(windows)]
#[test]
fn explicit_current_false_wins_a_valid_alias_but_never_hides_paid_types() {
    let (_source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":false,"donate":true,"types":[1],"claim":false}
    }));
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    let EconomicRequest::Donation(options) = selected.request(EconomicTask::Donation).unwrap()
    else {
        panic!("missing donation")
    };
    assert!(!options.requested_donation());
    assert!(!options.requests_coin_donation());
    for row in [
        json!({"do_donate":false,"types":[2]}),
        json!({"types":[true]}),
    ] {
        let (_source, destination, store, saved) = imported(json!({"donate":row}));
        let admission = load(&store, &saved, destination.path());
        assert!(admission.select(&keys(&["donate"])).is_err());
    }
}

#[cfg(windows)]
#[test]
fn original_nonobject_economic_rows_are_not_replaced_by_public_defaults() {
    for row in [Value::Null, json!(false), json!([1]), json!("bad")] {
        let (_source, destination, store, saved) = imported(json!({
            "donate":row,"equipmake":row
        }));
        let admission = load(&store, &saved, destination.path());
        assert!(admission.select(&keys(&["donate"])).is_err());
        assert!(admission.select(&keys(&["equipmake"])).is_err());
    }
}

#[cfg(windows)]
#[test]
fn zero_equipment_bounds_precede_root_membership_without_hiding_one_key() {
    let (source, destination, store, saved) = imported(json!({
        "equipmake":{"base_id":40103,"num":0,"times":1,"dry_run":false,"one_key":false}
    }));
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["equipmake"])).unwrap();
    let request = selected.request(EconomicTask::EquipmentDaily).unwrap();
    assert!(!request.requests_mutation());
    assert!(!request.requires_inspection());
    assert!(admission.prepare_economic(&selected, ID).unwrap().is_none());
    assert!(!source.path().join("unattended.lock").exists());
}

#[cfg(windows)]
#[test]
fn the_original_economic_path_is_independent_of_the_new_reward_directory() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let admission = load(&store, &saved, destination.path());
    assert_eq!(
        admission.original_economic_path().unwrap(),
        source
            .path()
            .canonicalize()
            .unwrap()
            .join("diamond_spending.sqlite3")
    );
    assert_ne!(
        admission.original_economic_path().unwrap(),
        admission
            .reward_admission()
            .journal_path
            .with_file_name("diamond_spending.sqlite3")
    );
    let selected = admission.select(&keys(&["donate"])).unwrap();
    let held = admission.prepare_economic(&selected, ID).unwrap().unwrap();
    assert!(held
        .recheck_before_reservation(&admission, &selected, ID, EconomicTask::Donation)
        .is_ok());
    assert!(!admission.original_economic_path().unwrap().exists());
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
}

#[cfg(windows)]
fn copied_store_file(original: &Path) -> (tempfile::TempDir, Store) {
    let destination = tempfile::tempdir().unwrap();
    let copy = destination.path().join("settings.protected");
    std::fs::copy(original, &copy).unwrap();
    assert_eq!(
        std::fs::read(original).unwrap(),
        std::fs::read(&copy).unwrap()
    );
    let store = Store::new(copy);
    (destination, store)
}

#[test]
fn independent_loads_cannot_exchange_preview_selections_even_at_the_same_store_path() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path().join("absent.protected"));
    let path = folder.path().join("free-rewards-v1.sqlite3");
    let original = ExecutionAdmission::load(&store, None, &path).unwrap();
    let independent = ExecutionAdmission::load(&store, None, &path).unwrap();
    let selected = original.select(&keys(&["equipmake"])).unwrap();
    let copy = original.clone();
    let selected_copy = selected.clone();
    assert!(copy.recheck_selected_settings(&selected_copy).is_ok());
    assert!(copy.prepare_economic(&selected_copy, ID).unwrap().is_none());
    assert!(independent.recheck_selected_settings(&selected).is_err());
    assert!(independent.prepare_economic(&selected, ID).is_err());
    let independent_selection = independent.select(&keys(&["equipmake"])).unwrap();
    assert!(original
        .recheck_selected_settings(&independent_selection)
        .is_err());
    assert!(original
        .prepare_economic(&independent_selection, ID)
        .is_err());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn held_admission_and_normal_clones_keep_the_same_private_origin() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    let copy = admission.clone();
    let selected_copy = selected.clone();
    let held = admission.prepare_economic(&selected, ID).unwrap().unwrap();
    drop(admission);
    drop(selected);
    drop(store);
    assert!(copy.recheck_selected_settings(&selected_copy).is_ok());
    assert!(held.recheck_settings().is_ok());
    assert!(held
        .recheck_before_reservation(&copy, &selected_copy, ID, EconomicTask::Donation,)
        .is_ok());
    assert!(held
        .recheck_before_native_reads(&copy, &selected_copy, ID, EconomicTask::Donation,)
        .is_ok());
    assert!(!source.path().join("diamond_spending.sqlite3").exists());
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn copied_store_selections_and_held_contexts_are_foreign_before_any_settings_drift() {
    let (source, destination_a, store_a, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let (destination_b, store_b) =
        copied_store_file(&destination_a.path().join("settings.protected"));
    let a = load(&store_a, &saved, destination_a.path());
    let b = load(&store_b, &saved, destination_b.path());
    let selected_a = a.select(&keys(&["donate"])).unwrap();
    let selected_b = b.select(&keys(&["donate"])).unwrap();
    assert_eq!(a.settings_revision(), b.settings_revision());
    assert_eq!(a.reward.legacy_source, b.reward.legacy_source);
    assert!(a.recheck_selected_settings(&selected_b).is_err());
    assert!(b.recheck_selected_settings(&selected_a).is_err());
    assert!(a.prepare_economic(&selected_b, ID).is_err());
    assert!(b.prepare_economic(&selected_a, ID).is_err());
    assert!(!source.path().join("unattended.lock").exists());
    let held = a.prepare_economic(&selected_a, ID).unwrap().unwrap();
    assert!(held
        .recheck_before_reservation(&a, &selected_a, ID, EconomicTask::Donation,)
        .is_ok());
    assert!(held
        .recheck_before_native_reads(&a, &selected_a, ID, EconomicTask::Donation,)
        .is_ok());
    for (admission, selected) in [(&b, &selected_b), (&b, &selected_a), (&a, &selected_b)] {
        assert!(held
            .recheck_before_reservation(admission, selected, ID, EconomicTask::Donation,)
            .is_err());
        assert!(held
            .recheck_before_native_reads(admission, selected, ID, EconomicTask::Donation,)
            .is_err());
    }
    assert!(!source.path().join("diamond_spending.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn copied_store_cannot_hide_save_to_disable_in_the_held_original_store() {
    let (source, destination_a, store_a, saved) = imported_with_original_lock(json!({
        "donate":{"do_donate":true,"claim":false}
    }),true);
    let (destination_b, store_b) =
        copied_store_file(&destination_a.path().join("settings.protected"));
    let a = load(&store_a, &saved, destination_a.path());
    let b = load(&store_b, &saved, destination_b.path());
    let selected_a = a.select(&keys(&["donate"])).unwrap();
    let selected_b = b.select(&keys(&["donate"])).unwrap();
    let held = a.prepare_economic(&selected_a, ID).unwrap().unwrap();
    let later = store_a
        .save_task(
            saved.revision.as_deref(),
            "donate",
            json!({"do_donate":false}),
        )
        .unwrap();
    assert_ne!(later.revision, saved.revision);
    assert!(a.recheck_selected_settings(&selected_a).is_err());
    assert!(b.recheck_selected_settings(&selected_b).is_ok());
    assert!(held.recheck_settings().is_err());
    for (admission, selected) in [(&a, &selected_a), (&b, &selected_a), (&b, &selected_b)] {
        assert!(held
            .recheck_before_reservation(admission, selected, ID, EconomicTask::Donation,)
            .is_err());
        assert!(held
            .recheck_before_native_reads(admission, selected, ID, EconomicTask::Donation,)
            .is_err());
    }
    assert!(!source.path().join("diamond_spending.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn copied_store_cannot_hide_a_corrupt_or_deleted_original_store() {
    for delete_original in [false, true] {
        let (source, destination_a, store_a, saved) = imported(json!({
            "donate":{"do_donate":true,"claim":false}
        }));
        let original = destination_a.path().join("settings.protected");
        let (destination_b, store_b) = copied_store_file(&original);
        let a = load(&store_a, &saved, destination_a.path());
        let b = load(&store_b, &saved, destination_b.path());
        let selected_a = a.select(&keys(&["donate"])).unwrap();
        let selected_b = b.select(&keys(&["donate"])).unwrap();
        let held = a.prepare_economic(&selected_a, ID).unwrap().unwrap();
        if delete_original {
            std::fs::remove_file(&original).unwrap();
        } else {
            std::fs::write(&original, b"corrupt-original-settings").unwrap();
        }
        assert!(a.recheck_selected_settings(&selected_a).is_err());
        assert!(b.recheck_selected_settings(&selected_b).is_ok());
        assert!(held.recheck_settings().is_err());
        for (admission, selected) in [(&a, &selected_a), (&b, &selected_a), (&b, &selected_b)] {
            assert!(held
                .recheck_before_reservation(admission, selected, ID, EconomicTask::Donation,)
                .is_err());
            assert!(held
                .recheck_before_native_reads(admission, selected, ID, EconomicTask::Donation,)
                .is_err());
        }
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
    }
}

#[cfg(windows)]
#[test]
fn held_admission_retains_and_rechecks_the_original_store_without_its_wrapper() {
    let (_source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    let held = admission.prepare_economic(&selected, ID).unwrap().unwrap();
    drop(admission);
    drop(selected);
    drop(store);
    assert!(held.recheck_settings().is_ok());
    std::fs::write(
        destination.path().join("settings.protected"),
        b"corrupt-original-settings",
    )
    .unwrap();
    assert!(held.recheck_settings().is_err());
}

#[cfg(windows)]
#[test]
fn a_malformed_original_database_refuses_without_creating_or_switching_journals() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let path = source.path().join("diamond_spending.sqlite3");
    std::fs::write(&path, b"not-a-sqlite-database").unwrap();
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    assert!(admission.prepare_economic(&selected, ID).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"not-a-sqlite-database");
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    assert!(!destination.path().join("diamond_spending.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn settings_revision_and_opaque_clone_cannot_relabel_an_old_selection() {
    let (_source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let old = load(&store, &saved, destination.path());
    let selected = old.select(&keys(&["donate"])).unwrap();
    let copy = old.clone();
    assert!(copy.recheck_selected_settings(&selected).is_ok());
    let later = store
        .save_task(
            saved.revision.as_deref(),
            "donate",
            json!({"do_donate":false}),
        )
        .unwrap();
    let fresh = load(&store, &later, destination.path());
    assert!(old.select(&keys(&["donate"])).is_err());
    assert!(fresh.prepare_economic(&selected, ID).is_err());
    assert!(old.prepare_economic(&selected, ID).is_err());
}

#[cfg(windows)]
#[test]
fn legacy_alias_fences_and_changed_stamps_are_checked_before_native_reads() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let path = source.path().join("unattended.json");
    let raw = json!({"schema":1,"enabled":false,"roles":{(ID):{
        "daily_state":"done","daily_day":"2020-01-01","daily_blocked":{"fx_guilddonate":"unknown"}
    }}})
    .to_string();
    std::fs::write(&path, &raw).unwrap();
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    assert!(admission.prepare_economic(&selected, ID).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), raw.as_bytes());
    std::fs::write(&path, br#"{"schema":1,"enabled":false,"roles":{}}"#).unwrap();
    let held = admission.prepare_economic(&selected, ID).unwrap().unwrap();
    assert!(held
        .recheck_before_native_reads(&admission, &selected, "foreign", EconomicTask::Donation)
        .is_err());
    assert!(held
        .recheck_before_native_reads(&admission, &selected, ID, EconomicTask::EquipmentDaily)
        .is_err());
    std::fs::write(&path, b"{changed-original-record").unwrap();
    assert!(crate::login::service::recheck_economic_before_native_reads(
        &admission,
        &selected,
        Some(&held),
        ID,
        EconomicTask::Donation,
    )
    .is_err());
}

#[cfg(windows)]
#[test]
fn standalone_pre_read_check_requires_a_held_write_guard_but_rechecks_dry_settings() {
    let (_source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false}
    }));
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    assert!(crate::login::service::recheck_economic_before_native_reads(
        &admission,
        &selected,
        None,
        ID,
        EconomicTask::Donation,
    )
    .is_err());
    let later = store
        .save_task(saved.revision.as_deref(), "donate", json!({"dry_run":true}))
        .unwrap();
    let preview = load(&store, &later, destination.path());
    let selected = preview.select(&keys(&["donate"])).unwrap();
    assert!(crate::login::service::recheck_economic_before_native_reads(
        &preview,
        &selected,
        None,
        ID,
        EconomicTask::Donation,
    )
    .is_ok());
    store
        .save_task(later.revision.as_deref(), "donate", json!({"claim":true}))
        .unwrap();
    assert!(crate::login::service::recheck_economic_before_native_reads(
        &preview,
        &selected,
        None,
        ID,
        EconomicTask::Donation,
    )
    .is_err());
}

#[cfg(windows)]
#[test]
fn the_callers_own_pending_row_is_not_misread_as_clear_admission_after_preparation() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":false},
        "equipmake":{"dry_run":false,"num":1,"times":1,"one_key":false}
    }));
    let admission = load(&store, &saved, destination.path());
    let selected = admission.select(&keys(&["donate"])).unwrap();
    let held = admission.prepare_economic(&selected, ID).unwrap().unwrap();
    let role = crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 70,
    };
    let revisions =
        crate::economic::Revisions::new(&"b".repeat(64), admission.revision.as_deref(), None)
            .unwrap();
    let quote = crate::economic::Quote::donation(
        &role,
        crate::economic::Guild::new(9, "ns_300").unwrap(),
        NOW,
        revisions,
        &json!({"fixture":"before"}),
    )
    .unwrap();
    let mut permit = held.journal().reserve(quote).unwrap();
    permit.prepare_send(NOW).unwrap();
    assert!(held
        .recheck_before_reservation(&admission, &selected, ID, EconomicTask::Donation)
        .is_err());
    assert!(held
        .recheck_before_native_reads(&admission, &selected, ID, EconomicTask::Donation)
        .is_ok());
    let other = admission.select(&keys(&["equipmake"])).unwrap();
    assert!(admission.prepare_economic(&other, ID).is_err());
    drop(permit);
    assert_eq!(held.journal().pending().unwrap().len(), 1);
    assert!(source.path().join("diamond_spending.sqlite3").exists());
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
}
