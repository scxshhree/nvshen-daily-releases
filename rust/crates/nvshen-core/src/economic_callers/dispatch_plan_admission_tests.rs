use super::*;
use crate::settings::{Snapshot, Store};
use serde_json::json;
use std::fs;

struct Fixture {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: Store,
    saved: Snapshot,
}

fn imported_documents(params: Option<Value>, care: Option<Value>) -> Fixture {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    if let Some(params) = params {
        fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
    }
    if let Some(care) = care {
        fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
    }
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    Fixture {
        source,
        destination,
        store,
        saved,
    }
}

fn imported(row: Value, care: Option<Value>) -> Fixture {
    imported_documents(Some(json!({"dispatch":row})), care)
}

impl Fixture {
    fn load(&self) -> ExecutionAdmission {
        ExecutionAdmission::load(
            &self.store,
            self.saved.revision.as_deref(),
            &self.destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap()
    }

    fn no_side_effects(&self) {
        for name in ["unattended.lock", "diamond_spending.sqlite3"] {
            assert!(!self.source.path().join(name).exists(), "{name}");
        }
        for name in ["free-rewards-v1.sqlite3", "run-history-v1.sqlite3"] {
            assert!(!self.destination.path().join(name).exists(), "{name}");
        }
    }
}

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn append_space(path: &Path) {
    let mut raw = fs::read(path).unwrap();
    raw.push(b' ');
    fs::write(path, raw).unwrap();
}

fn manual(execution: &ExecutionAdmission) -> Result<SavedDispatchPlan, String> {
    execution.saved_dispatch_manual("fixture", "gjx", &role())
}

fn maintenance(execution: &ExecutionAdmission) -> Result<SavedDispatchPlan, String> {
    execution.saved_dispatch_maintenance("fixture", "gjx", &role())
}

#[test]
fn initial_load_captures_before_first_dispatch_options_or_preflight() {
    for fault in ["params-space", "care-space", "care-removed", "care-created"] {
        let input = imported(
            json!({"max_orders":1,"opaque":{"saved":[false,0]}}),
            (fault != "care-created").then(crate::care::defaults),
        );
        let execution = input.load();
        let before = execution.origin.dispatch_plan.as_ref().unwrap().evidence();
        match fault {
            "params-space" => append_space(&input.source.path().join("task_params.json")),
            "care-space" => append_space(&input.source.path().join("unattended_settings.json")),
            "care-removed" => {
                fs::remove_file(input.source.path().join("unattended_settings.json")).unwrap();
            }
            "care-created" => {
                fs::write(input.source.path().join("unattended_settings.json"), b"{}").unwrap();
            }
            _ => unreachable!(),
        }
        assert!(manual(&execution).is_err(), "{fault}");
        assert!(execution.clone().dispatch_plan_original().is_err(), "{fault}");
        assert_eq!(execution.origin.dispatch_plan.as_ref().unwrap().evidence(), before);
        input.no_side_effects();
    }
}

#[test]
fn clones_preflight_and_queued_saved_plans_reuse_the_same_initial_arc() {
    let input = imported(json!({"max_orders":100,"claim_first":false}), Some(crate::care::defaults()));
    let execution = input.load();
    let cloned = execution.clone();
    let saved = manual(&execution).unwrap();
    let queued = saved.clone();
    assert!(Arc::ptr_eq(&execution.origin, &cloned.origin));
    assert!(saved.same(&queued));
    assert_eq!(saved.identity(), crate::spending::identity("fixture","gjx",7,"ns_300").unwrap());
    assert_eq!(saved.plan().original_row().unwrap()["max_orders"], 100);
    saved.recheck_for(&cloned, "fixture", "gjx", &role()).unwrap();
    append_space(&input.source.path().join("task_params.json"));
    for selected in [&saved, &queued] {
        assert!(selected.recheck().is_err());
        assert!(selected.recheck_for(&cloned, "fixture", "gjx", &role()).is_err());
    }
    assert!(manual(&execution).is_err());
    assert!(manual(&cloned).is_err());
    assert_eq!(saved.plan().options().maximum, 100);
    input.no_side_effects();
}

#[test]
fn a_new_load_cannot_substitute_its_arc_even_for_identical_bytes_and_role() {
    let input = imported(json!({"max_orders":0}), Some(crate::care::defaults()));
    let first = input.load();
    let other = input.load();
    let saved = manual(&first).unwrap();
    let another = manual(&other).unwrap();
    assert!(!Arc::ptr_eq(&first.origin, &other.origin));
    assert!(!saved.same(&another));
    assert!(saved.recheck_for(&other, "fixture", "gjx", &role()).is_err());
    assert!(another.recheck_for(&first, "fixture", "gjx", &role()).is_err());
    saved.recheck_for(&first.clone(), "fixture", "gjx", &role()).unwrap();
    input.no_side_effects();
}

#[test]
fn failed_initial_source_capture_remains_failed_until_a_new_execution_load() {
    let input = imported(json!({"max_orders":0}), Some(crate::care::defaults()));
    let path = input.source.path().join("task_params.json");
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, b"{}").unwrap();
    let execution = input.load();
    assert!(execution.origin.dispatch_plan.is_err());
    assert!(execution.select(&["resources".into(), "sign".into()]).unwrap().is_empty());
    fs::write(&path, &bytes).unwrap();
    assert!(manual(&execution).is_err());
    assert!(manual(&execution.clone()).is_err());
    assert_eq!(manual(&input.load()).unwrap().plan().options().maximum, 0);
    input.no_side_effects();
}

#[test]
fn malformed_unselected_dispatch_and_late_invalid_options_do_not_block_unrelated_tasks() {
    for row in [
        Value::Null,
        json!({"max_orders":true}),
        json!({"claim_first":null}),
        json!({"auto_speedup":true}),
    ] {
        let input = imported(row, Some(crate::care::defaults()));
        let source = fs::read(input.source.path().join("task_params.json")).unwrap();
        let protected = fs::read(input.destination.path().join("settings.protected")).unwrap();
        let execution = input.load();
        assert!(execution.select(&["resources".into(), "sign".into()]).unwrap().is_empty());
        assert!(manual(&execution).is_err());
        assert_eq!(fs::read(input.source.path().join("task_params.json")).unwrap(), source);
        assert_eq!(fs::read(input.destination.path().join("settings.protected")).unwrap(), protected);
        input.no_side_effects();
    }
}

#[test]
fn queued_context_requires_account_channel_role_and_server_not_display_name() {
    let input = imported(json!({"max_orders":1}), Some(crate::care::defaults()));
    let execution = input.load();
    let saved = manual(&execution).unwrap();
    let mut renamed = role();
    renamed.name = "Display name is not the identity".into();
    saved.recheck_for(&execution, "fixture", "gjx", &renamed).unwrap();
    assert!(saved.recheck_for(&execution, "other", "gjx", &role()).is_err());
    assert!(saved.recheck_for(&execution, "fixture", "h365", &role()).is_err());
    let mut other = role();
    other.rid += 1;
    assert!(saved.recheck_for(&execution, "fixture", "gjx", &other).is_err());
    other = role();
    other.server_id = "ns_301".into();
    assert!(saved.recheck_for(&execution, "fixture", "gjx", &other).is_err());
    input.no_side_effects();
}

#[test]
fn protected_save_after_load_invalidates_preflight_and_queued_settings() {
    let input = imported(json!({"max_orders":1}), Some(crate::care::defaults()));
    let execution = input.load();
    let saved = manual(&execution).unwrap();
    let workspace = input.store.snapshot().unwrap();
    input
        .store
        .save_workspace(
            workspace.revision.as_deref(),
            crate::settings::Workspace {
                dense: !workspace.workspace.dense,
                auto_reconnect: workspace.workspace.auto_reconnect,
                full_approval: workspace.workspace.full_approval,
            },
            workspace.selected,
        )
        .unwrap();
    assert!(saved.recheck().is_err());
    assert!(manual(&execution).is_err());
    assert!(ExecutionAdmission::load(
        &input.store,
        input.saved.revision.as_deref(),
        &input.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .is_err());
    input.no_side_effects();
}

#[test]
fn manual_daily_and_maintenance_are_not_interchangeable_routes() {
    let input = imported(
        json!({"max_orders":100,"claim_first":true}),
        Some(crate::care::defaults()),
    );
    let execution = input.load();
    let manual_saved = manual(&execution).unwrap();
    let daily = execution
        .saved_dispatch_daily(
            "fixture",
            "gjx",
            &role(),
            &json!({"finish":0,"progress":[{"value":2,"target":3}]}),
        )
        .unwrap();
    assert_eq!(manual_saved.plan().remaining().assignments(), 100);
    assert_eq!(daily.plan().remaining().assignments(), 1);
    assert!(!manual_saved.same(&daily));
    let caretaker = maintenance(&execution).unwrap();
    assert_eq!(caretaker.plan().entry(), Entry::Maintenance);
    assert!(!manual_saved.same(&caretaker));
    assert!(!daily.same(&caretaker));
    input.no_side_effects();

    let care = crate::care::defaults();
    let input = imported(
        json!({"maintenance":true,"gold_budget":0,"options":care["dispatch"]}),
        Some(care),
    );
    let execution = input.load();
    assert!(manual(&execution).is_err());
    let selected = execution.saved_dispatch_maintenance("fixture", "gjx", &role()).unwrap();
    assert_eq!(selected.plan().entry(), Entry::Maintenance);
    assert_eq!(selected.plan().remaining().gold(), Some(0));
    selected.recheck().unwrap();
    input.no_side_effects();
}

#[test]
fn ordinary_maintenance_queue_keeps_its_manual_source_and_initial_arc() {
    let row = json!({"max_orders":0,"refresh_max":0,"opaque":{"kept":[false,0]}});
    let input = imported(row.clone(), Some(crate::care::defaults()));
    let execution = input.load();
    let saved = maintenance(&execution).unwrap();
    let queued = saved.clone();
    let independent = maintenance(&execution).unwrap();
    assert!(saved.same(&queued));
    assert!(!saved.same(&independent));
    assert_eq!(saved.plan().original_row(), Some(&row));
    assert_eq!(saved.plan().remaining().assignments(), 100);
    assert_eq!(saved.plan().remaining().refreshes(), 16);
    assert_eq!(manual(&execution).unwrap().plan().remaining().assignments(), 0);
    queued.recheck_for(&execution.clone(), "fixture", "gjx", &role()).unwrap();
    let another_execution = input.load();
    assert!(queued.recheck_for(&another_execution, "fixture", "gjx", &role()).is_err());
    append_space(&input.source.path().join("task_params.json"));
    assert!(saved.recheck().is_err());
    assert!(queued.recheck().is_err());
    assert!(maintenance(&execution).is_err());
    input.no_side_effects();
}

#[test]
fn missing_original_dispatch_is_retained_for_all_saved_entry_types() {
    for params in [None, Some(json!({"sign":{"dry_run":true}}))] {
        let input = imported_documents(params, Some(crate::care::defaults()));
        let execution = input.load();
        let source = execution.origin.dispatch_plan.as_ref().unwrap();
        let before = source.evidence();
        assert_eq!(before["originalRow"], Value::Null);
        assert_eq!(before["protectedRowIsImporterDefault"], true);
        let manual = manual(&execution).unwrap();
        let caretaker = maintenance(&execution).unwrap();
        let daily = execution
            .saved_dispatch_daily(
                "fixture", "gjx", &role(),
                &json!({"finish":0,"progress":[{"value":2,"target":3}]}),
            )
            .unwrap();
        for saved in [&manual, &caretaker, &daily] {
            assert!(saved.plan().original_row().is_none());
            saved.recheck_for(&execution.clone(), "fixture", "gjx", &role()).unwrap();
        }
        assert_eq!(manual.plan().options().minimum, 0);
        assert_eq!(daily.plan().remaining().assignments(), 1);
        assert_eq!(caretaker.plan().remaining().assignments(), 100);
        assert_eq!(source.evidence(), before);
        fs::write(input.source.path().join("task_params.json"), b"{}").unwrap();
        for saved in [&manual, &caretaker, &daily] {
            assert!(saved.recheck().is_err());
        }
        assert_eq!(source.evidence(), before);
        input.no_side_effects();
    }
}

#[test]
fn caretaker_selection_never_raises_role_false_or_explicit_zero_from_global() {
    let mut care = crate::care::defaults();
    let mut selected = care.clone();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    selected["dispatch"]["unlimited"] = json!(false);
    selected["dispatch"]["cycle_gold"] = json!(0);
    selected["dispatch"]["day_gold"] = json!(0);
    selected["dispatch"]["max_orders"] = json!(0);
    selected["dispatch"]["max_refresh"] = json!(0);
    selected["spending"]["reserve"] = json!(0);
    selected["spending"]["categories"]["dispatch"] = json!(0);
    let identity = crate::spending::identity("fixture","gjx",7,"ns_300").unwrap();
    care["roles"][identity.as_str()] = selected.clone();
    let input = imported(json!({"max_orders":100,"stop_on_coin":false}), Some(care));
    let execution = input.load();
    let saved = maintenance(&execution).unwrap();
    assert_eq!(saved.plan().resolved_profile(), &selected);
    assert!(!saved.plan().paid_refresh_allowed());
    assert_eq!(saved.plan().remaining().gold(), Some(0));
    assert_eq!(saved.plan().remaining().assignments(), 0);
    assert_eq!(saved.plan().remaining().refreshes(), 0);
    assert_eq!(saved.plan().spending().reserve, 0);
    assert_eq!(saved.plan().spending().categories["dispatch"], 0);
    let other = execution.saved_dispatch_maintenance("other", "gjx", &role()).unwrap();
    assert!(other.plan().paid_refresh_allowed());
    assert_eq!(other.plan().remaining().assignments(), 100);
    assert!(saved.recheck_for(&execution, "other", "gjx", &role()).is_err());
    append_space(&input.source.path().join("unattended_settings.json"));
    assert!(saved.recheck().is_err());
    assert!(other.recheck().is_err());
    input.no_side_effects();
}

#[test]
fn malformed_unselected_dispatch_cannot_be_repaired_by_the_maintenance_route() {
    for row in [
        Value::Null,
        json!(false),
        json!({"max_orders":true}),
        json!({"auto_speedup":true}),
        json!({"maintenance":false}),
        json!({"maintenance":true,"options":{"diamond_refresh":true}}),
    ] {
        let input = imported(row, Some(crate::care::defaults()));
        let execution = input.load();
        assert!(execution.select(&["resources".into(),"sign".into()]).unwrap().is_empty());
        assert!(maintenance(&execution).is_err());
        input.no_side_effects();
    }
}
