use super::*;
use crate::economic_callers::dispatch_plan::receipts::fixture::{imported, Input};
use serde_json::json;

fn roles() -> Vec<(String, String, Role)> {
    (1..=12)
        .map(|index| {
            (
                format!("account{index}"),
                "gjx".into(),
                Role {
                    rid: index,
                    server_id: "ns_300".into(),
                    name: format!("Role{index}"),
                    level: 30,
                },
            )
        })
        .collect()
}
fn all(input: &Input) -> AllRolesReadPreflight {
    input
        .execution
        .preflight_all_dispatch_reads(&roles(), Entry::Manual)
        .unwrap()
}
fn no_ledgers(input: &Input) {
    assert!(!input
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
    assert!(!input.source.path().join("idle_reward_receipts").exists());
    assert!(!input
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
    assert!(!input
        .destination
        .path()
        .join("run-history-v1.sqlite3")
        .exists());
}

#[test]
fn public_all_twelve_saved_roles_are_checked_without_creating_ledgers_or_idle_locks() {
    let input = imported(
        json!({"max_orders":3,"auto_refresh":true,
        "stop_on_coin":false,"unlimited":true}),
        Entry::Manual,
    );
    let before = std::fs::read(input.source.path().join("task_params.json")).unwrap();
    all(&input).public_preflight().unwrap();
    assert_eq!(
        std::fs::read(input.source.path().join("task_params.json")).unwrap(),
        before
    );
    no_ledgers(&input);
}

#[test]
fn public_last_role_legacy_unknown_refuses_whole_selection_without_rewriting_it() {
    for key in ["dispatch", "hangji", "guildbox"] {
        let input = imported(json!({"max_orders":3}), Entry::Manual);
        let identity = crate::spending::identity("account12", "gjx", 12, "ns_300").unwrap();
        let bytes = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
            identity:{"daily_blocked":{key:"original-unknown"}}
        }}))
        .unwrap();
        let path = input.source.path().join("unattended.json");
        std::fs::write(&path, &bytes).unwrap();
        assert!(all(&input).public_preflight().is_err(), "{key}");
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        no_ledgers(&input);
    }
}

#[test]
fn public_claim_only_dry_and_zero_keep_their_original_distinct_scope() {
    for options in [
        json!({"dry_run":true}),
        json!({"max_orders":0}),
        json!({"claim_only":true}),
    ] {
        let input = imported(options.clone(), Entry::Manual);
        let identity = crate::spending::identity("account12", "gjx", 12, "ns_300").unwrap();
        std::fs::write(
            input.source.path().join("unattended.json"),
            serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
                identity:{"daily_blocked":{"hangji":"unknown"}}
            }}))
            .unwrap(),
        )
        .unwrap();
        all(&input).public_preflight().unwrap();
        no_ledgers(&input);
        if options["claim_only"] != true {
            assert!(!input.source.path().join("unattended.lock").exists());
        }
    }
}

#[test]
fn public_existing_idle_lock_and_pending_diamond_rows_are_preserved_not_reset() {
    let input = imported(json!({"max_orders":3}), Entry::Manual);
    let native = crate::spending::identity("account", "gjx", 7, "ns_300").unwrap();
    let idle = crate::legacy_idle::Guard::acquire(
        input.source.path(),
        7,
        "ns_300",
        crate::receipts::Journal::new(&input.destination.path().join("free-rewards-v1.sqlite3")),
        &native,
    )
    .unwrap();
    let prepared = input
        .execution
        .preflight_dispatch_read("account", "gjx", input.saved.role(), Entry::Manual)
        .unwrap();
    assert!(prepared.public_preflight().is_err());
    drop(idle);
    prepared.public_preflight().unwrap();
    let input = imported(
        json!({"max_orders":3,"auto_refresh":true,
        "stop_on_coin":false}),
        Entry::Manual,
    );
    let path = input.source.path().join("diamond_spending.sqlite3");
    let gate = crate::spending::Gate::new(
        &path,
        "account12",
        "gjx",
        12,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    let debit = gate
        .begin(
            "dispatch",
            30,
            2000,
            1_793_000_000,
            crate::spending::Options::default(),
        )
        .unwrap();
    drop(debit);
    let before = std::fs::read(&path).unwrap();
    assert!(all(&input).public_preflight().is_err());
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert!(!input
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}
