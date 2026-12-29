//! Saved-account, RuntimeStore, service, Actor and real 13018 confirmation fixture.
use super::*;
use crate::receipts::idle_confirm_wait_fixture::{self as wait, Change};

// Keep the original settings source alive through the real updater assertion.
pub(crate) struct Donor { _source:tempfile::TempDir, destination:tempfile::TempDir }
impl Donor { pub(crate) fn path(&self)->&std::path::Path { self.destination.path() } }

#[inline(never)]
pub(crate) fn scenario(standalone:bool,change:Change)->std::pin::Pin<Box<dyn std::future::Future<Output=Donor>>>{
    scenario_phase(standalone,false,change)
}
#[inline(never)]
pub(crate) fn scenario_phase(standalone:bool,independent:bool,change:Change)->std::pin::Pin<Box<dyn std::future::Future<Output=Donor>>>{Box::pin(async move{
    assert!(!standalone||!independent);
    let accounts_root=tempfile::tempdir().unwrap();
    let accounts=crate::accounts::Store::new(accounts_root.path().join("accounts.protected"));
    let role=crate::dispatch_execute::tests::Fixture::assignment(0).context.role().clone();
    let mut row=crate::accounts::NewAccount::temporary("account".into(),"fixture-password".into(),crate::login::Channel::Gjx);
    row.binding=Some(crate::accounts::Binding{rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone()});
    let saved=accounts.add(None,row).unwrap();
    let selection=accounts.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
    let guard=selection.guard_for(&saved.accounts[0].id).unwrap().unwrap();
    let mut care=crate::care::defaults();care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in ["gem","goldtouch","exploration"]{care[key]["enabled"]=json!(false);}
    care["dispatch"]["enabled"]=json!(!standalone);care["dispatch"]["idle_enabled"]=json!(true);
    if standalone||independent{care["dispatch"]["idle_headroom"]=json!(0);}
    let rows=json!({"dispatch":{"max_orders":0,"refresh_max":0},"hangji":{"dry_run":false,"idle_headroom":0},"actchain":{"claim_passes":false,"claim_festival":false}});
    // Both peers return a valid typed ACK and a genuinely reset final pool.
    // The only fault is committed by the second SQL connection during confirm.
    let mut input=if standalone{Box::pin(complete_standalone_hangji_input(rows,care,guard,false)).await}
        else{Box::pin(complete_daily_input(rows,care,guard,independent,false,false)).await};
    let source_bytes=std::fs::read(input.source.path().join("task_params.json")).unwrap();
    let protected_path=input.destination.path().join("settings.protected");let protected_bytes=std::fs::read(&protected_path).unwrap();
    let settings=crate::settings::Store::new(protected_path.clone());let settings_snapshot=settings.snapshot().unwrap();
    let runtime_path=input.destination.path().join("caretaker.protected");
    let runtime=crate::care::runtime_store::Store::new(runtime_path.clone()).unwrap();runtime.set_enabled(None,true).unwrap();
    let previous=runtime.snapshot().unwrap();let all=accounts.snapshot().unwrap();
    let original=input.execution.daily_complete_original().unwrap();
    let plan=previous.ledger.plan_native_complete_v8(&all.accounts,&settings_snapshot.care,crate::dispatch_execute::tests::NOW,&original).unwrap().unwrap();
    let reservation=runtime.reserve_selected(previous.revision.as_deref(),&plan,&selection).unwrap();
    let bound=runtime.bind_daily190(&reservation,&plan,&input.execution,&selection).unwrap();
    let guard=selection.guard_for(&saved.accounts[0].id).unwrap().unwrap();
    let owner=bound.select(guard.clone(),"account","gjx",&role).unwrap();
    let key=if standalone{"hangji"}else{"dispatch"};
    assert!(owner.complete_step_qualified_v8(key).unwrap(),"Requires true production qualification");
    for prior in owner.complete_keys_v8().unwrap().to_vec().iter().take_while(|prior|prior.as_str()!=key){owner.complete_step_not_started_v8(prior).unwrap();}
    if independent{
        assert_eq!(settings_snapshot.care["dispatch"]["idle_headroom"],0);
        assert_eq!(owner.complete_keys_v8().unwrap().iter().position(|key|key=="hangji"),owner.complete_keys_v8().unwrap().iter().position(|key|key=="dispatch").map(|at|at+1));
    }
    let journal_path=input.destination.path().join("free-rewards-v1.sqlite3");
    let registration=wait::arm(&journal_path,change).unwrap();
    let(session,(first,retry))=crate::login::service::LoginService::idle_confirm_wait_complete_v8_fixture(
        input.session,input.execution.clone(),role.clone(),input._lease_root.path(),
        input.authority.account_lease.take().unwrap(),input.authority.role_lease.take().unwrap(),guard,owner.clone(),key,
    ).await;
    input.session=session;
    let observation=registration.finish().unwrap();
    assert!(observation.busy_callbacks>0);assert!(observation.locked_after_worker_commit);
    let retry_error=retry.err().expect("Same selected owner may not recreate or replay a started step");
    assert!(retry_error.contains("完整日常步骤已开始或已报告"),"{retry_error}");
    let first=first.unwrap();let unknown=change!=Change::Control;
    assert_eq!(first.pending,unknown);
    assert_eq!(owner.complete_step_reported_v8(key).unwrap().is_none(),unknown&&!independent);
    assert_eq!(input.commands.lock().unwrap().iter().copied().filter(|cmd|matches!(cmd,13018|23806|23802|23804)).collect::<Vec<_>>(),vec![13018]);
    let packets=input.session.cached().await;
    let ack=packets.iter().rev().find(|packet|packet.command==13018).unwrap();
    assert!(ack.tail.is_empty());assert_eq!(ack.data.as_ref().unwrap()["code"],1);
    let pool=packets.iter().rev().find(|packet|packet.command==13017).unwrap();
    assert!(pool.tail.is_empty());assert_eq!(pool.data.as_ref().unwrap()["hook_time"],0);
    assert_eq!(observation.original.state,"attempted");assert!(observation.original.after.is_none());
    let mut expected=observation.original.clone();
    match change{
        Change::Control=>{},
        Change::Cycle=>{expected.cycle.push_str("-legal-changed");assert!(expected.cycle.len()<=256);assert!(!expected.cycle.chars().any(char::is_control));},
        Change::BeforeRaw=>{expected.before.push(' ');assert_eq!(serde_json::from_str::<Value>(&expected.before).unwrap(),serde_json::from_str::<Value>(&observation.original.before).unwrap());},
    }
    assert_eq!(observation.committed,expected,"Worker must preserve every other original raw field");
    let db=rusqlite::Connection::open(&journal_path).unwrap();let persisted=wait::row(&db,Some(&expected.id)).unwrap();
    if unknown{
        assert_eq!(persisted,expected,"Failed confirmation must leave the attempted row and NULL after untouched");
        assert_eq!(first.summary.kind,if independent{crate::free_rewards::Kind::Completed}else{crate::free_rewards::Kind::Pending});
        if independent{assert!(owner.complete_step_reported_v8("dispatch").unwrap().is_some());}
        assert!(owner.complete_step_reported_v8("hangji").unwrap().is_none());
    }else{
        let mut fields=persisted.clone();fields.state="attempted".into();fields.after=None;
        assert_eq!(fields,expected,"Successful confirmation must retain the exact original id/input");
        assert_eq!(persisted.state,"confirmed");
        let after=serde_json::from_str::<Value>(persisted.after.as_deref().unwrap()).unwrap();
        crate::free_rewards::validate_idle_terminal_raw(&serde_json::from_str(&persisted.before).unwrap(),&after).unwrap();
        assert_eq!(first.summary.kind,crate::free_rewards::Kind::Completed);
    }
    drop(db);
    let journal=crate::receipts::Journal::new(&journal_path);
    let identity=crate::spending::identity("account","gjx",role.rid,&role.server_id).unwrap();
    assert_eq!(journal.ensure_clear(&identity,"hangji").is_err(),unknown);
    if unknown{
        assert!(journal.reserve(&identity,crate::receipts::FreeAction::IdleReward,"next-original-cycle",crate::dispatch_execute::tests::NOW+86400,&serde_json::json!({"original":true})).is_err());
        let receipt_bytes=std::fs::read(&journal_path).unwrap();
        assert!(crate::receipts::replacement::Fence::capture(&journal_path).is_err());
        let target=tempfile::tempdir().unwrap();
        for name in["task_params.json","gui_state.json","unattended_settings.json","daily_presets.json","task_param_presets.json"]{let from=input.source.path().join(name);if from.exists(){std::fs::copy(from,target.path().join(name)).unwrap();}}
        assert!(settings.import_folder(settings_snapshot.revision.as_deref(),target.path()).is_err());
        assert!(settings.guildboss_replacement_guard().is_err());
        assert_eq!(std::fs::read(&journal_path).unwrap(),receipt_bytes);
        assert_eq!(std::fs::read(&protected_path).unwrap(),protected_bytes);
        assert!(bound.settle(&reservation).is_err());
        let runtime_bytes=super::complete_daily_runtime_bytes(&runtime_path);
        let reopened=crate::care::runtime_store::Store::new(runtime_path.clone()).unwrap();let state=reopened.snapshot().unwrap();
        assert!(state.has_pending());assert!(reopened.reserve_selected(state.revision.as_deref(),&plan,&selection).is_err());
        assert_eq!(super::complete_daily_runtime_bytes(&runtime_path),runtime_bytes);
    }else{
        let fence=crate::receipts::replacement::Fence::capture(&journal_path).unwrap();fence.current().unwrap();drop(fence);
    }
    assert_eq!(std::fs::read(input.source.path().join("task_params.json")).unwrap(),source_bytes);
    assert_eq!(std::fs::read(&protected_path).unwrap(),protected_bytes);
    let Input{source,destination,session,server,..}=input;session.close().await;server.await.unwrap();
    Donor { _source:source, destination }
})}
