use super::*;
use fixture::{input_scenario_with_settings, Input, ResourceFault};

async fn prepared(fault: ResourceFault) -> (Input, Invocation) {
    let mut care=crate::care::defaults();
    care["dispatch"]["enabled"]=json!(true);
    care["dispatch"]["idle_enabled"]=json!(true);
    let input=Box::pin(input_scenario_with_settings(
        Entry::Maintenance,Fault::None,crate::dispatch_execute::ActionKind::Assignment,
        fault,Some(json!({"max_orders":2,"claim_first":false})),Some(care),
    )).await;
    let invocation=Box::pin(input.session.begin_dispatch_invocation(
        input.authority.admission.clone(),input.rules.clone(),&input.authority.cancel,
    )).await.unwrap().hold_legacy().unwrap();
    (input,invocation)
}

fn no_writes(input: &Input) {
    assert!(!input.commands.lock().unwrap().iter()
        .any(|command|matches!(*command,13018|23802|23804|23806)));
    assert!(!input.destination.path().join("free-rewards-v1.sqlite3").exists());
    assert!(!input.source.path().join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn monitor_fresh_full_assets_orders_and_idle_pool_are_requested_after_original_invocation() {
    let (input,invocation)=Box::pin(prepared(ResourceFault::MonitorSnapshot)).await;
    let start=input.commands.lock().unwrap().len();
    let snapshot=Box::pin(invocation.monitor(&input.session,&input.authority.cancel)).await.unwrap();
    let observed=snapshot.evidence();
    assert_eq!(&input.commands.lock().unwrap()[start..],&[1199,10300,23800,13017,1199]);
    assert_eq!(observed["energy"],701);
    assert_eq!(observed["capacity"],31000);
    assert_eq!(observed["pendingEnergy"],3210);
    assert_eq!(observed["nextOrderAt"],crate::dispatch_execute::tests::NOW+7200);
    assert_eq!(observed["dueOrders"],0);
    assert_eq!(observed["queries"][1]["command"],10300);
    assert_eq!(observed["queries"][1]["responses"].as_array().unwrap().len(),2);
    assert!(observed["serverNow"].as_i64().unwrap()>=crate::dispatch_execute::tests::NOW);
    assert_eq!(observed["grantsExecution"],false);
    snapshot.check_current(&input.session).unwrap();
    let timing = crate::care::planner::finish::Observation::from_monitor(&snapshot, &input.session).unwrap();
    assert_eq!(timing.next_check_delay(1800).unwrap(), 1800);
    assert!(timing.next_check_delay(59).is_err());
    no_writes(&input);
    drop(snapshot);
    drop(invocation);
    input.close().await;
}

#[tokio::test]
async fn monitor_due_orders_and_empty_idle_are_observations_not_permission_to_claim() {
    for fault in [ResourceFault::MonitorDueOrder,ResourceFault::MonitorEmptyPool,ResourceFault::MonitorUnrelated] {
        let (input,invocation)=Box::pin(prepared(fault)).await;
        let snapshot=Box::pin(invocation.monitor(&input.session,&input.authority.cancel)).await.unwrap();
        let observed=snapshot.evidence();
        assert_eq!(observed["pendingEnergy"],0);
        assert_eq!(observed["nextOrderAt"],0);
        assert_eq!(observed["dueOrders"],usize::from(fault==ResourceFault::MonitorDueOrder));
        no_writes(&input);
        drop(snapshot);
        drop(invocation);
        input.close().await;
    }
}

#[tokio::test]
async fn monitor_malformed_missing_or_changed_native_snapshots_never_publish_cached_fallback() {
    for fault in [
        ResourceFault::MonitorZeroCapacity,ResourceFault::MonitorOverflow,
        ResourceFault::MonitorWrongRole,ResourceFault::MonitorMissingRole,
        ResourceFault::MonitorBadFull,ResourceFault::MonitorBadPool,
        ResourceFault::MonitorTailPool,ResourceFault::MonitorLostPool,
        ResourceFault::MonitorLateAssets,ResourceFault::MonitorLateOrders,
        ResourceFault::MonitorSourceAtPool,ResourceFault::MonitorLegacyAtPool,
        ResourceFault::MonitorDayAtPool,
    ] {
        let (input,invocation)=Box::pin(prepared(fault)).await;
        assert!(Box::pin(invocation.monitor(&input.session,&input.authority.cancel)).await.is_err());
        no_writes(&input);
        if fault==ResourceFault::MonitorLostPool {
            assert_eq!(input.commands.lock().unwrap().iter().filter(|command|**command==13017).count(),1);
        }
        drop(invocation);
        input.close().await;
    }
}

#[tokio::test]
async fn monitor_cancelled_invocation_cannot_start_another_fixed_read() {
    let (input,invocation)=Box::pin(prepared(ResourceFault::MonitorSnapshot)).await;
    let before=input.commands.lock().unwrap().clone();
    input.authority.cancel.cancel();
    assert!(Box::pin(invocation.monitor(&input.session,&input.authority.cancel)).await.is_err());
    assert_eq!(*input.commands.lock().unwrap(),before);
    no_writes(&input);
    drop(invocation);
    input.close().await;
}

#[tokio::test]
async fn monitor_result_retains_original_old_client_lock_but_cannot_rebind_changed_settings() {
    let (input,invocation)=Box::pin(prepared(ResourceFault::MonitorSnapshot)).await;
    let snapshot=Box::pin(invocation.monitor(&input.session,&input.authority.cancel)).await.unwrap();
    drop(invocation);
    let writer=std::fs::OpenOptions::new().read(true).write(true)
        .open(input.source.path().join("unattended.lock")).unwrap();
    assert!(fs2::FileExt::try_lock_exclusive(&writer).is_err());
    let path=input.source.path().join("task_params.json");
    let mut bytes=std::fs::read(&path).unwrap();
    bytes.push(b' ');
    std::fs::write(path,bytes).unwrap();
    assert!(snapshot.check_current(&input.session).is_err());
    assert!(crate::care::planner::finish::Observation::from_monitor(&snapshot, &input.session).is_err());
    no_writes(&input);
    drop(snapshot);
    fs2::FileExt::try_lock_exclusive(&writer).unwrap();
    fs2::FileExt::unlock(&writer).unwrap();
    input.close().await;
}

#[tokio::test]
async fn finish22_monitor_timing_refuses_a_foreign_or_closed_original_session() {
    let (input,invocation)=Box::pin(prepared(ResourceFault::MonitorSnapshot)).await;
    let snapshot=Box::pin(invocation.monitor(&input.session,&input.authority.cancel)).await.unwrap();
    let (other,other_invocation)=Box::pin(prepared(ResourceFault::MonitorSnapshot)).await;
    assert!(crate::care::planner::finish::Observation::from_monitor(&snapshot,&other.session).is_err());
    input.session.close().await;
    assert!(crate::care::planner::finish::Observation::from_monitor(&snapshot,&input.session).is_err());
    no_writes(&input);
    no_writes(&other);
    drop(snapshot);
    drop(invocation);
    drop(other_invocation);
    input.close().await;
    other.close().await;
}
