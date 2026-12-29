//! Real source/SQL/socket/restart boundary definitions, not model acceptance.
use super::*;
#[tokio::test]
async fn blackshop_actual_socket_sql_wait_cancellation_is_zero_bytes_and_preserves_original_record(){
 let fixture=shop_fixture(cart(),0).await;let path=fixture.source.join("diamond_spending.sqlite3");let(done,wait)=std::sync::mpsc::channel();
 crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
  std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));cancel.cancel();db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");
}
#[tokio::test]
async fn blackshop_actual_socket_sql_wait_positive_preserves_same_row_and_six_second_window(){
 let fixture=shop_fixture(cart(),0).await;let path=fixture.source.join("diamond_spending.sqlite3");let(done,wait)=std::sync::mpsc::channel();
 crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|_|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn blackshop_actual_current_canonical_row_schema_index_trigger_change_prevents_socket(){
 for mutation in[0,1,2]{let fixture=shop_fixture(cart(),0).await;let path=fixture.source.join("diamond_spending.sqlite3");
  crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|_|{let db=Connection::open(&path).unwrap();match mutation{
   0=>{let raw:String=db.query_row("SELECT record_json FROM blackshop_attempts_v1",[],|row|row.get(0)).unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();value["before"]["plan"]["amount"]=json!(1);db.execute("UPDATE blackshop_attempts_v1 SET record_json=?",[serde_json::to_string(&value).unwrap()]).unwrap();},
   1=>db.execute_batch("CREATE INDEX foreign_blackshop_index ON blackshop_attempts_v1(identity)").unwrap(),
   _=>db.execute_batch("CREATE TRIGGER foreign_blackshop_trigger BEFORE UPDATE ON blackshop_attempts_v1 BEGIN SELECT 1; END").unwrap(),}}));
  let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());
 }
}
#[tokio::test]
async fn blackshop_actual_same_bytes_source_and_database_replacement_at_socket_are_zero_write(){
 for database in[false,true]{let fixture=shop_fixture(cart(),0).await;let path=if database{fixture.source.join("diamond_spending.sqlite3")}else{fixture.source.join("task_params.json")};
  crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|_|equal_replace(&path)));
  let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());
 }
}
#[tokio::test]
async fn blackshop_actual_partial_signature_and_game_frame_keep_pending_and_python_receipt(){
 crate::transport::blackshop_native::partial_next();let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert_eq!(run.trace.partial,vec![13407]);
 let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"wire_entered");let name=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();let value:Value=serde_json::from_slice(&fs::read(run.source.join("blackshop_receipts").join(format!("{name}.json"))).unwrap()).unwrap();assert_eq!(value["state"],"pending");
}
#[tokio::test]
async fn blackshop_actual_pending_survives_reopen_restart_and_prevents_any_second_purchase(){
 let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;assert_eq!(run.result.as_ref().unwrap().done,0);let original=fs::read(run.source.join("diamond_spending.sqlite3")).unwrap();
 let ShopRun {root,source,settings,accounts,..}=run;let fixture=Fixture::bind(root,source,accounts,settings,Purpose::Manual).await;let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;
 assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());assert_eq!(fs::read(run.source.join("diamond_spending.sqlite3")).unwrap(),original);
}
#[tokio::test]
async fn blackshop_actual_python_pending_unknown_keys_and_history_are_never_cleared_by_new_native_task(){
 let fixture=shop_fixture(cart(),0).await;let folder=fixture.source.join("blackshop_receipts");fs::create_dir(&folder).unwrap();let name=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();let path=folder.join(format!("{name}.json"));
 let raw=serde_json::to_vec(&json!({"schema":1,"identity":[7,"ns_300"],"state":"pending","command":13407,"opaque":{"null":null,"zero":0,"false":false}})).unwrap();fs::write(&path,&raw).unwrap();
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());assert_eq!(fs::read(path).unwrap(),raw);
}
#[tokio::test]
async fn blackshop_actual_terminal_mirrors_confirmed_receipt_and_retains_python_unknown_fields(){
 let fixture=shop_fixture(cart(),0).await;let folder=fixture.source.join("blackshop_receipts");fs::create_dir(&folder).unwrap();let name=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();let path=folder.join(format!("{name}.json"));
 fs::write(&path,serde_json::to_vec(&json!({"schema":1,"identity":[7,"ns_300"],"state":"confirmed","opaque":{"null":null,"zero":0,"false":false}})).unwrap()).unwrap();
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);let value:Value=serde_json::from_slice(&fs::read(path).unwrap()).unwrap();assert_eq!(value["state"],"confirmed");assert_eq!(value["opaque"],json!({"null":null,"zero":0,"false":false}));
 assert_eq!(fs::read_dir(folder.join("history").join(name)).unwrap().count(),1);
}
#[tokio::test]
async fn blackshop_actual_pending_blocks_source_switch_and_original_parent_child_update_without_repair(){
 let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;let original=fs::read(run.source.join("diamond_spending.sqlite3")).unwrap();let target=run.root.path().join("replacement");fs::create_dir(&target).unwrap();fs::write(target.join("task_params.json"),b"{}").unwrap();
 let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&target).is_err());assert!(run.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(run.source.join("diamond_spending.sqlite3")).unwrap(),original);
}
#[tokio::test]
async fn blackshop_actual_raw_and_unowned_guarded_buy_refresh_cannot_reach_signature_or_socket(){
 let(session,actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;let codec=Codec::bundled().unwrap();let cancel=CancellationToken::new();
 let guard=scope.check(codec,session.scope_nonce(),actor.latest_role.as_ref(),actor.native_clock.as_ref(),actor.activity_epoch.load(Ordering::SeqCst),&Constraints::role_day()).unwrap();
 let work=async{
  let caller=async{
   for command in[13405,13407]{let values=defaults(&codec.schema.send[&command.to_string()]);let spec=RequestSpec {command,expected:command,effect:Effect::Mutation,timeout:Duration::from_secs(6)};
    let raw=session.request(codec,spec,&values,&cancel).await.unwrap_err();assert_eq!(raw.outcome,Outcome::NotSent);
    let guarded=session.request_guarded(codec,spec,&values,&guard,&cancel).await.unwrap_err();assert_eq!(guarded.outcome,Outcome::NotSent);assert_eq!(guarded.cause,Cause::ScopeChanged);
   }session.close().await;
  };
  let probe=async{let mut bytes=Vec::new();peer.read_to_end(&mut bytes).await.unwrap();assert!(bytes.is_empty(),"exclusive refusal emitted signature/game bytes: {bytes:?}");};
  tokio::join!(caller,actor.run(),probe);
 };tokio::time::timeout(Duration::from_secs(3),work).await.expect("Actor must resolve each exclusive guarded request as NotSent and close normally");
}

pub(super) async fn alias_fixture(from:&Path,rid:u32,epoch:u32)->Fixture {
 let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"blackshop":cart(),"arena":options235(0)})).unwrap()).unwrap();fs::copy(from,source.join("diamond_spending.sqlite3")).unwrap();
 let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
 let mut row=NewAccount::temporary("blackshop-alias".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding {rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=store.add(None,row).unwrap();let id=saved.accounts[0].id.clone();let guard=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap().guard_for(&id).unwrap().unwrap();
 let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
 let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
 let role=crate::login::gateway::Role {rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
 let authority=authority.festivalclaim_fixture_account(&root.path().join("leases"),"blackshop-alias").await;Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
#[tokio::test]
async fn blackshop_actual_same_role_alias_next_day_keeps_unknown_and_different_role_remains_usable(){
 let donor=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;let from=donor.source.join("diamond_spending.sqlite3");let original=fs::read(&from).unwrap();
 for epoch in[NOW,NOW+86400]{let fixture=alias_fixture(&from,7,epoch).await;let mut world=ShopWorld::new();world.now=epoch;let run=shop_run(fixture,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());}
 let fixture=alias_fixture(&from,9,NOW).await;let mut world=ShopWorld::new();world.rid=9;let run=shop_run(fixture,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(fs::read(from).unwrap(),original);
}
