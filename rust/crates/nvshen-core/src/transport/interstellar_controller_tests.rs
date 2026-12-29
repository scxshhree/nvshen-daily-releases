use super::*;
#[tokio::test]
async fn interstellar_original_multilaunch_controller_uses_real_selected_guard_service_actor_and_durable_result(){
    let _entry=crate::tasks::recruit_entry180_fixture::InterstellarEntry::enter();let f=fixture(options(),7,None,NOW).await;let store=AccountStore::new(f.accounts.clone());let snapshot=store.snapshot().unwrap();let id=snapshot.accounts[0].id.clone();let accounts=store.select_batch(snapshot.revision.as_deref(),&[id]).unwrap();
    let Fixture{root:_root,source,authority,actor,peer,native_started,..}=f;let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let run=controller.start(crate::batch::Request{accounts,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["interstellar".into()],admission}).unwrap();let mut peer=peer.unwrap();let mut world=World::new(7);let cancel=CancellationToken::new();
    let monitor=async{let snapshot=tokio::time::timeout(Duration::from_secs(180),async{loop{let snapshot=controller.snapshot().await;if !snapshot.active{break snapshot;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.expect("complete original controller invocation");
        assert_eq!(snapshot.rows.len(),1);assert_eq!(snapshot.rows[0].status,crate::batch::Status::Completed);assert!(snapshot.rows[0].remaining.is_empty());assert_eq!(snapshot.rows[0].results.len(),1);assert_eq!(snapshot.rows[0].results[0].task,"interstellar");assert_eq!(snapshot.rows[0].results[0].done,1);assert!(snapshot.rows[0].history_id.is_some());controller.disconnect_all(&run).await.unwrap();};
    let((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),serve(&mut peer,&mut world,Fault::None,native_started,&source,&cancel));assert_eq!(trace.writes.len(),4);assert_eq!(rows(&source.join("diamond_spending.sqlite3")).len(),4);assert_eq!(http.completed().0,0);
}
#[tokio::test]
async fn interstellar_original_controller_rejects_invalid_saved_known_options_before_connecting_any_driver(){
    for saved in[json!({"do_fight":1}),json!({"floors":4}),json!({"max_rounds":0}),json!({"claim_order":null})]{
        let _entry=crate::tasks::recruit_entry180_fixture::InterstellarEntry::enter();let f=fixture(saved,7,None,NOW).await;let store=AccountStore::new(f.accounts.clone());let snapshot=store.snapshot().unwrap();let id=snapshot.accounts[0].id.clone();let accounts=store.select_batch(snapshot.revision.as_deref(),&[id]).unwrap();let snapshot=f.settings.snapshot().unwrap();let admission=ExecutionAdmission::load(&f.settings,snapshot.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
        let controller=crate::batch::Controller::new();assert!(controller.start(crate::batch::Request{accounts,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["interstellar".into()],admission}).is_err());let snapshot=controller.snapshot().await;assert!(!snapshot.active);assert!(snapshot.rows.is_empty());assert!(rows(&f.source.join("diamond_spending.sqlite3")).is_empty());
    }
}
