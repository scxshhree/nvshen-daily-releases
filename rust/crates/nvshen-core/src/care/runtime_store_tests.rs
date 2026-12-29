use super::*;
use crate::care::planner::finish::tests::{fixture_completion, fixture_plan, fixtures};
use crate::{
    accounts::{Binding, Summary},
    care,
    login::Channel,
};

const NOW: i64 = 1794196800;
fn account() -> Summary {
    Summary {
        id: "saved-fixture-id".into(),
        account: "fixture".into(),
        channel: Channel::Gjx,
        note: String::new(),
        enabled: true,
        has_password: true,
        primary_role: Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        }),
    }
}
fn store(folder: &tempfile::TempDir) -> Store {
    Store::new(folder.path().join("caretaker.protected")).unwrap()
}
fn storage_bytes(store: &Store) -> Vec<(String, Vec<u8>)> {
    [
        "caretaker.protected",
        "caretaker-events.sqlite3",
        "caretaker-journal.protected",
    ]
    .into_iter()
    .filter_map(|name| {
        let path = store.path.with_file_name(name);
        fs::read(path).ok().map(|raw| (name.to_owned(), raw))
    })
    .collect()
}
fn legacy_document(store: &Store) -> Value {
    serde_json::to_value(journal::load(store).unwrap().document).unwrap()
}
fn seed_legacy(folder: &tempfile::TempDir, document: &Value) -> Store {
    let target = store(folder);
    fs::write(
        &target.path,
        crate::credentials::protect(&serde_json::to_vec(document).unwrap()).unwrap(),
    )
    .unwrap();
    target
}
fn plan(snapshot: &Snapshot) -> Plan {
    snapshot
        .plan(&[account()], &settings(), NOW)
        .unwrap()
        .unwrap()
}
fn settings() -> Value {
    let mut settings = care::defaults();
    settings["gem"]["enabled"] = json!(false);
    settings["exploration"]["enabled"] = json!(false);
    settings
}

#[test]
fn planner21_missing_store_is_read_only_disabled_and_does_not_touch_other_files() {
    let folder = tempfile::tempdir().unwrap();
    let other = folder.path().join("unattended.json");
    fs::write(&other, b"original-unknown").unwrap();
    let before = fs::read(&other).unwrap();
    let snapshot = store(&folder).snapshot().unwrap();
    assert_eq!(snapshot.revision, None);
    assert_eq!(snapshot.pending_id, None);
    assert_eq!(snapshot.ledger.value(), &Document::empty().state);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    assert_eq!(fs::read(other).unwrap(), before);
    assert!(Store::new(folder.path().join("settings.protected")).is_err());
    assert!(Store::new(folder.path().join("unattended.json")).is_err());
}

#[test]
fn planner21_reserved_batch_survives_restart_stop_and_reenable_without_replay() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder);
    let enabled = store.set_enabled(None, true).unwrap();
    let plan = plan(&enabled);
    let reserved = store.reserve(enabled.revision.as_deref(), &plan).unwrap();
    assert!(uuid::Uuid::parse_str(reserved.id()).is_ok());
    let raw = storage_bytes(&store);
    assert!(!store.path.exists());
    assert!(raw
        .iter()
        .all(|(_, bytes)| !bytes.windows(7).any(|row| row == b"fixture")));
    let reopened = Store::new(store.path.clone()).unwrap();
    let snapshot = reopened.snapshot().unwrap();
    assert_eq!(snapshot.pending_id.as_deref(), Some(reserved.id()));
    assert_eq!(snapshot.revision.as_deref(), Some(reserved.revision()));
    assert!(snapshot
        .plan(&[account()], &care::defaults(), NOW + 86400)
        .unwrap()
        .is_none());
    assert!(reopened
        .reserve(snapshot.revision.as_deref(), &plan)
        .is_err());
    assert_eq!(storage_bytes(&store), raw);
    let stopped = reopened
        .set_enabled(snapshot.revision.as_deref(), false)
        .unwrap();
    assert_eq!(stopped.pending_id, snapshot.pending_id);
    assert!(stopped
        .ledger
        .plan(&[account()], &settings(), NOW + 86400)
        .unwrap()
        .is_none());
    let resumed = reopened
        .set_enabled(stopped.revision.as_deref(), true)
        .unwrap();
    assert_eq!(resumed.pending_id, snapshot.pending_id);
    assert!(resumed
        .ledger
        .plan(&[account()], &settings(), NOW + 86400)
        .unwrap()
        .is_none());
    assert!(reopened
        .reserve(resumed.revision.as_deref(), &plan)
        .is_err());
}

#[test]
fn planner21_concurrent_windows_reserve_only_one_batch_before_any_gameplay() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder);
    let enabled = store.set_enabled(None, true).unwrap();
    let plan = plan(&enabled);
    let barrier = std::sync::Barrier::new(4);
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let barrier = &barrier;
                let plan = &plan;
                let expected = enabled.revision.as_deref();
                let path = store.path.clone();
                scope.spawn(move || {
                    barrier.wait();
                    Store::new(path).unwrap().reserve(expected, plan)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let pending = store.snapshot().unwrap().pending_id.unwrap();
    assert_eq!(
        results
            .into_iter()
            .find_map(std::result::Result::ok)
            .unwrap()
            .id(),
        pending
    );
}

#[test]
fn planner21_corrupt_busy_and_stale_store_preserve_original_bytes() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder);
    let enabled = store.set_enabled(None, true).unwrap();
    let raw = storage_bytes(&store);
    assert!(store.set_enabled(None, false).is_err());
    assert!(store.reserve(None, &plan(&enabled)).is_err());
    assert_eq!(storage_bytes(&store), raw);
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(store.path.with_extension("lock"))
        .unwrap();
    lock.try_lock_exclusive().unwrap();
    assert!(store
        .set_enabled(enabled.revision.as_deref(), false)
        .is_err());
    assert_eq!(storage_bytes(&store), raw);
    FileExt::unlock(&lock).unwrap();
    fs::write(&store.path, b"corrupt protected state").unwrap();
    assert!(store.snapshot().is_err());
    assert!(store.set_enabled(None, true).is_err());
    assert_eq!(fs::read(&store.path).unwrap(), b"corrupt protected state");
}

#[test]
fn planner21_pending_witness_is_recomputed_not_trusted_as_a_completion_record() {
    for fault in ["id", "before", "role", "settings", "reserved", "unknown"] {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let enabled = store.set_enabled(None, true).unwrap();
        store
            .reserve(enabled.revision.as_deref(), &plan(&enabled))
            .unwrap();
        let mut document = legacy_document(&store);
        match fault {
            "id" => document["pending"]["id"] = json!("foreign"),
            "before" => document["pending"]["before"]["enabled"] = json!(false),
            "role" => {
                document["pending"]["witness"]["accounts"][0]["primaryRole"]["rid"] = json!(9)
            }
            "settings" => {
                document["pending"]["witness"]["settings"]["daily"]["enabled"] = json!(false)
            }
            "reserved" => {
                document["state"]["roles"]
                    .as_object_mut()
                    .unwrap()
                    .values_mut()
                    .next()
                    .unwrap()["daily_state"] = json!("done")
            }
            _ => document["pending"]["grantsExecution"] = json!(true),
        }
        let corrupt_folder = tempfile::tempdir().unwrap();
        let corrupt = seed_legacy(&corrupt_folder, &document);
        let encoded = fs::read(&corrupt.path).unwrap();
        assert!(corrupt.snapshot().is_err(), "{fault}");
        assert!(
            corrupt
                .set_enabled(Some(&revision(&encoded)), false)
                .is_err(),
            "{fault}"
        );
        assert_eq!(fs::read(&corrupt.path).unwrap(), encoded, "{fault}");
    }
}

#[test]
fn finish22_durable_settlement_reopens_and_duplicate_or_foreign_completion_never_replays() {
    let cases = fixtures();
    let case = &cases["cases"][0];
    let (before, plan, _) = fixture_plan(case);
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder);
    let doc = Document {
        state: before.value().clone(),
        ..Document::empty()
    };
    let encoded = crate::credentials::protect(&serde_json::to_vec(&doc).unwrap()).unwrap();
    fs::write(&store.path, encoded).unwrap();
    let snapshot = store.snapshot().unwrap();
    let reserved = store.reserve(snapshot.revision.as_deref(), &plan).unwrap();
    let report = fixture_completion(
        &plan,
        &case["result"],
        case["plan"]["at"].as_f64().unwrap() as i64,
    );
    let raw = storage_bytes(&store);
    let foreign = Store::new(store.path.clone()).unwrap();
    assert!(foreign
        .finish(Some(reserved.revision()), &reserved, report.clone())
        .is_err());
    assert_eq!(storage_bytes(&store), raw);
    let stopped = store.set_enabled(Some(reserved.revision()), false).unwrap();
    let finished = store
        .finish(stopped.revision.as_deref(), &reserved, report.clone())
        .unwrap();
    assert_eq!(finished.pending_id, None);
    assert_eq!(finished.ledger.value()["enabled"], false);
    let mut expected = case["expected"].clone();
    expected["enabled"] = json!(false);
    assert_eq!(finished.ledger.value(), &expected);
    let after = storage_bytes(&store);
    assert!(store
        .finish(finished.revision.as_deref(), &reserved, report)
        .is_err());
    assert_eq!(storage_bytes(&store), after);
    let reopened = Store::new(store.path.clone()).unwrap().snapshot().unwrap();
    assert_eq!(reopened.ledger.value(), &expected);
    assert_eq!(reopened.pending_id, None);
}

#[test]
fn finish22_every_original_case_is_durably_recomputed_after_restart() {
    let cases = fixtures();
    for case in cases["cases"].as_array().unwrap() {
        let (before, plan, _) = fixture_plan(case);
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let doc = Document {
            state: before.value().clone(),
            ..Document::empty()
        };
        let encoded = crate::credentials::protect(&serde_json::to_vec(&doc).unwrap()).unwrap();
        fs::write(&store.path, encoded).unwrap();
        let snapshot = store.snapshot().unwrap();
        let reservation = store.reserve(snapshot.revision.as_deref(), &plan).unwrap();
        let report = fixture_completion(
            &plan,
            &case["result"],
            case["plan"]["at"].as_f64().unwrap() as i64,
        );
        let finished = store
            .finish(Some(reservation.revision()), &reservation, report)
            .unwrap();
        assert_eq!(
            finished.ledger.value(),
            &case["expected"],
            "{}",
            case["name"]
        );
        let reopened = Store::new(store.path.clone()).unwrap().snapshot().unwrap();
        assert_eq!(
            reopened.ledger.value(),
            &case["expected"],
            "{}",
            case["name"]
        );
    }
}

#[test]
fn finish22_settlement_tampering_keeps_disk_unchanged_and_refuses_new_scheduling() {
    let cases = fixtures();
    let case = &cases["cases"][0];
    for fault in ["report", "after", "state", "pending", "unknown"] {
        let (before, plan, _) = fixture_plan(case);
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let doc = Document {
            state: before.value().clone(),
            ..Document::empty()
        };
        fs::write(
            &store.path,
            crate::credentials::protect(&serde_json::to_vec(&doc).unwrap()).unwrap(),
        )
        .unwrap();
        let snapshot = store.snapshot().unwrap();
        let reservation = store.reserve(snapshot.revision.as_deref(), &plan).unwrap();
        store
            .finish(
                Some(reservation.revision()),
                &reservation,
                fixture_completion(
                    &plan,
                    &case["result"],
                    case["plan"]["at"].as_f64().unwrap() as i64,
                ),
            )
            .unwrap();
        let mut changed = legacy_document(&store);
        match fault {
            "report" => changed["settled"]["completion"]["binding"] = json!("foreign"),
            "after" => changed["settled"]["after"]["opaque"] = json!(true),
            "state" => changed["state"]["opaque"] = json!(true),
            "pending" => changed["settled"]["pending"]["witness"]["at"] = json!(-1),
            _ => changed["settled"]["completion"]["grantsExecution"] = json!(true),
        }
        let corrupt_folder = tempfile::tempdir().unwrap();
        let corrupt = seed_legacy(&corrupt_folder, &changed);
        let encoded = fs::read(&corrupt.path).unwrap();
        assert!(corrupt.snapshot().is_err(), "{fault}");
        assert!(
            corrupt
                .set_enabled(Some(&revision(&encoded)), false)
                .is_err(),
            "{fault}"
        );
        assert_eq!(fs::read(&corrupt.path).unwrap(), encoded, "{fault}");
    }
}

#[test]
fn finish22_later_cycles_retain_and_revalidate_all_previous_settlements() {
    let cases = fixtures();
    let case = &cases["cases"][0];
    let (before, first_plan, _) = fixture_plan(case);
    let witness = first_plan.witness().unwrap().clone();
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder);
    let doc = Document {
        state: before.value().clone(),
        ..Document::empty()
    };
    fs::write(
        &store.path,
        crate::credentials::protect(&serde_json::to_vec(&doc).unwrap()).unwrap(),
    )
    .unwrap();
    let mut snapshot = store.snapshot().unwrap();
    let first = store
        .reserve(snapshot.revision.as_deref(), &first_plan)
        .unwrap();
    snapshot = store
        .finish(
            Some(first.revision()),
            &first,
            fixture_completion(&first_plan, &case["result"], witness.at),
        )
        .unwrap();
    for index in 0..3 {
        let at = witness.at + index * 900;
        let plan = snapshot
            .plan(&witness.accounts, &witness.settings, at)
            .unwrap()
            .unwrap();
        assert_eq!(plan.evidence()["kind"], "maintenance");
        let reservation = store
            .reserve(snapshot.revision.as_deref(), &plan)
            .unwrap_or_else(|error| panic!("cycle {index} reserve: {error}"));
        snapshot = store
            .finish(
                Some(reservation.revision()),
                &reservation,
                fixture_completion(&plan, &json!({"maintenance":{"ok":true,"gold":0}}), at),
            )
            .unwrap();
    }
    let original = journal::tests::legacy_history(&store);
    assert_eq!(original["history"].as_array().unwrap().len(), 3);
    assert_eq!(original["history"][0]["pending"]["id"], first.id());
    assert!(Store::new(store.path.clone()).unwrap().snapshot().is_ok());
    for fault in ["prior-report", "drop-prior", "reorder", "duplicate"] {
        let mut changed = original.clone();
        match fault {
            "prior-report" => changed["history"][0]["completion"]["binding"] = json!("foreign"),
            "drop-prior" => {
                changed["history"].as_array_mut().unwrap().remove(1);
            }
            "reorder" => changed["history"].as_array_mut().unwrap().swap(0, 1),
            _ => changed["history"][1] = changed["history"][0].clone(),
        }
        let corrupt_folder = tempfile::tempdir().unwrap();
        let corrupt = seed_legacy(&corrupt_folder, &changed);
        let encoded = fs::read(&corrupt.path).unwrap();
        assert!(corrupt.snapshot().is_err(), "{fault}");
        assert_eq!(fs::read(&corrupt.path).unwrap(), encoded);
    }
}
