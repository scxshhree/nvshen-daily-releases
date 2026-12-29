//! Actual saved Store/service/Actor/native TCP/SQLite definitions; UNCOMPILED/UNRUN.
use super::*;
fn foreign_rows_r1(path:&Path)->Vec<(i64,String,String,String,String)>{
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut query=db.prepare("SELECT rowid,id,identity,role_key,record_json FROM endless2_attempts_v1 ORDER BY rowid").unwrap();
    let rows=query.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows
}
fn valid_free_base_r1(path:&Path){
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u64,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    assert!(db.query_row::<String,_,_>("SELECT sql FROM sqlite_master WHERE type='table' AND name='entries'",[],|r|r.get(0)).unwrap().contains("PRIMARY KEY"));
}
#[tokio::test]
async fn bossrealm_cy_other_role_real_endless_unknown_retains_exact_row_and_allows_fight_controls(){
    let(_donor,source)=endless::pending_donor(9).await;let raw=foreign_rows_r1(&source);let bytes=fs::read(&source).unwrap();
    let mut value=options();value["max_fights"]=json!(1);let f=fixture(value,7,None,NOW).await;
    let target=f.source.join("diamond_spending.sqlite3");endless::copy_native(&source,&target,"endless2_attempts_v1");
    valid_free_base_r1(&target);assert_eq!(foreign_rows_r1(&target),raw);
    let run=execute(f,World::new(7),Fault::None).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![31001]);assert_eq!(run.trace.controls,vec![20028,20019,20005]);
    assert_eq!(rows(&target).len(),1);assert_eq!(rows(&target)[0]["state"],"complete");assert_eq!(foreign_rows_r1(&target),raw);valid_free_base_r1(&target);
    assert_eq!(fs::read(source).unwrap(),bytes);
}
#[tokio::test]
async fn bossrealm_cy_valid_base_same_role_alias_unknown_blocks_across_reopen_day_and_preserves_raw(){
    let(_donor,source)=endless::pending_donor(7).await;let raw=foreign_rows_r1(&source);let bytes=fs::read(&source).unwrap();
    for epoch in[NOW,NOW+86400]{
        let f=fixture(options(),7,None,epoch).await;let target=f.source.join("diamond_spending.sqlite3");
        endless::copy_native(&source,&target,"endless2_attempts_v1");valid_free_base_r1(&target);assert_eq!(foreign_rows_r1(&target),raw);
        let mut world=World::new(7);world.now=epoch;let run=execute(f,world,Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());
        assert!(rows(&target).is_empty());assert_eq!(foreign_rows_r1(&target),raw);valid_free_base_r1(&target);assert!(run.settings.guildboss_replacement_guard().is_err());
    }
    assert_eq!(fs::read(source).unwrap(),bytes);
}
