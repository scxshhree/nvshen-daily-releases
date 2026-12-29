use super::*;
use crate::settings::Store;
use serde_json::json;

struct Input {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: Store,
    revision: Option<String>,
    execution: ExecutionAdmission,
}

fn role() -> Role {
    Role { rid: 7, server_id: "ns_300".into(), name: "Dispatch execution fixture".into(), level: 30 }
}

fn input(row: Value) -> Input {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"dispatch":row})).unwrap()).unwrap();
    std::fs::write(source.path().join("unattended_settings.json"),
        serde_json::to_vec(&crate::care::defaults()).unwrap()).unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let snapshot = store.import_folder(None, source.path()).unwrap();
    let execution = ExecutionAdmission::load(&store, snapshot.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3")).unwrap();
    Input { source, destination, store, revision: snapshot.revision, execution }
}

fn all(input: &Input, entry: Entry) -> Result<AllRolesReadPreflight, String> {
    input.execution.preflight_all_dispatch_reads(&[
        ("account".into(), "gjx".into(), role()),
    ], entry)
}

fn unchanged(input: &Input) {
    for name in ["unattended.lock", "diamond_spending.sqlite3"] {
        assert!(!input.source.path().join(name).exists(), "{name}");
    }
    for name in ["free-rewards-v1.sqlite3", "run-history-v1.sqlite3"] {
        assert!(!input.destination.path().join(name).exists(), "{name}");
    }
}

#[test]
fn all_role_preflight_validates_full_saved_options_without_native_io_or_ledgers() {
    let input = input(json!({"max_orders":100,"auto_refresh":true,"unlimited":true,"opaque":[false,0]}));
    let prepared = all(&input, Entry::Manual).unwrap();
    let selected = prepared.selected(&input.execution, "account", "gjx", &role()).unwrap();
    assert_eq!(selected.preflight_saved.plan().options().maximum, 100);
    assert_eq!(selected.preflight_saved.plan().original_row().unwrap()["opaque"], json!([false,0]));
    unchanged(&input);
}

#[test]
fn unsupported_speedup_refuses_during_preflight_before_any_native_owner_exists() {
    let input = input(json!({"auto_speedup":true}));
    assert!(all(&input, Entry::Manual).is_err());
    assert!(all(&input, Entry::Daily).is_err());
    assert!(all(&input, Entry::Maintenance).is_err());
    unchanged(&input);
}

#[test]
fn malformed_present_saved_values_are_not_replaced_by_defaults() {
    for row in [
        json!({"max_orders":null}), json!({"quality_min":6}),
        json!({"pick_mode":"white","want_ids":[]}), json!({"prefer":"raw"}),
        json!({"maintenance":false}), json!({"unlimited":"true"}),
    ] {
        let input = input(row);
        assert!(all(&input, Entry::Manual).is_err());
        unchanged(&input);
    }
}

#[test]
fn daily_preflight_is_a_distinct_entry_without_a_caller_progress_snapshot() {
    let input = input(json!({"max_orders":100}));
    let manual = all(&input, Entry::Manual).unwrap().selected(&input.execution,"account","gjx",&role()).unwrap();
    let daily = all(&input, Entry::Daily).unwrap().selected(&input.execution,"account","gjx",&role()).unwrap();
    assert_eq!(daily.entry, Entry::Daily);
    assert_eq!(daily.preflight_saved.entry, Entry::Manual);
    assert!(daily.preflight_saved.daily.is_none());
    assert!(!manual.same(&daily));
    assert_eq!(daily.preflight_saved.plan().options().maximum, 100);
    unchanged(&input);
}

#[test]
fn maintenance_preflight_retains_its_real_saved_maintenance_owner() {
    let input = input(json!({"max_orders":100,"opaque":false}));
    let selected = all(&input, Entry::Maintenance).unwrap().selected(
        &input.execution, "account", "gjx", &role(),
    ).unwrap();
    assert_eq!(selected.entry, Entry::Maintenance);
    assert_eq!(selected.preflight_saved.entry, Entry::Maintenance);
    assert_eq!(selected.preflight_saved.plan().original_row().unwrap()["max_orders"], 100);
    unchanged(&input);
}

#[test]
fn cloned_all_role_preflight_keeps_the_exact_saved_selection_owner() {
    let input = input(json!({"max_orders":3}));
    let all = all(&input, Entry::Manual).unwrap();
    let cloned = all.clone();
    let first = all.selected(&input.execution,"account","gjx",&role()).unwrap();
    let second = cloned.selected(&input.execution,"account","gjx",&role()).unwrap();
    assert!(first.same(&second));
    assert!(first.preflight_saved.same(&second.preflight_saved));
    unchanged(&input);
}

#[test]
fn equal_settings_from_another_execution_load_cannot_replace_all_role_preflight() {
    let input = input(json!({"max_orders":3}));
    let all = all(&input, Entry::Manual).unwrap();
    let other = ExecutionAdmission::load(&input.store,input.revision.as_deref(),
        &input.destination.path().join("free-rewards-v1.sqlite3")).unwrap();
    assert!(all.selected(&other,"account","gjx",&role()).is_err());
    unchanged(&input);
}

#[test]
fn alias_accounts_cannot_select_the_same_native_role_twice() {
    let input = input(json!({"max_orders":3}));
    assert!(input.execution.preflight_all_dispatch_reads(&[
        ("account".into(),"gjx".into(),role()),
        ("alias".into(),"h365".into(),role()),
    ],Entry::Manual).is_err());
    unchanged(&input);
}

#[test]
fn changed_account_channel_role_server_or_name_cannot_select_another_preflight_owner() {
    let input = input(json!({"max_orders":3}));
    let all = all(&input, Entry::Manual).unwrap();
    assert!(all.selected(&input.execution,"other","gjx",&role()).is_err());
    assert!(all.selected(&input.execution,"account","h365",&role()).is_err());
    for role in [
        Role { rid:8, ..role() },
        Role { server_id:"ns_301".into(), ..role() },
        Role { name:"Other".into(), ..role() },
    ] {
        assert!(all.selected(&input.execution,"account","gjx",&role).is_err());
    }
    unchanged(&input);
}

#[test]
fn queued_preflight_rereads_original_source_bytes_including_whitespace() {
    let input = input(json!({"max_orders":3}));
    let all = all(&input, Entry::Manual).unwrap();
    let saved = all.selected(&input.execution,"account","gjx",&role()).unwrap();
    let path = input.source.path().join("task_params.json");
    let mut raw = std::fs::read(&path).unwrap();
    raw.push(b' ');
    std::fs::write(&path,raw).unwrap();
    assert!(all.recheck().is_err());
    assert!(saved.recheck().is_err());
    unchanged(&input);
}

#[test]
fn source_repair_after_initial_load_requires_a_new_execution_load() {
    let input = input(json!({"auto_speedup":true}));
    let path = input.source.path().join("task_params.json");
    std::fs::write(path,b"{\"dispatch\":{\"max_orders\":3}}").unwrap();
    assert!(all(&input, Entry::Manual).is_err());
    unchanged(&input);
}

#[test]
fn all_role_preflight_refuses_empty_or_invalid_native_role_selection() {
    let input = input(json!({"max_orders":3}));
    assert!(input.execution.preflight_all_dispatch_reads(&[],Entry::Manual).is_err());
    for role in [
        Role { rid:0, ..role() },
        Role { server_id:"300".into(), ..role() },
        Role { name:"".into(), ..role() },
        Role { name:"bad\nname".into(), ..role() },
    ] {
        assert!(input.execution.preflight_dispatch_read("account","gjx",&role,Entry::Manual).is_err());
    }
    unchanged(&input);
}

#[test]
fn accounts30_prepared_read_retains_original_account_owner_without_gating_custody() {
    let input = input(json!({"max_orders":3}));
    let accounts = crate::accounts::Store::new(input.destination.path().join("accounts.protected"));
    let mut row = crate::accounts::NewAccount::temporary(
        "account".into(), "accounts30-secret".into(), crate::login::Channel::Gjx,
    );
    row.binding = Some(crate::accounts::Binding::from(&role()));
    let saved = accounts.add(None, row).unwrap();
    let id = saved.accounts[0].id.clone();
    let one = accounts.select_batch(saved.revision.as_deref(), &[id.clone()]).unwrap();
    let other = accounts.select_batch(saved.revision.as_deref(), &[id.clone()]).unwrap();
    let guard = one.guard_for(&id).unwrap().unwrap();
    let foreign_owner = other.guard_for(&id).unwrap().unwrap();
    let prepared = all(&input, Entry::Manual).unwrap()
        .selected(&input.execution,"account","gjx",&role()).unwrap();
    let original = prepared.clone().bind_account_guard(Some(guard.clone())).unwrap();
    let equal = prepared.bind_account_guard(Some(foreign_owner)).unwrap();
    assert!(original.same(&original.clone()));
    assert!(!original.same(&equal));
    assert!(original.account_guard().unwrap().same(&guard));
    assert!(original.clone().bind_account_guard(Some(guard.clone())).is_err());
    original.check_new_work().unwrap();
    accounts.remove(saved.revision.as_deref(), &id).unwrap();
    original.recheck().unwrap();
    original.recheck_for(&input.execution, "account", "gjx", &role()).unwrap();
    assert!(original.check_new_work().is_err());
    assert!(guard.send_permit().is_err());
    unchanged(&input);
}
