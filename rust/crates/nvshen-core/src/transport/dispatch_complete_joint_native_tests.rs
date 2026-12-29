//! Actual saved AccountStore/RuntimeStore reservation, native Actor/TCP and SQLite.
//! Exercises production dispatch and hangji under original daily ownership.
use super::*;
fn joint_care()->Value{let mut care=crate::care::defaults();care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);for key in["gem","goldtouch","exploration"]{care[key]["enabled"]=json!(false);}care["dispatch"]["enabled"]=json!(true);care["dispatch"]["idle_enabled"]=json!(true);care}
#[tokio::test]
async fn manual_daily_dispatch_uses_native_receipts_without_caretaker_records() {
    Box::pin(manual_daily_dispatch_case(false)).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_dispatch_preserves_joint_idle_and_lost_claim() {
    Box::pin(manual_daily_dispatch_case(true)).await;
}

async fn manual_daily_dispatch_case(local_workspace: bool) {
    for unknown in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let accounts = crate::accounts::Store::new(root.path().join("accounts.protected"));
        let role = crate::dispatch_execute::tests::Fixture::assignment(0).context.role().clone();
        let mut row = crate::accounts::NewAccount::temporary(
            "account".into(), "fixture-password".into(), crate::login::Channel::Gjx,
        );
        row.binding = Some(crate::accounts::Binding {
            rid: role.rid, server_id: role.server_id.clone(), name: role.name.clone(),
        });
        let saved = accounts.add(None, row).unwrap();
        let selection = accounts.select_batch(saved.revision.as_deref(), &[saved.accounts[0].id.clone()]).unwrap();
        let guard = selection.guard_for(&saved.accounts[0].id).unwrap().unwrap();
        let rows = json!({
            "dispatch":{"max_orders":1,"refresh_max":0}, "hangji":{"idle_headroom":2000},
            "actchain":{"retry_keys":["dispatch","hangji"],"skip_finalization":true}
        });
        let mut care = joint_care();
        care["daily"]["enabled"] = json!(false);
        care["dispatch"]["enabled"] = json!(false);
        let input = if local_workspace {
            Box::pin(fixture::complete_local_manual_daily_input(rows, care, guard.clone(), unknown)).await
        } else {
            Box::pin(fixture::complete_daily_input(rows, care, guard.clone(), false, false, unknown)).await
        };
        let original = if local_workspace { input.destination.path().join("legacy") }
            else { input.source.path().to_owned() };
        let settings_path = input.destination.path().join("settings.protected");
        let before_settings = std::fs::read(&settings_path).unwrap();
        let accounts_path = root.path().join("accounts.protected");
        let before_accounts = std::fs::read(&accounts_path).unwrap();
        let raw = (!local_workspace).then(||std::fs::read(original.join("task_params.json")).unwrap());
        let (input, result) = Box::pin(input.manual_daily_joint(guard, unknown, unknown)).await;
        let result = result.unwrap();
        assert_eq!(result.pending, unknown, "{}", result.summary.detail);
        assert_eq!(result.summary.kind, if unknown { Kind::Pending } else { Kind::Completed },
            "{}", result.summary.detail);
        assert_eq!(std::fs::read(settings_path).unwrap(), before_settings);
        assert_eq!(std::fs::read(accounts_path).unwrap(), before_accounts);
        assert_eq!(std::fs::read(original.join("unattended.lock")).unwrap(), b"");
        if let Some(raw) = raw {
            assert_eq!(std::fs::read(original.join("task_params.json")).unwrap(), raw);
        } else {
            assert!(!original.join("task_params.json").exists());
            assert!(!original.join("unattended_settings.json").exists());
            assert!(!original.join("unattended.json").exists());
        }
        for name in ["caretaker.protected", "caretaker-events.sqlite3", "caretaker-journal.protected"] {
            assert!(!input.destination.path().join(name).exists(), "{name}");
        }
        let db = rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3")).unwrap();
        let stored: Vec<(String, String)> = db.prepare(
            "SELECT state, before_json FROM dispatch_claim_receipts_v1 ORDER BY id"
        ).unwrap().query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap().collect::<Result<_,_>>().unwrap();
        if unknown {
            assert_eq!(writes(&input), vec![23806]);
            assert!(stored.iter().any(|(state, _)| state != "confirmed"));
        } else {
            assert!(writes(&input).contains(&23802));
            assert!(result.summary.done > 0);
            assert!(!writes(&input).contains(&23804));
            if local_workspace {
                assert_eq!(writes(&input).iter().filter(|&&cmd|cmd==13018).count(), 1);
            }
            assert!(stored.iter().all(|(state, _)| state == "confirmed"));
        }
        assert!(stored.iter().any(|(_, json)| json.contains("ManualDaily")));
        if local_workspace {
            assert!(stored.iter().any(|(_, json)| json.contains("store-captured-dispatch-local-v1")));
        }
        assert!(stored.iter().any(|(_, json)| json.contains(
            &format!("\"manualDailyRefreshDiamonds\":{unknown}")
        )));
        drop(db);
        input.close().await;
    }
}

#[inline(never)]fn joint_case(headroom:bool,unknown:bool,claim_unknown:bool,actions:bool,terminal_fault:u8)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
    let root=tempfile::tempdir().unwrap();let accounts=crate::accounts::Store::new(root.path().join("accounts.protected"));let role=crate::dispatch_execute::tests::Fixture::assignment(0).context.role().clone();
    let mut row=crate::accounts::NewAccount::temporary("account".into(),"fixture-password".into(),crate::login::Channel::Gjx);row.binding=Some(crate::accounts::Binding{rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone()});let saved=accounts.add(None,row).unwrap();let selection=accounts.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();let guard=selection.guard_for(&saved.accounts[0].id).unwrap().unwrap();
    let rows=json!({"dispatch":{"max_orders":if claim_unknown||actions{1}else{0},"refresh_max":0,"unknown":[false,0]},"hangji":{"dry_run":false,"idle_headroom":if headroom{0}else{2000}},"actchain":{"claim_passes":false,"claim_festival":false}});
    let mut care=joint_care();if headroom{care["dispatch"]["idle_headroom"]=json!(0);}
    let input=Box::pin(fixture::complete_daily_input(rows,care,guard,headroom,unknown,claim_unknown)).await;let before=std::fs::read(input.source.path().join("task_params.json")).unwrap();let protected=std::fs::read(input.destination.path().join("settings.protected")).unwrap();
    let(input,result)=Box::pin(input.complete_daily_joint(selection,&accounts,unknown||claim_unknown,terminal_fault)).await;let dispatch=result.dispatch.unwrap();assert_eq!(result.restart_preserves_pending,terminal_fault!=7);assert_eq!(result.next_day_does_not_reserve,terminal_fault!=7);assert!(result.alias_cannot_rebind);assert_eq!(result.replacement_pending_preserved,unknown||claim_unknown);assert_eq!(result.proof_valid_before,!matches!(terminal_fault,5|6));assert_eq!(result.proof_valid_after,!matches!(terminal_fault,1|2|5|6));assert_eq!(result.reported_dispatch,!claim_unknown);assert_eq!(result.still_pending,terminal_fault!=7);if terminal_fault==7{assert!(result.idle_lock_released_after_settlement);}
    if (3..=6).contains(&terminal_fault){assert!(result.reported_dispatch);assert_eq!(dispatch.summary.kind,Kind::Completed);assert_eq!(writes(&input),Vec::<u16>::new());}
    else if claim_unknown{assert!(dispatch.pending);assert!(!result.reported_hangji);assert_eq!(writes(&input),vec![23806]);}
    else if unknown{assert!(dispatch.pending);assert_eq!(dispatch.summary.kind,Kind::Completed);assert!(!result.reported_hangji);assert_eq!(writes(&input),vec![13018]);}
    else{assert!(!dispatch.pending);assert!(result.reported_hangji);
        let recorded=result.hangji_native_at.unwrap();let native=result.last_native_at.unwrap();assert!(recorded>=native);assert!(recorded<native+10);
        let hangji=result.hangji.unwrap().unwrap();assert!(!hangji.pending);
        if actions{assert!(writes(&input).contains(&23802));assert!(dispatch.summary.done>0);let db=rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3")).unwrap();let count:u32=db.query_row("SELECT COUNT(*) FROM dispatch_claim_receipts_v1 WHERE state='confirmed' AND before_json LIKE '%dispatch-mutation-original-v1%'",[],|row|row.get(0)).unwrap();assert_eq!(count,dispatch.summary.done as u32);}
        else{assert_eq!(writes(&input),vec![13018]);}if headroom{assert_eq!(hangji.summary.done,1);}else{assert_eq!(hangji.summary.done,0);}}
    assert_eq!(std::fs::read(input.source.path().join("task_params.json")).unwrap(),before);assert_eq!(std::fs::read(input.destination.path().join("settings.protected")).unwrap(),protected);input.close().await;
})}
#[tokio::test]async fn daily_joint_maintenance_idle_and_later_hangji_keep_two_separate_real_steps_without_third_claim(){joint_case(false,false,false,false,0).await;}
#[tokio::test]async fn daily_joint_maintenance_headroom_deferred_but_independent_saved_hangji_really_claims(){joint_case(true,false,false,false,0).await;}
#[tokio::test]async fn daily_joint_dispatch_confirmed_prefix_survives_independent_hangji_unknown(){joint_case(true,true,false,false,0).await;}

#[tokio::test]
async fn daily_joint_original_dispatch_unknown_claim_does_not_report_dispatch_or_reuse_maintenance_idle(){
    joint_case(false,false,true,false,0).await;
}

#[tokio::test]async fn daily_joint_each_real_assignment_consumption_retains_same_budget_chain_and_exact_committed_rows(){joint_case(false,false,false,true,0).await;}
#[tokio::test]async fn daily_joint_completed_assignment_whole_row_change_invalidates_private_fact_without_replay(){joint_case(false,false,false,true,1).await;}
#[tokio::test]async fn daily_joint_equal_byte_reward_database_replacement_cannot_rebind_terminal_after_commit(){joint_case(false,false,false,true,2).await;}

#[tokio::test]async fn daily_joint_cancel_after_dispatch_report_preserves_prefix_and_sends_no_independent_idle(){joint_case(true,false,false,false,3).await;}
#[tokio::test]async fn daily_joint_same_byte_source_replacement_between_steps_keeps_dispatch_and_stops_independent_idle(){joint_case(true,false,false,false,4).await;}

#[tokio::test]async fn daily_joint_independent_hangji_rechecks_the_original_maintenance_lock_at_every_boundary(){joint_case(true,false,false,false,5).await;}
#[tokio::test]async fn daily_joint_late_original_python_idle_pending_between_steps_never_sends_another_claim(){joint_case(true,false,false,false,6).await;}


#[inline(never)]fn standalone_hangji_case(fault:u8)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
    let root=tempfile::tempdir().unwrap();let accounts=crate::accounts::Store::new(root.path().join("accounts.protected"));let role=crate::dispatch_execute::tests::Fixture::assignment(0).context.role().clone();
    let mut row=crate::accounts::NewAccount::temporary("account".into(),"fixture-password".into(),crate::login::Channel::Gjx);row.binding=Some(crate::accounts::Binding{rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone()});let saved=accounts.add(None,row).unwrap();let selection=accounts.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();let guard=selection.guard_for(&saved.accounts[0].id).unwrap().unwrap();
    let mut care=joint_care();care["dispatch"]["enabled"]=json!(false);care["dispatch"]["idle_headroom"]=json!(0);
    let rows=json!({"dispatch":{"max_orders":0,"refresh_max":0},"hangji":{"dry_run":false,"idle_headroom":0},"actchain":{"claim_passes":false,"claim_festival":false}});
    let input=Box::pin(fixture::complete_standalone_hangji_input(rows,care,guard,fault==2)).await;let source=std::fs::read(input.source.path().join("task_params.json")).unwrap();let protected=std::fs::read(input.destination.path().join("settings.protected")).unwrap();
    let(input,result)=Box::pin(input.complete_standalone_hangji(selection,&accounts,fault==1)).await;let run=result.run.unwrap();assert!(result.restart_refuses);
    if fault==0{assert!(!run.pending);assert!(result.reported);assert!(result.prefix_valid);assert_eq!(run.summary.done,1);assert_eq!(writes(&input),vec![13018]);assert!(!result.idle_lock.exists());}
    else if fault==1{assert!(!run.pending);assert!(result.reported);assert!(result.prefix_valid);assert_eq!(run.summary.task,"hangji");assert_eq!(run.summary.kind,Kind::Failed);assert_eq!(run.summary.remaining_rewards,1);assert_eq!(writes(&input),Vec::<u16>::new());assert_eq!(std::fs::read(&result.idle_lock).unwrap(),b"original-python-owner");}
    else{assert!(run.pending);assert!(!result.reported);assert_eq!(writes(&input),vec![13018]);assert!(std::fs::read(&result.idle_lock).unwrap().starts_with(b"rust-idle-"));let db=rusqlite::Connection::open(input.destination.path().join("free-rewards-v1.sqlite3")).unwrap();let pending:u32=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE task='hangji' AND state IN ('reserved','attempted')",[],|row|row.get(0)).unwrap();assert_eq!(pending,1);}
    assert_eq!(std::fs::read(input.source.path().join("task_params.json")).unwrap(),source);assert_eq!(std::fs::read(input.destination.path().join("settings.protected")).unwrap(),protected);input.close().await;
})}
#[tokio::test]async fn daily_standalone_hangji_without_dispatch_uses_original_idle_lock_and_real_receipt(){standalone_hangji_case(0).await;}
#[tokio::test]async fn daily_standalone_hangji_preserves_foreign_original_idle_lock_without_send(){standalone_hangji_case(1).await;}
#[tokio::test]async fn daily_standalone_hangji_unknown_keeps_own_original_lock_and_restart_fence(){standalone_hangji_case(2).await;}

#[tokio::test]async fn daily_joint_real_prefix_settles_with_unstarted_tail_and_releases_original_idle_owner(){joint_case(true,false,false,false,7).await;}

#[path="dispatch_idle_confirm_native_tests.rs"]
mod confirm_wait;
