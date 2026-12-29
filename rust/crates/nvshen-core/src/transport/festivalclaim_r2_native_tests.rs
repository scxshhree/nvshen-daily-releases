//! Real saved service/Actor/native read window/SQLite and owning update APIs.
//! Defined only, UNCOMPILED / UNRUN.
use super::*;
fn pending_rows(path:&Path)->Vec<Vec<rusqlite::types::Value>>{
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut statement=db.prepare("SELECT * FROM free_reward_receipts WHERE state IN ('reserved','attempted') ORDER BY rowid").unwrap();
    let rows=statement.query_map([],|row|(0..11).map(|i|row.get(i)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),1);rows
}
fn copy_rows(from:&Path,to:&Path){
    let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let schema:String=source.query_row("SELECT sql FROM sqlite_master WHERE name='free_reward_receipts'",[],|row|row.get(0)).unwrap();let rows=pending_rows(from);
    let target=Connection::open(to).unwrap();let exists:bool=target.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|r|r.get(0)).unwrap();if !exists{target.execute_batch(&schema).unwrap();target.execute_batch("CREATE INDEX free_reward_identity_task ON free_reward_receipts(identity,task)").unwrap();}
    for row in rows{target.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}
}
#[inline(never)]
pub(super) fn ordinary<'a>(fixture:Fixture,key:&'a str,mut world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>+'a>>{Box::pin(async move{
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;let free=execution.reward_admission().journal_path.clone();let rid=world.role["rid"].as_u64().unwrap()as u32;let mut peer=peer.unwrap();
    let caller=async{let batch=service.run_admitted_tasks(vec![key.into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,fault,native_started));let _=http.completed();Run{batch,trace,root,source,free,settings}
})}
async fn reverse_case(tag:&'static str,rid:u32,late:bool,next_day:bool){
    let donor=public(fixture(params(tag,false),rid,NOW,None).await,World::new(tag,rid,NOW),if tag=="theme-gift"{Fault::MissingGiftAck}else{Fault::MissingAck}).await;
    let values=pending_rows(&donor.free);let before_raw=match &values[0][7]{rusqlite::types::Value::Text(raw)=>raw,_=>panic!("original native canonical before")};assert!(serde_json::from_str::<Value>(before_raw).unwrap().get(crate::receipts::ordinary::ORIGIN_KEY).is_some());
    let fixture=fixture_as(params("none",false),7,if next_day{NOW+86400}else{NOW},None,"ordinary-alias").await;let destination=fixture.root.path().join("free-rewards-v1.sqlite3");let original=fs::read(&donor.free).unwrap();
    let wait=if late{let source=donor.free.clone();let(done,wait)=std::sync::mpsc::channel();crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|path|{
        let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();let rows=pending_rows(&source);
        std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));for row in rows{db.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});}));Some(wait)
    }else{copy_rows(&donor.free,&destination);None};
    let run=ordinary(fixture,"sign",World::new("generic",7,if next_day{NOW+86400}else{NOW}),Fault::None).await;if let Some(wait)=wait{wait.recv_timeout(Duration::from_secs(5)).unwrap();}
    if rid==7{assert!(run.trace.writes.is_empty());assert!(run.batch.is_err()||run.batch.as_ref().is_ok_and(|b|b.results[0].done==0));}
    else{assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![14101]);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);}
    assert_eq!(fs::read(donor.free).unwrap(),original);assert!(rows(&run.free).iter().any(|(_,state,_)|state=="attempted"));
}
#[tokio::test]async fn festivalclaim_r2_real_festival_theme_idle_origins_block_other_saved_alias_sign_after_restart_and_day(){for tag in["festival","theme","theme-gift","idle"]{reverse_case(tag,7,false,true).await;}}
#[tokio::test]async fn festivalclaim_r2_late_reused_origins_during_ordinary_final_sql_wait_block_actual_sign_socket(){for tag in["festival","theme","theme-gift","idle","generic"]{reverse_case(tag,7,true,false).await;}}
#[tokio::test]async fn festivalclaim_r2_other_role_composite_origins_do_not_block_normal_free_sender(){for tag in["festival","theme","theme-gift","idle","generic"]{reverse_case(tag,9,true,false).await;}}
#[tokio::test]
async fn festivalclaim_r2_late_actual_ordinary_sign_unknown_blocks_composite_alias_but_other_role_remains_independent(){
    for rid in[7,9]{let donor=ordinary(fixture(params("none",false),rid,NOW,None).await,"sign",World::new("generic",rid,NOW),Fault::MissingAck).await;let original=pending_rows(&donor.free);assert_eq!(original.len(),1);
        let fixture=fixture_as(params("generic",false),7,NOW,None,"composite-alias").await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");let(done,wait)=std::sync::mpsc::channel();
        test_hooks::set("before-sql",Box::new(move|_|{let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));for row in original{db.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});}));
        let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(run.batch.unwrap().results[0].done,0);}else{assert_eq!(run.trace.writes.len(),1);assert_eq!(run.batch.unwrap().results[0].done,1);}
        assert!(rows(&run.free).iter().any(|(task,state,_)|task=="sign"&&state=="attempted"));
    }
}
#[tokio::test]
async fn festivalclaim_r2_ordinary_historical_task_scoped_unknown_keeps_independent_free_tail(){
    // The original ordinary producer accepts exactly its saved max_claim and
    // dry_run row. Composite's extra allow_closed and inverted preview are not
    // an ordinary request and must not silently manufacture a historical row.
    let mut saved=params("festival",false);saved["festival"]=json!({"max_claim":60,"dry_run":false});
    let donor=ordinary(fixture(saved,7,NOW,None).await,"festival",World::new("festival",7,NOW),Fault::MissingAck).await;
    assert_eq!(donor.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![24812]);
    let result=&donor.batch.as_ref().unwrap().results[0];assert_eq!(result.done,0,"{}",result.detail);
    let pending=pending_rows(&donor.free);assert_eq!(pending.len(),1);let raw=match &pending[0][7]{rusqlite::types::Value::Text(raw)=>raw,_=>panic!()};assert!(serde_json::from_str::<Value>(raw).unwrap().get(crate::receipts::ordinary::ORIGIN_KEY).is_none());
    let fixture=fixture_as(params("none",false),7,NOW,None,"ordinary-alias").await;copy_rows(&donor.free,&fixture.root.path().join("free-rewards-v1.sqlite3"));
    let run=ordinary(fixture,"sign",World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert!(rows(&run.free).iter().any(|(task,state,_)|task=="festival"&&state=="attempted"));
}
#[tokio::test]
async fn festivalclaim_r2_actual_ordinary_permit_same_before_cycle_raw_cannot_be_changed_before_final_socket(){
    for column in["before_json","cycle"]{let fixture=fixture(params("none",false),7,NOW,None).await;
        crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|path|{let db=Connection::open(path).unwrap();let changed=db.execute(&format!("UPDATE free_reward_receipts SET {column}={column}||' ' WHERE task='sign' AND state='attempted'"),[]).unwrap();assert_eq!(changed,1);}));
        let run=ordinary(fixture,"sign",World::new("generic",7,NOW),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.unwrap().results[0].done,0);
    }
}
#[tokio::test]
async fn festivalclaim_r2_completed_empty_bag_window_cannot_adopt_old_instance_after_other_native_read(){
    for(command,fault)in[(10500,Fault::CrossWindow10504),(10501,Fault::CrossWindow10505)]{let mut world=World::new("generic",7,NOW);world.bags.insert(command,vec![item(command,801,99110303,2)]);
        let run=public(fixture(params("generic",false),7,NOW,None).await,world,fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"attempted");
    }
}
#[tokio::test]
async fn festivalclaim_r2_same_original_quiet_window_full_header_and_supplement_remain_valid(){
    for(command,fault)in[(10500,Fault::SameWindow10504),(10501,Fault::SameWindow10505)]{let mut world=World::new("generic",7,NOW);world.bags.insert(command,vec![item(command,801,99110303,2)]);
        let run=public(fixture(params("generic",false),7,NOW,None).await,world,fault).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert_eq!(rows(&run.free)[0].1,"confirmed");
    }
}
fn falsey()->Vec<Value>{vec![Value::Null,json!(false),json!(0),json!(""),json!([]),json!({})]}
#[tokio::test]
async fn festivalclaim_r2_original_falsey_top_and_enabled_children_reach_saved_native_three_stage_flow(){
    for row in falsey(){let mut options=params("festival",false);options["festivalclaim"]=row.clone();options["festival"]=row.clone();options["actclaim"]=row.clone();options["hangji"]=row.clone();
        let mut world=World::new("festival",7,NOW);world.pages.insert(13017,native(13017,json!({"hook_time":0,"list":[]})));
        let fixture=fixture(options,7,NOW,None).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();let run=public(fixture,world,Fault::None).await;
        let result=&run.batch.as_ref().unwrap().results[0];assert_ne!(result.kind,Kind::Failed);assert_ne!(result.kind,Kind::Pending);assert_eq!(result.done,1);assert!(run.trace.commands.contains(&24810));assert!(run.trace.commands.contains(&13017));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);
    }
}
#[tokio::test]
async fn festivalclaim_r2_truthy_nonobject_rows_and_selected_children_fail_before_gameplay(){
    for bad in[json!(true),json!(1),json!("x"),json!([1])]{for key in["festivalclaim","festival","actclaim","hangji"]{let mut options=params("festival",false);options["festivalclaim"]=json!({});options[key]=bad.clone();
        let _entry=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();let run=ordinary(fixture(options,7,NOW,None).await,"festivalclaim",World::new("festival",7,NOW),Fault::None).await;assert!(run.batch.is_err()||run.batch.as_ref().is_ok_and(|batch|batch.results[0].done==0));assert!(run.trace.writes.is_empty());
    }}
}
#[tokio::test]
async fn festivalclaim_r2_update_parent_capsule_rejects_equal_free_leaf_replacement_or_delete_recreate(){
    for remove in[false,true]{let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;let guard=run.settings.guildboss_replacement_guard().unwrap();let capsule=guard.update_source().unwrap();let bytes=fs::read(&run.free).unwrap();drop(guard);
        let replacement=run.root.path().join("free-replacement.sqlite3");fs::write(&replacement,&bytes).unwrap();if remove{fs::remove_file(&run.free).unwrap();}else{fs::rename(&run.free,run.root.path().join("original-free.sqlite3")).unwrap();}fs::rename(replacement,&run.free).unwrap();
        assert!(crate::settings::Store::guildboss_update_replacement_guard(&capsule).is_err());assert_eq!(fs::read(&run.free).unwrap(),bytes);
    }
}
#[tokio::test]
async fn festivalclaim_r2_update_original_absence_cannot_adopt_late_free_journal_and_original_mutable_handoff_passes(){
    let fixture=fixture(params("none",false),7,NOW,None).await;let guard=fixture.settings.guildboss_replacement_guard().unwrap();let absent=guard.update_source().unwrap();drop(guard);let free=fixture.root.path().join("free-rewards-v1.sqlite3");let db=Connection::open(&free).unwrap();db.execute_batch("PRAGMA user_version=9").unwrap();drop(db);assert!(crate::settings::Store::guildboss_update_replacement_guard(&absent).is_err());
    let run=public(super::fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;let parent=run.settings.guildboss_replacement_guard().unwrap();let original=parent.update_source().unwrap();drop(parent);let db=Connection::open(&run.free).unwrap();db.execute_batch("PRAGMA user_version=7").unwrap();drop(db);
    let child=crate::settings::Store::guildboss_update_replacement_guard(&original).unwrap();assert_eq!(child.update_source().unwrap(),original);child.recheck().unwrap();drop(child);
}

#[tokio::test]
async fn festivalclaim_r2_actual_update_capsule_serialization_and_new_process_original_free_identity_handoff(){
    const ENV:&str="NVSHEN_FESTIVAL_R2_CAPSULE";
    if let Some(path)=std::env::var_os(ENV){
        let raw=fs::read(path).unwrap();let capsule:Value=serde_json::from_slice(&raw).unwrap();
        let child=crate::settings::Store::guildboss_update_replacement_guard(&capsule).unwrap();child.recheck().unwrap();assert_eq!(child.update_source().unwrap(),capsule);return;
    }
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;
    let parent=run.settings.guildboss_replacement_guard().unwrap();let original=parent.update_source().unwrap();let capsule=run.root.path().join("original-update-capsule.json");fs::write(&capsule,serde_json::to_vec(&original).unwrap()).unwrap();drop(parent);
    // This is the actual parent -> serialized capsule -> child API boundary.
    // It runs only when root executes this definition, never during packaging.
    let name="transport::recruit_native_read::action::tests::arena235_tests::festivalclaim_native_tests::revision2::festivalclaim_r2_actual_update_capsule_serialization_and_new_process_original_free_identity_handoff";
    let output=std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact",name,"--test-threads=1","--nocapture"]).env(ENV,&capsule).output().unwrap();
    assert!(output.status.success(),"{} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

fn gift_params()->Value{let mut saved=params("none",false);saved["giftcode"]=json!({"codes":"","codes_file":"","dry_run":false});saved}
#[tokio::test]
async fn festivalclaim_r2_actual_gift_permit_final_socket_blocks_late_composite_alias_and_allows_other_role(){
    let normal=ordinary(fixture(gift_params(),7,NOW,None).await,"giftcode",World::new("generic",7,NOW),Fault::None).await;
    assert_eq!(normal.batch.unwrap().results[0].done,2);assert_eq!(normal.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![10945,10945]);assert!(rows(&normal.free).iter().all(|(_,state,_)|state=="confirmed"));
    for tag in["festival","theme","theme-gift","idle","generic"]{for rid in[7,9]{
        let donor=public(fixture(params(tag,false),rid,NOW,None).await,World::new(tag,rid,NOW),if tag=="theme-gift"{Fault::MissingGiftAck}else{Fault::MissingAck}).await;
        let original=pending_rows(&donor.free);let fixture=fixture_as(gift_params(),7,NOW,None,"gift-alias").await;let(done,wait)=std::sync::mpsc::channel();
        crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|path|{let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));for row in original{db.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});}));
        let run=ordinary(fixture,"giftcode",World::new("generic",7,NOW),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();
        if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(run.batch.unwrap().results[0].done,0);}else{assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![10945,10945]);assert_eq!(run.batch.unwrap().results[0].done,2);}
        assert!(rows(&run.free).iter().any(|(_,state,_)|state=="attempted"));
    }}
}
#[tokio::test]
async fn festivalclaim_r2_actual_lifetime_gift_digest_unknown_blocks_composite_after_sql_wait_restart_and_day(){
    for rid in[7,9]{let donor=ordinary(fixture(gift_params(),rid,NOW,None).await,"giftcode",World::new("generic",rid,NOW),Fault::MissingAck).await;
        let original=pending_rows(&donor.free);assert_eq!(rows(&donor.free)[0].0,"giftcode");let fixture=fixture_as(params("generic",false),7,NOW+86400,None,"composite-after-gift").await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");let(done,wait)=std::sync::mpsc::channel();
        test_hooks::set("before-sql",Box::new(move|_|{let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));for row in original{db.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});}));
        let run=public(fixture,World::new("generic",7,NOW+86400),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();
        if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(run.batch.unwrap().results[0].done,0);}else{assert_eq!(run.trace.writes.len(),1);assert_eq!(run.batch.unwrap().results[0].done,1);}
        assert!(rows(&run.free).iter().any(|(task,state,_)|task=="giftcode"&&state=="attempted"));
    }
}
