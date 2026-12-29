//! Existing actual service/native Actor/TCP/original PassPermit SQLite fixtures.
use super::*;
use crate::transport::battlepass_observation::receipts::shared25231;
#[tokio::test]
async fn shared_heaven25231_manual_four_original_families_keep_four_durable_terminals(){
    let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);
    let result=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;
    assert_eq!(result.result().kind,Kind::Completed,"{}",result.result().detail);assert_eq!(result.result().done,4);
    assert_eq!(result.writes(),[24953,29333,29622,25231]);let rows=original.rows();assert_eq!(rows.len(),4);
    assert!(rows.iter().all(|row|!row.progress.pending()&&row.progress.native_close.is_some()));
    assert_eq!(rows.iter().filter(|row|row.target.query==25219).count(),1);assert!(original.budget_rows().is_empty());
}
async fn refused(fault:u8){
    let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);
    shared25231::arm_fault25231(fault);let result=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;
    assert_eq!(result.result().kind,Kind::Failed,"{}",result.result().detail);assert_eq!(result.result().done,3);
    assert_eq!(result.writes(),[24953,29333,29622]);let rows=original.rows();assert_eq!(rows.len(),4);
    assert_eq!(rows.iter().filter(|row|!row.progress.pending()).count(),3);let shared=rows.iter().find(|row|row.target.query==25219).unwrap();
    assert!(shared.progress.pending());assert_eq!(shared.claims,0);assert!(original.sentinel().exists());
}
#[tokio::test]async fn shared_heaven25231_changed_original_before_fact_cannot_reuse_sealed_wire_owner(){refused(1).await;}
#[tokio::test]async fn shared_heaven25231_foreign_target_arc_cannot_reuse_original_flight_and_prefix(){refused(2).await;}
#[tokio::test]async fn shared_heaven25231_foreign_actor_nonce_keeps_three_confirmed_prefixes_and_last_unknown(){refused(3).await;}
#[tokio::test]async fn shared_heaven25231_wrong_staged_body_never_reaches_shared_socket(){refused(4).await;}
#[tokio::test]
async fn shared_heaven25231_generic_session_without_original_flight_is_still_not_sent(){
    let(session,actor,mut peer,_scope)=seeded().await;let worker=tokio::spawn(actor.run());
    let spec=RequestSpec{command:25231,expected:25231,effect:Effect::Mutation,timeout:Duration::from_secs(6)};
    let body=Codec::bundled().unwrap().encode(25231,&json!({"group_id":1,"id":1})).unwrap();
    let failure=session.request_raw(spec,body,&CancellationToken::new()).await.unwrap_err();assert_eq!(failure.outcome,Outcome::NotSent);
    session.close().await;worker.await.unwrap();let mut extra=[0u8;1];assert_eq!(peer.read(&mut extra).await.unwrap(),0);
}
#[tokio::test]
async fn shared_heaven25231_actor_without_original_flight_rejects_all_four_delegated_edges(){
    let(session,mut actor,mut peer,_scope)=seeded().await;
    let body=actor.codec.encode(25231,&json!({"group_id":1,"id":1})).unwrap();let wire=codec::frame(25231,&body).unwrap();let floor=actor.sequence;
    assert!(actor.heaven_before_send(25231,&body).is_err());assert!(actor.heaven_sending(25231,&body,&wire,floor).is_err());
    assert!(actor.heaven_socket_entering(25231).is_err());assert!(actor.heaven_written(25231).is_err());
    session.disconnect();drop(actor);let mut extra=[0u8;1];assert_eq!(peer.read(&mut extra).await.unwrap(),0);
}
fn copy_real_box(from:&std::path::Path,to:&std::path::Path){
    let input=rusqlite::Connection::open_with_flags(from,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='guildbox_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut query=input.prepare("SELECT id,identity,role_key,record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();
    let rows=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),1);
    let output=rusqlite::Connection::open(to).unwrap();output.execute_batch(&sql).unwrap();for row in rows{output.execute("INSERT INTO guildbox_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
async fn late_box(rid:u32){
    let(seed_root,seed)=Actor::shared25231_real_box_pending_fixture(rid).await;let input=seed.join("diamond_spending.sqlite3");
    let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);let output=original.source.path().join("diamond_spending.sqlite3");
    crate::economic::battlepass::review_v8::arm("shared-manual-socket25231",Box::new(move||{copy_real_box(&input,&output);drop(seed_root);}));
    let result=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;
    if rid==7{assert_eq!(result.result().kind,Kind::Failed);assert_eq!(result.result().done,3);assert_eq!(result.writes(),[24953,29333,29622]);
        let rows=original.rows();assert_eq!(rows.len(),4);assert!(rows.iter().find(|row|row.target.query==25219).unwrap().progress.pending());assert!(original.sentinel().exists());}
    else{assert_eq!(result.result().kind,Kind::Completed,"{}",result.result().detail);assert_eq!(result.result().done,4);assert_eq!(result.writes(),[24953,29333,29622,25231]);}
    let db=rusqlite::Connection::open_with_flags(original.source.path().join("diamond_spending.sqlite3"),rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM guildbox_attempts_v1",[],|row|row.get(0)).unwrap(),1);
}
#[tokio::test]async fn shared_heaven25231_manual_final_sql_sees_late_actual_same_role_alias_box_pending(){late_box(7).await;}
#[tokio::test]async fn shared_heaven25231_manual_final_sql_preserves_other_role_box_and_confirms_shared_claim(){late_box(9).await;}

#[path="shared_pass_signature_r3_tests.rs"]mod signature_r3;

#[tokio::test]
async fn endless2_r2_actual_manual_pass_four_families_never_take_unrelated_endless_foreign_lease(){
 let _=crate::transport::endless2_native::take_reverse_lease_count();
 let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);
 let result=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;
 assert_eq!(result.result().kind,Kind::Completed,"{}",result.result().detail);assert_eq!(result.result().done,4);assert_eq!(result.writes(),[24953,29333,29622,25231]);
 assert_eq!(crate::transport::endless2_native::take_reverse_lease_count(),0);
}

#[tokio::test]
async fn endless_co_actual_manual_four_families_keep_only_original_shared_sql_lease(){
    let _=crate::transport::economic_socket_combination::take_leases();let _=crate::transport::endless2_native::take_reverse_lease_count();
    let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);
    let result=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;assert_eq!(result.result().kind,Kind::Completed);assert_eq!(result.writes(),[24953,29333,29622,25231]);
    // Each of the four canonical writes owns its original Pass SQL guard:
    // the first three use pass_canonical_socket_lease, shared25231 uses its
    // existing shared lease. No unrelated reverse-owner lease is acquired.
    assert_eq!(crate::transport::economic_socket_combination::take_leases(),vec!["pass";4]);assert_eq!(crate::transport::endless2_native::take_reverse_lease_count(),0);
}
#[tokio::test]
async fn endless_co_actual_manual_shared_original_connection_rejects_each_late_alias_and_accepts_other_role(){
    use crate::transport::recruit_native_read::action::tests::arena235_tests::{bossrealm_native_tests::current_combination as boss,endless2_native_tests::current_combination as endless};
    for boss_domain in[false,true]{for rid in[7,9]{
        let(root,path)=if boss_domain{boss::pending_donor(rid).await}else{endless::pending_donor(rid).await};
        let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);let destination=original.source.path().join("diamond_spending.sqlite3");
        crate::economic::battlepass::review_v8::arm("shared-manual-socket25231",Box::new(move||{endless::copy_native(&path,&destination,if boss_domain{"bossrealm_attempts_v1"}else{"endless2_attempts_v1"});drop(root);}));
        let result=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;
        if rid==7{assert_eq!(result.result().done,3);assert_eq!(result.writes(),[24953,29333,29622]);assert!(result.result().kind!=Kind::Completed);}
        else{assert_eq!(result.result().done,4);assert_eq!(result.writes(),[24953,29333,29622,25231]);assert_eq!(result.result().kind,Kind::Completed);}
    }}
}
