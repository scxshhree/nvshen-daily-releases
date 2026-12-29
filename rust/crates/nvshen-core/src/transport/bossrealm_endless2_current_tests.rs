//! Fresh original saved alias, complete current native source. UNCOMPILED/UNRUN.
use super::*;
use super::super::endless2_native_tests::current_combination as endless;
pub(super) async fn alias_fixture(value:Value,rid:u32,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"bossrealm":value,"endless2":{"daily_only":true,"resume_only":false,"dry_run":false,"formation":1,"want":5,"wait_seconds":180,"battle_speed":3}})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("boss-current-alias".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=store.add(None,row).unwrap();let id=saved.accounts[0].id.clone();let selected=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selected.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:120};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=authority.economic_combination_saved_account(&root.path().join("leases"),"boss-current-alias").await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
pub(crate) fn pending_donor(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(async move{
    let run=execute(alias_fixture(options(),rid,NOW).await,World::new(rid),Fault::MissingAck).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");assert_eq!(rows(&path)[0]["before"]["account"],"boss-current-alias");(run.root,path)
})}
#[tokio::test]
async fn bossrealm_co_current_endless_alias_unknown_blocks_real_owner_across_day_and_restart(){
    let(_donor,source)=endless::pending_donor(7).await;let bytes=fs::read(&source).unwrap();
    for epoch in[NOW,NOW+86400]{let f=fixture(options(),7,None,epoch).await;let target=f.source.join("diamond_spending.sqlite3");endless::copy_native(&source,&target,"endless2_attempts_v1");let mut world=World::new(7);world.now=epoch;
        let run=execute(f,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(rows(&target).is_empty());assert!(run.settings.guildboss_replacement_guard().is_err());
        let saved=run.settings.snapshot().unwrap();let replacement=run.root.path().join("replacement");fs::create_dir(&replacement).unwrap();fs::write(replacement.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&replacement).is_err());
    }assert_eq!(fs::read(source).unwrap(),bytes);
}
#[tokio::test]
async fn bossrealm_co_current_endless_other_role_allows_real_native_fight_and_control(){
    let(_donor,source)=endless::pending_donor(9).await;let mut options=options();options["max_fights"]=json!(1);let f=fixture(options,7,None,NOW).await;endless::copy_native(&source,&f.source.join("diamond_spending.sqlite3"),"endless2_attempts_v1");
    let _=crate::transport::economic_socket_combination::take_leases();let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let leases=crate::transport::economic_socket_combination::take_leases();assert_eq!(leases.len(),run.trace.writes.len()+run.trace.controls.len());assert!(leases.iter().all(|domain|*domain=="bossrealm"));
}
#[tokio::test]
async fn bossrealm_co_late_endless_alias_stops_wire_socket_and_durable_controls(){
    for point in["wire-sql","before-socket-enter","control-wire-sql","control-socket-entering"]{
        let(_donor,source)=endless::pending_donor(7).await;let mut options=options();options["max_fights"]=json!(1);let f=fixture(options,7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
        crate::transport::bossrealm_native::set_test_hook(point,Box::new(move|_|endless::copy_native(&source,&destination,"endless2_attempts_v1")));
        let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.controls.is_empty());
        if point.starts_with("control"){assert_eq!(run.trace.writes.len(),1);assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);}else{assert!(run.trace.writes.is_empty());}
    }
}
#[tokio::test]
async fn bossrealm_co_first_commit_survives_later_endless_alias_unknown_and_update_refusal(){
    let(_donor,source)=endless::pending_donor(7).await;let f=fixture(options(),7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
    crate::transport::bossrealm_native::set_test_hook("before-journal-create",Box::new(move|_|crate::transport::bossrealm_native::set_commit_fixture("complete",Box::new(move||endless::copy_native(&source,&destination,"endless2_attempts_v1")))));
    let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert!(run.settings.guildboss_replacement_guard().is_err());
}

#[tokio::test]
async fn bossrealm_co_same_saved_service_unknown_stops_before_second_endless_producer_or_actor(){
    let _boss=crate::tasks::recruit_entry180_fixture::BossrealmEntry::enter();let _endless=crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=alias_fixture(options(),7,NOW).await;
    let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let mut world=World::new(7);
    let caller=async{let batch=service.run_admitted_tasks(vec!["bossrealm".into(),"endless2".into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,Fault::MissingAck,native_started,&source));
    let batch=batch.unwrap();assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(trace.writes.len(),1);assert!(!trace.commands.contains(&23901));assert!(batch.remaining.iter().any(|key|key=="endless2"));assert_eq!(http.completed().0,0);drop(root);
}

#[path="bossrealm_crossrole_cy_r1_tests.rs"]
mod crossrole_cy_r1;
