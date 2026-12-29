use super::*;
use crate::transport::tower_sweep_tests::{row, Case, Harness, State};

fn engine(h: &Harness) -> TowerEngine<'_> {
    TowerEngine::new(Context {
        session: &h.session,
        role: &h.role,
        scope: &h.scope,
        clock: &h.clock,
        admission: &h.admission,
        account: "fixture",
        channel: "gjx",
        cancel: &h.cancel,
    })
    .unwrap()
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_exact_two_free_one20_and_last_sweep_share_one_original_lease() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let before_params = std::fs::read(h.source.path().join("task_params.json")).unwrap();
    let before_care = std::fs::read(h.source.path().join("unattended_settings.json")).unwrap();
    let result = engine(&h).run().await;
    assert_eq!(result.kind, Kind::Completed);
    assert_eq!(result.done, 3);
    assert_eq!(result.remaining_rewards, 0);
    assert!(result.detail.contains("通天塔"));
    assert!(result.detail.contains("购买1次"));
    assert_eq!(
        h.sweep_states(),
        vec!["confirmed", "confirmed", "confirmed"]
    );
    let db = h.db();
    let totals: (u32, u32, u32) = db
        .query_row(
            "SELECT COUNT(*),SUM(reserved),SUM(spent) FROM entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(totals, (1, 20, 20));
    let links: u32 = db
        .query_row("SELECT COUNT(*) FROM tower_funding_links", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(links, 1);
    let mut statement = db.prepare("PRAGMA table_info(entries)").unwrap();
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        columns,
        [
            "id", "identity", "day", "category", "reserved", "spent", "income", "state", "created",
            "updated"
        ]
    );
    assert!(result
        .evidence
        .iter()
        .filter(|row| row["kind"] == "committed-tower-prefix")
        .all(|row| row["exactItemLootEstablished"] == false));
    assert_eq!(
        std::fs::read(h.source.path().join("task_params.json")).unwrap(),
        before_params
    );
    assert_eq!(
        std::fs::read(h.source.path().join("unattended_settings.json")).unwrap(),
        before_care
    );
    drop(statement);
    drop(db);
    assert!(!h.lock_exists());
    assert_eq!(h.finish().await.mutations, vec![11324, 11324, 11321, 11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_free_only_and_missing_explicit_paid_origin_keep_two_confirmed_sweeps()
{
    for original in [
        None,
        Some(json!({})),
        Some(json!({"times":3,"max_buy":0})),
    ] {
        let h = Harness::new(Case::Success, original, State::default()).await;
        let result = engine(&h).run().await;
        assert_eq!(result.kind, Kind::Deferred);
        assert_eq!(result.done, 2);
        assert_eq!(result.remaining_rewards, 1);
        assert!(result.detail.contains("通天塔"));
        assert_eq!(h.sweep_states(), vec!["confirmed", "confirmed"]);
        let debit_tables:u32 = h.db().query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('entries','tower_first_buys','tower_funding_links')",
            [],|row|row.get(0),
        ).unwrap();
        assert_eq!(debit_tables, 0);
        assert!(!h.lock_exists());
        assert_eq!(h.finish().await.mutations, vec![11324, 11324]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_zero_times_has_no_queries_lock_database_or_default_purchase() {
    let mut saved = row();
    saved["times"] = json!(0);
    let h = Harness::new(Case::Success, Some(saved), State::default()).await;
    let result = engine(&h).run().await;
    assert_eq!(result.kind, Kind::Skipped);
    assert_eq!(result.done, 0);
    assert!(!h.source.path().join("diamond_spending.sqlite3").exists());
    assert!(!h.source.path().join("unattended.lock").exists());
    assert!(!h.source.path().join("tower_receipts").exists());
    assert!(h.finish().await.commands.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_dry_run_reads_only_and_never_acquires_mutation_admission() {
    let mut saved = row();
    saved["dry_run"] = json!(true);
    let h = Harness::new(Case::Success, Some(saved), State::default()).await;
    let result = engine(&h).run().await;
    assert_eq!(result.kind, Kind::Queried);
    assert_eq!(result.done, 0);
    assert!(result.detail.contains("仅查看"));
    assert!(!h.source.path().join("diamond_spending.sqlite3").exists());
    assert!(!h.source.path().join("unattended.lock").exists());
    assert!(result
        .evidence
        .iter()
        .all(|row| row["mutationAuthorized"] == false));
    assert_eq!(
        h.finish().await.commands,
        vec![11320, 10400, 20030, 10300, 1199]
    );
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_ready_no_floor_and_combat_stop_before_lease() {
    for (case, initial, change) in [
        (
            Case::Success,
            State {
                daily: 3,
                ..State::default()
            },
            "none",
        ),
        (
            Case::Success,
            State {
                floor: 0,
                ..State::default()
            },
            "none",
        ),
        (Case::Success, State::default(), "uncleared"),
        (Case::InCombat, State::default(), "none"),
    ] {
        let mut saved = row();
        if change == "uncleared" {
            saved["sweep_to"] = json!(78);
        }
        let h = Harness::new(case, Some(saved), initial).await;
        let result = engine(&h).run().await;
        assert!(matches!(
            result.kind,
            Kind::Completed | Kind::Skipped | Kind::Deferred
        ));
        assert_eq!(result.done, 0);
        assert!(result.detail.contains("通天塔"));
        assert!(!result.detail.contains("Blocked"));
        assert!(!result.detail.contains("Idle"));
        assert!(!h.source.path().join("diamond_spending.sqlite3").exists());
        assert!(!h.source.path().join("unattended.lock").exists());
        assert!(h.finish().await.mutations.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_existing_purchased_quota_never_authorizes_a_second_purchase() {
    let h = Harness::new(
        Case::Success,
        Some(row()),
        State {
            count: 1,
            bought: 1,
            daily: 2,
            ..State::default()
        },
    )
    .await;
    let result = engine(&h).run().await;
    assert_eq!(result.kind, Kind::Completed);
    assert_eq!(result.done, 1);
    assert_eq!(result.remaining_rewards, 0);
    assert!(result.detail.contains("购买0次"));
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_saved_lower_cleared_target_and_times_are_frozen_for_the_run() {
    let mut saved = row();
    saved["times"] = json!(2);
    saved["sweep_to"] = json!(55);
    let h = Harness::new(Case::Success, Some(saved), State::default()).await;
    let result = engine(&h).run().await;
    assert_eq!(result.kind, Kind::Completed);
    assert_eq!(result.done, 2);
    assert_eq!(result.remaining_rewards, 1);
    assert!(result.detail.contains("购买0次"));
    assert_eq!(h.finish().await.mutations, vec![11324, 11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_unknown_after_wire_is_failed_so_mixed_batch_must_stop() {
    for case in [
        Case::WrongDaily,
        Case::Disconnect,
        Case::RoleRestore,
        Case::DayChange,
    ] {
        let h = Harness::new(case, Some(row()), State::default()).await;
        let result = engine(&h).run().await;
        assert_eq!(result.kind, Kind::Failed, "{case:?}");
        assert_ne!(
            result.kind,
            Kind::Pending,
            "service stops on Failed, not generic Pending"
        );
        assert_eq!(result.done, 0);
        assert!(result.detail.contains("通天塔执行中止"));
        assert_eq!(h.sweep_states(), vec!["attempted"]);
        assert!(h.lock_exists());
        assert_eq!(h.finish().await.mutations, vec![11324]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_unknown_second_sweep_preserves_only_committed_partial_progress() {
    let h = Harness::new(Case::SecondWrongDaily, Some(row()), State::default()).await;
    let result = engine(&h).run().await;
    assert_eq!(result.kind, Kind::Failed);
    assert_eq!(result.done, 1);
    assert_eq!(result.remaining_rewards, 2);
    assert!(result.detail.contains("已确认扫荡1次"));
    assert_eq!(h.sweep_states(), vec!["confirmed", "attempted"]);
    assert!(h.lock_exists());
    assert_eq!(h.finish().await.mutations, vec![11324, 11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_unconstructible_readsets_never_start_mutation() {
    for case in [Case::WalletRole, Case::NoQuota] {
        let h = Harness::new(case, Some(row()), State::default()).await;
        let result = engine(&h).run().await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 0);
        assert!(!h.source.path().join("diamond_spending.sqlite3").exists());
        assert!(!h.source.path().join("unattended.lock").exists());
        assert!(h.finish().await.mutations.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_tower_engine_non_sweep_mode_is_not_erased_by_public_projection() {
    let mut saved = row();
    saved["mode"] = json!("challenge");
    let h = Harness::new(Case::Success, Some(saved), State::default()).await;
    assert!(TowerEngine::new(Context {
        session: &h.session,
        role: &h.role,
        scope: &h.scope,
        clock: &h.clock,
        admission: &h.admission,
        account: "fixture",
        channel: "gjx",
        cancel: &h.cancel,
    })
    .is_err());
    assert!(h.finish().await.commands.is_empty());
}

#[test]
fn tower_public35_registration_enables_canonical_without_reward_or_fast_alias_authority() {
    for task in ["tower", "fx_tower"] {
        assert_eq!(crate::tasks::ENABLED.contains(&task), task == "tower");
        assert!(!crate::receipts::TASKS.contains(&task));
    }
}

#[cfg(test)]
#[path = "tower_engine_boundary03_diagnostic_tests.rs"]
#[rustfmt::skip]
mod boundary03_diagnostic_tests;

#[cfg(test)]
#[path = "tower_engine_boundary03_availability_tests.rs"]
#[rustfmt::skip]
mod boundary03_availability_tests;

#[cfg(test)]
#[path = "tower_engine_reservation04_tests.rs"]
#[rustfmt::skip]
mod reservation04_tests;

#[cfg(windows)]
#[tokio::test]
async fn tower_manual_false_native_claimed_daily_still_confirms_requested_free_and_one20_purchase() {
    for (times,max_buy,expected) in [(2,0,vec![11324,11324]),(3,1,vec![11324,11324,11321,11324])] {
        let mut saved=row();saved["times"]=json!(times);saved["max_buy"]=json!(max_buy);saved["daily_only"]=json!(false);
        let h=Harness::new(Case::Success,Some(saved),State{daily:3,..State::default()}).await;
        let raw=std::fs::read(h.source.path().join("task_params.json")).unwrap();
        let result=engine(&h).run().await;
        assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,times as usize);assert_eq!(result.remaining_rewards,0);
        assert_eq!(h.sweep_states(),vec!["confirmed";times as usize]);
        let db=h.db();let markers:Vec<u8>=db.prepare("SELECT quote_json FROM tower_sweeps ORDER BY rowid").unwrap()
            .query_map([],|r|r.get::<_,String>(0)).unwrap().map(|row|serde_json::from_str::<Value>(&row.unwrap()).unwrap()["daily_before"].as_u64().unwrap() as u8).collect();
        assert_eq!(markers,if times==2{vec![10,9]}else{vec![10,9,15]});
        let debit:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name='entries'",[],|r|r.get(0)).unwrap();
        assert_eq!(debit,u32::from(max_buy==1));
        if max_buy==1{let spent:u32=db.query_row("SELECT SUM(spent) FROM entries WHERE state='confirmed'",[],|r|r.get(0)).unwrap();assert_eq!(spent,20);}
        drop(db);assert_eq!(std::fs::read(h.source.path().join("task_params.json")).unwrap(),raw);assert!(!h.lock_exists());
        assert_eq!(h.finish().await.mutations,expected);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn tower_manual_false_native_unknown_quota_keeps_original_receipt_and_never_replays() {
    let mut saved=row();saved["times"]=json!(2);saved["max_buy"]=json!(0);saved["daily_only"]=json!(false);
    let h=Harness::new(Case::AckOnly,Some(saved),State{daily:3,..State::default()}).await;
    let result=engine(&h).run().await;assert_eq!(result.kind,Kind::Failed);assert_eq!(result.done,0);
    assert_eq!(h.sweep_states(),vec!["attempted"]);assert!(h.lock_exists());
    let retry=engine(&h).run().await;assert_eq!(retry.kind,Kind::Failed);assert_eq!(retry.done,0);
    assert_eq!(h.sweep_states(),vec!["attempted"]);assert_eq!(h.finish().await.mutations,vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn tower_original_metadata_actual_native_preserves_raw_options_and_uses_saved_zero_purchase_cap(){
  for (times,max_buy) in [(2,0),(3,1)]{
    let mut saved=row();saved["times"]=json!(times);saved["max_buy"]=json!(max_buy);
    saved["future"]=json!({"off":false,"zero":0,"null":null,"empty":[]});saved["challenge"]=json!(true);
    let h=Harness::new(Case::Success,Some(saved.clone()),State::default()).await;
    let bytes=std::fs::read(h.source.path().join("task_params.json")).unwrap();let result=engine(&h).run().await;
    assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,times as usize);assert_eq!(h.sweep_states(),vec!["confirmed";times as usize]);
    let db=h.db();let mut query=db.prepare("SELECT quote_json FROM tower_sweeps ORDER BY rowid").unwrap();
    let quotes=query.query_map([],|r|r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    for quote in quotes{let quote:Value=serde_json::from_str(&quote).unwrap();assert_eq!(quote["options"]["future"],saved["future"]);assert_eq!(quote["options"]["challenge"],true);assert_eq!(quote["options"]["max_buy"],max_buy);}
    let entries:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name='entries'",[],|r|r.get(0)).unwrap();assert_eq!(entries,u32::from(max_buy==1));
    if max_buy==1{let debit:u32=db.query_row("SELECT SUM(spent) FROM entries WHERE state='confirmed'",[],|r|r.get(0)).unwrap();assert_eq!(debit,20);}
    drop(query);drop(db);assert_eq!(std::fs::read(h.source.path().join("task_params.json")).unwrap(),bytes);
    assert_eq!(h.finish().await.mutations,if max_buy==0{vec![11324,11324]}else{vec![11324,11324,11321,11324]});
  }
}
