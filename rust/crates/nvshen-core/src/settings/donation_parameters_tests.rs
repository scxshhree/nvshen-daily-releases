use super::*;

#[cfg(windows)]
fn imported(params: Value) -> (tempfile::TempDir, tempfile::TempDir, Store, Snapshot) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&params).unwrap(),
    )
    .unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let snapshot = store.import_folder(None, source.path()).unwrap();
    (source, destination, store, snapshot)
}

#[cfg(windows)]
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            assert!(
                path.is_file(),
                "fixture folders contain only ordinary files"
            );
            (
                PathBuf::from(path.file_name().unwrap()),
                fs::read(path).unwrap(),
            )
        })
        .collect()
}

#[cfg(windows)]
fn assert_original_selection(
    store: &Store,
    saved: &Snapshot,
    folder: &Path,
    state: &DonationParameterState,
) {
    use crate::{
        economic_callers::{EconomicRequest, ExecutionAdmission},
        economic_options::DonationTypes,
        legacy_admission::EconomicTask,
    };
    let admitted = ExecutionAdmission::load(
        store,
        saved.revision.as_deref(),
        &folder.join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let selected = admitted.select(&["donate".to_owned()]).unwrap();
    let Some(EconomicRequest::Donation(options)) = selected.request(EconomicTask::Donation) else {
        panic!("original typed donation request missing");
    };
    assert_eq!(state.revision.as_deref(), admitted.settings_revision());
    assert_eq!(state.do_donate, options.requested_donation());
    assert_eq!(
        state.coin_type_enabled,
        options.types() == DonationTypes::CoinOnly
    );
    assert_eq!(state.claim, options.claim());
    assert_eq!(state.dry_run, options.dry_run());
}

#[test]
fn donation_parameters_absent_store_returns_defaults_without_creating_a_parent() {
    let folder = tempfile::tempdir().unwrap();
    let parent = folder.path().join("not-created");
    let store = Store::new(parent.join("settings.protected"));
    assert_eq!(
        store.donation_parameter_state(None).unwrap(),
        DonationParameterState {
            revision: None,
            do_donate: false,
            coin_type_enabled: true,
            claim: true,
            dry_run: false,
        },
    );
    assert!(store
        .donation_parameter_state(Some(&"f".repeat(64)))
        .is_err());
    assert!(!parent.exists());
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn donation_parameters_every_flag_and_type_matches_the_original_selected_request() {
    for donate in [false, true] {
        for claim in [false, true] {
            for dry in [false, true] {
                for coin in [false, true] {
                    let (source, destination, store, saved) = imported(json!({
                        "donate":{
                            "do_donate":donate, "claim":claim, "dry_run":dry,
                            "types":if coin { json!([1]) } else { json!([]) },
                        },
                    }));
                    let source_before = files(source.path());
                    let saved_before = files(destination.path());
                    let state = store
                        .donation_parameter_state(saved.revision.as_deref())
                        .unwrap();
                    assert_eq!(state.revision, saved.revision);
                    assert_eq!(state.do_donate, donate);
                    assert_eq!(state.coin_type_enabled, coin);
                    assert_eq!(state.claim, claim);
                    assert_eq!(state.dry_run, dry);
                    assert_original_selection(&store, &saved, destination.path(), &state);
                    assert_eq!(files(source.path()), source_before);
                    assert_eq!(files(destination.path()), saved_before);
                }
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn donation_parameters_legacy_alias_precedes_the_public_false_default() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"donate":true,"claim":false,"dry_run":false,"types":[1]},
    }));
    assert_eq!(saved.params["donate"]["do_donate"], false);
    assert!(saved.params["donate"].get("donate").is_none());
    assert!(saved.params["donate"].get("types").is_none());
    let source_before = files(source.path());
    let saved_before = files(destination.path());
    let state = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    assert!(state.do_donate);
    assert!(state.coin_type_enabled);
    assert!(!state.claim);
    assert!(!state.dry_run);
    assert_original_selection(&store, &saved, destination.path(), &state);
    assert_eq!(files(source.path()), source_before);
    assert_eq!(files(destination.path()), saved_before);
}

#[cfg(windows)]
#[test]
fn donation_parameters_explicit_current_false_wins_a_valid_true_alias() {
    let (_source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":false,"donate":true,"claim":false,"types":[1]},
    }));
    let state = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    assert!(!state.do_donate);
    assert!(state.coin_type_enabled);
    assert!(!state.claim);
    assert_original_selection(&store, &saved, destination.path(), &state);
}

#[cfg(windows)]
#[test]
fn donation_parameters_empty_types_keeps_the_requested_flag_without_enabling_coin() {
    for row in [
        json!({"do_donate":true,"types":[],"claim":false}),
        json!({"donate":true,"types":[],"claim":true,"dry_run":true}),
    ] {
        let (source, destination, store, saved) = imported(json!({"donate":row}));
        let source_before = files(source.path());
        let saved_before = files(destination.path());
        let state = store
            .donation_parameter_state(saved.revision.as_deref())
            .unwrap();
        assert!(state.do_donate);
        assert!(!state.coin_type_enabled);
        assert_original_selection(&store, &saved, destination.path(), &state);
        assert_eq!(files(source.path()), source_before);
        assert_eq!(files(destination.path()), saved_before);
    }
}

#[cfg(windows)]
#[test]
fn donation_parameters_invalid_hidden_flags_and_paid_types_fail_only_the_lazy_read() {
    let mut rows = vec![
        json!(null),
        json!(false),
        json!(0),
        json!("invalid"),
        json!([]),
    ];
    for key in ["do_donate", "donate", "claim", "dry_run"] {
        for invalid in [json!(null), json!(0), json!("false"), json!([])] {
            let mut row = json!({"do_donate":false,"claim":false,"dry_run":true,"types":[]});
            row[key] = invalid;
            rows.push(row);
        }
    }
    for invalid in [
        json!([2]),
        json!([3]),
        json!([1, 2]),
        json!([1, 1]),
        json!([true]),
        json!([1.0]),
        json!("1"),
        json!(null),
        json!({}),
    ] {
        rows.push(json!({"do_donate":false,"claim":false,"types":invalid}));
    }
    for row in rows {
        let (source, destination, store, saved) = imported(json!({"donate":row}));
        let source_before = files(source.path());
        let saved_before = files(destination.path());
        assert!(
            store.snapshot().is_ok(),
            "invalid private rows do not break the generic view"
        );
        assert!(store.execution_admission(saved.revision.as_deref()).is_ok());
        assert!(store
            .donation_parameter_state(saved.revision.as_deref())
            .is_err());
        assert_eq!(files(source.path()), source_before);
        assert_eq!(files(destination.path()), saved_before);
    }
}

#[cfg(windows)]
#[test]
fn donation_parameters_does_not_parse_unrelated_invalid_equipment_options() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"donate":true,"types":[1],"claim":false},
        "equipmake":{"num":0,"one_key":true},
    }));
    let source_before = files(source.path());
    let saved_before = files(destination.path());
    let state = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    assert!(state.do_donate);
    assert!(state.coin_type_enabled);
    assert_original_selection(&store, &saved, destination.path(), &state);
    assert_eq!(files(source.path()), source_before);
    assert_eq!(files(destination.path()), saved_before);
}

#[cfg(windows)]
#[test]
fn donation_parameters_stale_revision_refuses_instead_of_rebinding_to_later_flags() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"donate":true,"claim":false},
    }));
    let old = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    let later = store
        .save_task(
            saved.revision.as_deref(),
            "donate",
            json!({"do_donate":false,"claim":true,"dry_run":true}),
        )
        .unwrap();
    assert_ne!(old.revision, later.revision);
    let source_before = files(source.path());
    let saved_before = files(destination.path());
    assert!(store
        .donation_parameter_state(saved.revision.as_deref())
        .is_err());
    assert!(store.donation_parameter_state(None).is_err());
    assert!(store
        .donation_parameter_state(Some(&"f".repeat(64)))
        .is_err());
    let current = store
        .donation_parameter_state(later.revision.as_deref())
        .unwrap();
    assert_eq!(current.revision, later.revision);
    assert!(!current.do_donate);
    assert!(current.claim);
    assert!(current.dry_run);
    assert!(
        old.do_donate,
        "an earlier returned projection remains its earlier value"
    );
    assert!(!old.claim);
    assert_original_selection(&store, &later, destination.path(), &current);
    assert_eq!(files(source.path()), source_before);
    assert_eq!(files(destination.path()), saved_before);
}

#[test]
fn donation_parameters_corrupt_saved_file_is_never_repaired_or_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.protected");
    let raw = b"corrupt-original-protected-settings";
    fs::write(&path, raw).unwrap();
    let store = Store::new(path.clone());
    assert!(store.donation_parameter_state(Some(&digest(raw))).is_err());
    assert!(store.donation_parameter_state(None).is_err());
    assert_eq!(fs::read(path).unwrap(), raw);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn donation_parameters_saved_without_legacy_source_is_displayable_without_write_authority() {
    use crate::economic_callers::ExecutionAdmission;
    let destination = tempfile::tempdir().unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store
        .save_task(
            None,
            "donate",
            json!({
                "do_donate":true,"claim":true,"dry_run":false,
            }),
        )
        .unwrap();
    assert_eq!(store.legacy_source().unwrap(), None);
    let saved_before = files(destination.path());
    let state = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    assert_eq!(state.revision, saved.revision);
    assert!(state.do_donate);
    assert!(state.coin_type_enabled);
    assert!(state.claim);
    assert!(!state.dry_run);
    let admitted = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    assert!(admitted.select(&["donate".to_owned()]).is_err());
    assert_eq!(files(destination.path()), saved_before);
}

#[cfg(windows)]
#[test]
fn donation_parameters_ignores_original_locks_blocked_state_and_invalid_ledgers() {
    let (source, destination, store, saved) = imported(json!({
        "donate":{"do_donate":true,"claim":true,"dry_run":false},
    }));
    fs::write(
        source.path().join("unattended.json"),
        b"invalid-original-blocked-state",
    )
    .unwrap();
    fs::write(
        source.path().join("diamond_spending.sqlite3"),
        b"invalid-original-journal",
    )
    .unwrap();
    fs::write(
        source.path().join("diamond_spending.sqlite3-wal"),
        b"retained-original-wal",
    )
    .unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(source.path().join("unattended.lock"))
        .unwrap();
    let source_before = files(source.path());
    let saved_before = files(destination.path());
    lock.try_lock_exclusive().unwrap();
    let state = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    assert!(state.do_donate);
    assert!(state.claim);
    assert!(!state.dry_run);
    drop(lock);
    assert_eq!(files(source.path()), source_before);
    assert_eq!(files(destination.path()), saved_before);
}

#[cfg(windows)]
#[test]
fn donation_parameters_serialization_exposes_only_five_camel_case_fields() {
    let (_source, _destination, store, saved) = imported(json!({
        "donate":{
            "donate":true,"claim":false,"types":[1],
            "private_note":"do-not-expose-this-row",
            "authority":{"permit":"not-an-authority"},
            "password":"private-fixture-password",
        },
    }));
    let state = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    let exposed = serde_json::to_value(&state).unwrap();
    let mut fields: Vec<_> = exposed
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        vec!["claim", "coinTypeEnabled", "doDonate", "dryRun", "revision"]
    );
    assert_eq!(exposed["revision"].as_str(), saved.revision.as_deref());
    assert_eq!(exposed["doDonate"], true);
    assert_eq!(exposed["coinTypeEnabled"], true);
    let text = serde_json::to_string(&state).unwrap();
    for private in [
        "private_note",
        "do-not-expose-this-row",
        "authority",
        "not-an-authority",
        "password",
        "private-fixture-password",
        "legacySource",
        "legacy_source",
        "types",
        "journal",
        "origin",
        "selected",
    ] {
        assert!(!text.contains(private), "{private}");
    }
}

#[cfg(windows)]
#[test]
fn donation_parameters_read_is_not_a_save_and_explicit_save_preserves_hidden_original_fields() {
    let row = json!({
        "donate":true,"types":[],"claim":false,
        "private_note":{"preserve":["original",1]},
    });
    let (source, destination, store, saved) = imported(json!({"donate":row}));
    let source_before = files(source.path());
    let saved_before = files(destination.path());
    let first = store
        .donation_parameter_state(saved.revision.as_deref())
        .unwrap();
    assert_eq!(
        store
            .donation_parameter_state(saved.revision.as_deref())
            .unwrap(),
        first,
    );
    assert!(first.do_donate);
    assert!(!first.coin_type_enabled);
    assert_eq!(files(source.path()), source_before);
    assert_eq!(files(destination.path()), saved_before);
    assert!(store
        .save_task(None, "donate", json!({"do_donate":false}))
        .is_err());
    assert_eq!(files(destination.path()), saved_before);
    let later = store
        .save_task(
            saved.revision.as_deref(),
            "donate",
            json!({"do_donate":false,"claim":true,"dry_run":true}),
        )
        .unwrap();
    let raw = read(&store.path).unwrap().unwrap();
    let document = decode(Some(&raw)).unwrap();
    assert_eq!(document.params["donate"]["donate"], true);
    assert_eq!(document.params["donate"]["types"], json!([]));
    assert_eq!(
        document.params["donate"]["private_note"],
        json!({"preserve":["original",1]})
    );
    let after_save = files(destination.path());
    assert!(store
        .donation_parameter_state(saved.revision.as_deref())
        .is_err());
    let current = store
        .donation_parameter_state(later.revision.as_deref())
        .unwrap();
    assert!(!current.do_donate);
    assert!(!current.coin_type_enabled);
    assert!(current.claim);
    assert!(current.dry_run);
    assert_original_selection(&store, &later, destination.path(), &current);
    assert_eq!(files(source.path()), source_before);
    assert_eq!(files(destination.path()), after_save);
}
