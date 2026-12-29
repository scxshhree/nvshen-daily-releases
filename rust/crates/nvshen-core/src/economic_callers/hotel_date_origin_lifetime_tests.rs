use super::*;
use crate::{
    settings::{Snapshot, Store},
    transport::hotel_date::public38_fixture::{Harness, Scenario},
};
use serde_json::{json, Value};

fn imported(row: Value, care: bool) -> (tempfile::TempDir, tempfile::TempDir, Store, Snapshot) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"date":row})).unwrap(),
    )
    .unwrap();
    if care {
        std::fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&crate::care::defaults()).unwrap(),
        )
        .unwrap();
    }
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    (source, destination, store, saved)
}

fn load(store: &Store, saved: &Snapshot, destination: &Path) -> ExecutionAdmission {
    ExecutionAdmission::load(
        store,
        saved.revision.as_deref(),
        &destination.join("free-rewards-v1.sqlite3"),
    )
    .unwrap()
}

fn append_space(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    bytes.push(b' ');
    std::fs::write(path, bytes).unwrap();
}

fn no_journals(source: &Path, destination: &Path) {
    for name in ["free-rewards-v1.sqlite3", "run-history-v1.sqlite3"] {
        assert!(!destination.join(name).exists());
    }
    assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[test]
fn date_origin_lifetime_byte_only_drift_before_first_options_and_preflight_is_rejected() {
    for fault in ["params", "care", "care-removed", "care-created"] {
        let (source, destination, store, saved) =
            imported(json!({"times":1,"dry_run":false}), fault != "care-created");
        let original = load(&store, &saved, destination.path());
        let protected = std::fs::read(destination.path().join("settings.protected")).unwrap();
        match fault {
            "params" => append_space(&source.path().join("task_params.json")),
            "care" => append_space(&source.path().join("unattended_settings.json")),
            "care-removed" => {
                std::fs::remove_file(source.path().join("unattended_settings.json")).unwrap();
            }
            "care-created" => {
                std::fs::write(source.path().join("unattended_settings.json"), b"{}").unwrap();
            }
            _ => unreachable!(),
        }
        assert!(original.hotel_date_options().is_err(), "{fault}");
        assert!(
            original
                .hotel_date_public_preflight("fixture", "gjx", 7, "ns_300")
                .is_err(),
            "{fault}"
        );
        assert_eq!(
            std::fs::read(destination.path().join("settings.protected")).unwrap(),
            protected,
        );
        assert!(!source.path().join("unattended.lock").exists(), "{fault}");
        no_journals(source.path(), destination.path());
    }
}

#[test]
fn date_origin_lifetime_clones_reuse_the_captured_row_and_never_rebaseline_source() {
    let row = json!({"times":0,"skip":false,"dry_run":false,"partner":0,
        "tiers":[
            {"id":"first","plot":104,"times":1,"dia":200},
            {"id":"zero","plot":103,"times":0},
            {"id":"last","plot":103,"times":2,"dia":200},
        ],"opaque":{"future":7}});
    let (source, destination, store, saved) = imported(row.clone(), true);
    let original = load(&store, &saved, destination.path());
    let cloned = original.clone();
    let baseline = original.hotel_date_original().unwrap().evidence();
    assert_eq!(baseline["row"], row);
    assert_eq!(cloned.hotel_date_original().unwrap().evidence(), baseline);
    assert!(Arc::ptr_eq(&original.origin, &cloned.origin));
    let plan = cloned.hotel_date_options().unwrap();
    assert!(!plan.dry && !plan.skip);
    assert_eq!(plan.requested, 0);
    assert_eq!(
        plan.tiers.iter().map(|tier| tier.plot).collect::<Vec<_>>(),
        [104, 103]
    );
    assert_eq!(
        plan.tiers.iter().map(|tier| tier.times).collect::<Vec<_>>(),
        [1, 2]
    );
    append_space(&source.path().join("task_params.json"));
    for admission in [&original, &cloned] {
        assert!(admission.hotel_date_original().is_err());
        assert!(admission.hotel_date_options().is_err());
        assert!(admission
            .hotel_date_public_preflight("fixture", "gjx", 7, "ns_300")
            .is_err());
    }
    assert_eq!(
        original.origin.hotel_date.as_ref().unwrap().evidence(),
        baseline
    );
    assert_eq!(
        cloned.origin.hotel_date.as_ref().unwrap().evidence(),
        baseline
    );
    no_journals(source.path(), destination.path());
}

#[test]
fn date_origin_lifetime_malformed_unselected_rows_are_deferred_without_side_effects() {
    for row in [
        Value::Null,
        json!({"times":true}),
        json!({"skip":null}),
        json!({"tiers":[{"plot":103,"times":1,"path":[1]}]}),
    ] {
        let (source, destination, store, saved) = imported(row, false);
        let bytes = std::fs::read(source.path().join("task_params.json")).unwrap();
        let protected = std::fs::read(destination.path().join("settings.protected")).unwrap();
        let original = load(&store, &saved, destination.path());
        assert!(original
            .select(&["sign".into(), "resources".into()])
            .unwrap()
            .is_empty());
        assert!(original.hotel_date_options().is_err());
        assert_eq!(
            std::fs::read(source.path().join("task_params.json")).unwrap(),
            bytes
        );
        assert_eq!(
            std::fs::read(destination.path().join("settings.protected")).unwrap(),
            protected,
        );
        assert!(!source.path().join("unattended.lock").exists());
        no_journals(source.path(), destination.path());
    }
}

#[test]
fn date_origin_lifetime_restored_bytes_require_explicit_reread_and_fresh_admission() {
    let (source, destination, store, saved) = imported(json!({"times":0,"skip":false}), false);
    let path = source.path().join("task_params.json");
    let bytes = std::fs::read(&path).unwrap();
    let imported_time = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, b"{}").unwrap();
    let original = load(&store, &saved, destination.path());
    assert!(original.select(&["resources".into()]).unwrap().is_empty());
    assert!(original.origin.hotel_date.is_err());
    std::fs::write(&path, &bytes).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(imported_time + std::time::Duration::from_secs(60))
        .unwrap();
    assert!(original.hotel_date_options().is_err());
    assert!(original.clone().hotel_date_original().is_err());
    assert!(load(&store, &saved, destination.path()).hotel_date_options().is_err());
    let reread = store
        .import_folder_preserving_records(saved.revision.as_deref(), source.path())
        .unwrap();
    assert_ne!(reread.revision, saved.revision);
    assert!(original.hotel_date_options().is_err());
    let next = load(&store, &reread, destination.path());
    assert!(next.hotel_date_options().unwrap().tiers.is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(!source.path().join("unattended.lock").exists());
    no_journals(source.path(), destination.path());
}

#[test]
fn date_origin_lifetime_explicit_gui_save_requires_a_new_admission_and_preserves_hidden_tiers() {
    let row = json!({"times":0,"skip":false,"dry_run":false,
        "tiers":[{"id":"hidden","plot":104,"times":1,"dia":200}],
        "opaque":{"future":[0,false]}});
    let (source, destination, store, saved) = imported(row.clone(), true);
    let original = load(&store, &saved, destination.path());
    let bytes = std::fs::read(source.path().join("task_params.json")).unwrap();
    let saved = store
        .save_task(
            original.settings_revision(),
            "date",
            json!({"times":0,"skip":false,"dry_run":true}),
        )
        .unwrap();
    assert!(original.hotel_date_options().is_err());
    let next = load(&store, &saved, destination.path());
    let captured = next.hotel_date_original().unwrap();
    assert!(captured.plan().dry && !captured.plan().skip);
    assert_eq!(captured.plan().tiers.len(), 1);
    assert_eq!(captured.plan().tiers[0].id, json!("hidden"));
    assert_eq!(captured.evidence()["row"]["tiers"], row["tiers"]);
    assert_eq!(captured.evidence()["row"]["opaque"], row["opaque"]);
    assert_eq!(captured.evidence()["row"]["times"], 0);
    assert_eq!(captured.evidence()["row"]["skip"], false);
    assert!(!Arc::ptr_eq(&original.origin, &next.origin));
    assert_eq!(
        std::fs::read(source.path().join("task_params.json")).unwrap(),
        bytes
    );
    no_journals(source.path(), destination.path());
}

#[tokio::test]
async fn date_origin_lifetime_late_origin_and_queued_actor_keep_the_same_source_capture() {
    use crate::run_scope::NativeClockUse;
    for before_origin in [true, false] {
        let harness = Harness::start(json!({"times":1}), Scenario::Normal, 5).await;
        let original = harness.execution();
        let session = harness.session();
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let clock = session
            .observe_clock_for(&harness.cancel, NativeClockUse::MutationPreparation)
            .await
            .unwrap();
        let at = clock
            .server_time_for(&session, NativeClockUse::MutationPreparation)
            .unwrap();
        let scope = RunScope::from_native(&session, &role, at, &clock).unwrap();
        let captured = (!before_origin).then(|| {
            original
                .hotel_date_origin("fixture", "gjx", &role, &session, &scope, &clock)
                .unwrap()
        });
        if let Some(admission) = &captured {
            assert_eq!(
                admission.evidence(),
                original.hotel_date_original().unwrap().evidence()
            );
        }
        append_space(&harness.source.path().join("task_params.json"));
        assert!(original
            .hotel_date_origin("fixture", "gjx", &role, &session, &scope, &clock)
            .is_err());
        if let Some(admission) = captured {
            assert!(admission.recheck().is_err());
            assert!(session
                .observe_hotel_date(admission, None, &harness.cancel)
                .await
                .is_err());
        } else {
            assert!(!harness.source.path().join("unattended.lock").exists());
        }
        no_journals(harness.source.path(), harness.destination.path());
        let finished = harness.finish().await;
        assert!(finished.joined && finished.clean);
        assert!(finished.errors.is_empty(), "{:?}", finished.errors);
        assert!(finished
            .commands
            .iter()
            .all(|(command, _)| *command == 1199));
        assert!(finished.commands.len() <= 1);
    }
}
