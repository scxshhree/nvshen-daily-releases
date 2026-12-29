//! Real saved service/Actor/peer/SQLite cases for independent audit findings.
use super::*;

#[tokio::test]
async fn festivalclaim_review_full_snapshots_cannot_hide_missing_items_then_return_in_any_storage(){
    for(command,fault)in[(10500,Fault::Bag1DropReturn),(10501,Fault::Bag3DropReturn),(10502,Fault::Bag4DropReturn),(10503,Fault::Bag5DropReturn)]{
        let mut world=World::new("generic",7,NOW);world.bags.insert(command,vec![item(command,700+u32::from(command),99110303,2)]);
        let run=public(fixture(params("generic",false),7,NOW,None).await,world,fault).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"attempted");
    }
}
#[tokio::test]
async fn festivalclaim_review_full_holiday_catalog_drop_then_return_preserves_original_unknown(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::HolidayDropReturn).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"attempted");
}
#[tokio::test]
async fn festivalclaim_review_full_bag_capacity_change_then_return_is_not_hidden_by_final_snapshot(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::VolumeDropReturn).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(rows(&run.free)[0].1,"attempted");
}
#[tokio::test]
async fn festivalclaim_review_real_new_10512_reward_instances_confirm_full_metadata_in_all_storages(){
    for command in[10500,10501,10502,10503]{
        let mut world=World::new("generic",7,NOW);world.reward_storage=command;world.awards=std::collections::BTreeMap::from([(99110303,1)]);
        world.pages.get_mut(&16603).unwrap()["aim_list"][0]["item_list"]=json!([{"bid":99110303,"num":1}]);
        let run=public(fixture(params("generic",false),7,NOW,None).await,world,Fault::New10512Reward).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
    }
}
#[tokio::test]
async fn festivalclaim_review_repeated_unchanged_complete_snapshots_preserve_one_original_delivery(){
    let mut world=World::new("generic",7,NOW);world.bags.insert(10500,vec![item(10500,945,10004,2)]);
    let run=public(fixture(params("generic",false),7,NOW,None).await,world,Fault::RepeatedFullBag).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
}
#[tokio::test]
async fn festivalclaim_review_native_pass_preview_counts_each_ready_reward_once_in_original_summary(){
    let run=public(fixture(params("battlepass",true),7,NOW,None).await,World::new("battlepass",7,NOW),Fault::None).await;
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.done,0);assert_eq!(result.remaining_rewards,1);assert!(run.trace.writes.is_empty());
    let pass=result.evidence.iter().find(|row|row["stage"]["route"]["route"]=="battle_pass").unwrap();assert_eq!(pass["summary"]["remainingRewards"],1);
}
#[tokio::test]
async fn festivalclaim_review_final_canonical_raw_before_change_cannot_commit_or_send_new_owner(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");
    test_hooks::set("before-sql",Box::new(move|_|{let db=Connection::open(path).unwrap();assert_eq!(db.execute("UPDATE free_reward_receipts SET before_json=before_json||' ' WHERE state='attempted'",[]).unwrap(),1);}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"attempted");
}
#[tokio::test]
async fn festivalclaim_review_confirm_transition_rejects_same_owner_cycle_change_after_actual_send(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");
    test_hooks::set("before-confirm-sql",Box::new(move|_|{let db=Connection::open(path).unwrap();db.execute("UPDATE free_reward_receipts SET cycle=cycle||'-changed' WHERE state='attempted'",[]).unwrap();}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"attempted");
}

fn canonical_rows(path:&Path)->Vec<Vec<rusqlite::types::Value>>{
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut query=db.prepare("SELECT * FROM free_reward_receipts ORDER BY rowid").unwrap();
    query.query_map([],|row|(0..11).map(|index|row.get(index)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
}
fn insert_original(db:&Connection,original:&[Vec<rusqlite::types::Value>]){
    assert_eq!(original.len(),1);for row in original{assert_eq!(row.len(),11);db.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}
}
#[tokio::test]
async fn festivalclaim_review_other_producer_alias_pending_during_final_sql_wait_blocks_generic_sender(){
    let donor=public(fixture_as(params("festival",false),7,NOW,None,"same-role-alias").await,World::new("festival",7,NOW),Fault::MissingAck).await;assert_eq!(donor.trace.writes.len(),1);let original=canonical_rows(&donor.free);
    let fixture=fixture_as(params("generic",false),7,NOW,None,"same-role-alias").await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");let(done,wait)=std::sync::mpsc::channel();
    test_hooks::set("before-sql",Box::new(move|_|{let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));insert_original(&db,&original);db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
    let values=rows(&run.free);assert!(values.iter().any(|(task,state,_)|task=="festival"&&state=="attempted"));assert!(values.iter().any(|(task,state,_)|task=="festivalclaim"&&state=="not_sent"));
}
#[tokio::test]
async fn festivalclaim_review_other_role_native_pending_during_final_sql_wait_keeps_generic_delivery(){
    let donor=public(fixture(params("festival",false),9,NOW,None).await,World::new("festival",9,NOW),Fault::MissingAck).await;let original=canonical_rows(&donor.free);
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");
    test_hooks::set("before-sql",Box::new(move|_|{let db=Connection::open(path).unwrap();insert_original(&db,&original);}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert!(rows(&run.free).iter().any(|(task,state,_)|task=="festival"&&state=="attempted"));
}
#[tokio::test]
async fn festivalclaim_review_unexpected_receipt_schema_stops_exact_original_owner_before_socket(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");
    test_hooks::set("before-sql",Box::new(move|_|{Connection::open(path).unwrap().execute_batch("CREATE INDEX foreign_receipt_index ON free_reward_receipts(day)").unwrap();}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"attempted");
}

#[tokio::test]
async fn festivalclaim_review_original_holiday_prefix_survives_display_cache_eviction_before_stage_begins(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::EvictedHolidayBaseline).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}

#[tokio::test]
async fn festivalclaim_review_unknown_canonical_rows_block_actual_reopened_source_switch_and_update_guard(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::MissingAck).await;let original=fs::read(&run.free).unwrap();
    let replacement=run.root.path().join("replacement");fs::create_dir(&replacement).unwrap();fs::write(replacement.join("task_params.json"),b"{}").unwrap();
    for _ in 0..2{
        let store=Store::new(run.root.path().join("settings.protected"));let saved=store.snapshot().unwrap();
        assert!(store.import_folder(saved.revision.as_deref(),&replacement).is_err());assert!(store.guildboss_replacement_guard().is_err());
    }
    assert_eq!(fs::read(&run.free).unwrap(),original);assert_eq!(rows(&run.free)[0].1,"attempted");
}
#[tokio::test]
async fn festivalclaim_review_confirmed_canonical_replacement_guard_holds_same_free_database_without_rewriting_rows(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);let before=canonical_rows(&run.free);
    let guard=run.settings.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();let db=Connection::open(&run.free).unwrap();db.busy_timeout(Duration::ZERO).unwrap();assert!(db.execute_batch("BEGIN IMMEDIATE").is_err());drop(db);guard.recheck().unwrap();drop(guard);assert_eq!(canonical_rows(&run.free),before);
}
