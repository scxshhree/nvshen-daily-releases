use super::*;

const QUICK:&str="8ee0812ed4454abaad0d5b89466201a8";
const STAR:&str="0086ae4119664966bc62243eefc1b486";

fn seed_prior(path:&Path) {
    let mut db=Connection::open(path).unwrap();
    let db=db.transaction().unwrap();
    db.execute_batch("CREATE TABLE entries (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,category TEXT NOT NULL,
        reserved INTEGER NOT NULL,spent INTEGER,income INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE TABLE resolution_audit (
        entry_id TEXT PRIMARY KEY,identity TEXT NOT NULL,original_state TEXT NOT NULL,resolution TEXT NOT NULL,
        reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);").unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    for (id,category,reserved,days) in [(QUICK,"quickbattle",50,2),(STAR,"stargod",100,1)] {
        let opened=i64::from(NOW)-days*86400;
        let day=(opened+8*3600)/86400;
        let reason="按原保留金额记账；未核实到账，禁止重发";
        db.execute("INSERT INTO entries VALUES(?,?,?,?,?,NULL,0,'pending',?,?)",
            rusqlite::params![id,identity,day,category,reserved,opened,opened]).unwrap();
        // Same audit and conservative full charge as Python account_pending_at_maximum.
        db.execute("INSERT INTO resolution_audit VALUES(?,?,'pending','accounted',?,?,?)",
            rusqlite::params![id,identity,reserved,reason,opened+10]).unwrap();
        assert_eq!(db.execute("UPDATE entries SET state='accounted',spent=?,updated=? WHERE id=? AND state='pending'",
            rusqlite::params![reserved,opened+10,id]).unwrap(),1);
    }
    db.commit().unwrap();
}

// Do not compare the entire file on success: the same file also receives the two
// new native BOSS receipts. Include every legacy column, its SQLite type, and rowid.
fn legacy_image(path:&Path)->Vec<Vec<Vec<rusqlite::types::Value>>> {
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    ["SELECT rowid,* FROM entries ORDER BY rowid","SELECT rowid,* FROM resolution_audit ORDER BY rowid"]
        .into_iter().map(|sql|{
            let mut query=db.prepare(sql).unwrap();let count=query.column_count();
            let all=query.query_map([],|row|(0..count).map(|index|row.get(index)).collect::<rusqlite::Result<Vec<_>>>())
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            all
        }).collect()
}

#[tokio::test]
async fn bossrealm101_prior_quickbattle_and_stargod_exact_audits_allow_two_free_settlements_without_rewriting_history() {
    let f=fixture(options(),7,None,NOW).await;
    let path=f.source.join("diamond_spending.sqlite3");seed_prior(&path);
    let before=legacy_image(&path);assert_eq!(before[0].len(),2);assert_eq!(before[1].len(),2);
    let run=execute(f,World::new(7),Fault::None).await;
    let summary=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(summary.kind,Kind::Completed,"{}",summary.detail);assert_eq!(summary.done,2);
    assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),[31001,31001]);
    assert_eq!(run.trace.settled_at.len(),2);
    let records=rows(&path);assert_eq!(records.len(),2);
    assert_ne!(records[0]["before"]["attempt"],records[1]["before"]["attempt"]);
    for record in records {assert_eq!(record["state"],"complete");assert_eq!(record["known"]["facts"]["fights"],1);}
    assert_eq!(legacy_image(&path),before);
    let paid=crate::spending::Gate::new(&path,"recruit71","gjx",7,"ns_300",Default::default()).unwrap();
    assert!(matches!(paid.begin("quickbattle",50,10000,i64::from(NOW),Default::default()),Err(crate::spending::Error::Pending)));
    assert_eq!(legacy_image(&path),before);
}

#[tokio::test]
async fn bossrealm101_missing_boss_ack_is_never_replayed_next_day_even_with_two_eligible_unrelated_audits() {
    let f=fixture(options(),7,None,NOW).await;
    let path=f.source.join("diamond_spending.sqlite3");seed_prior(&path);
    let before=legacy_image(&path);
    let first=execute(f,World::new(7),Fault::MissingAck).await;
    assert_eq!(first.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),[31001]);
    assert_eq!(first.batch.as_ref().unwrap().results[0].kind,Kind::Pending);
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let original:String=db.query_row("SELECT record_json FROM bossrealm_attempts_v1",[],|r|r.get(0)).unwrap();drop(db);
    let tomorrow=NOW+86400;
    let next=fixture(options(),7,Some(first.source.clone()),tomorrow).await;
    let mut world=World::new(7);world.now=tomorrow;
    let repeat=execute(next,world,Fault::None).await;
    assert_eq!(repeat.batch.as_ref().unwrap().results[0].done,0);
    assert!(repeat.trace.writes.is_empty()&&repeat.trace.controls.is_empty());
    assert_eq!(rows(&path).len(),1);
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row("SELECT record_json FROM bossrealm_attempts_v1",[],|r|r.get::<_,String>(0)).unwrap(),original);
    assert_eq!(legacy_image(&path),before);
}

#[tokio::test]
async fn bossrealm101_rejects_missing_wrong_pending_current_day_and_partial_charges_before_mutation() {
    let current=(i64::from(NOW)+8*3600)/86400;
    for sql in [
        "DELETE FROM resolution_audit WHERE entry_id=?",
        "UPDATE resolution_audit SET identity=lower(hex(zeroblob(32))) WHERE entry_id=?",
        "UPDATE resolution_audit SET original_state='confirmed' WHERE entry_id=?",
        "UPDATE resolution_audit SET resolution='confirmed' WHERE entry_id=?",
        "UPDATE resolution_audit SET reserved=99 WHERE entry_id=?",
        "UPDATE resolution_audit SET evidence='' WHERE entry_id=?",
        "UPDATE resolution_audit SET created=0 WHERE entry_id=?",
        "UPDATE entries SET spent=99 WHERE id=?",
        "UPDATE entries SET state='pending',spent=NULL WHERE id=?",
        "UPDATE entries SET day=?2 WHERE id=?1",
    ] {
        let f=fixture(options(),7,None,NOW).await;
        let path=f.source.join("diamond_spending.sqlite3");seed_prior(&path);
        let db=Connection::open(&path).unwrap();
        let changed=if sql.contains("?2"){db.execute(sql,rusqlite::params![STAR,current])}
            else{db.execute(sql,[STAR])};
        assert_eq!(changed.unwrap(),1);drop(db);
        let before=legacy_image(&path);
        let run=execute(f,World::new(7),Fault::None).await;
        let summary=&run.batch.as_ref().unwrap().results[0];
        assert_eq!(summary.done,0,"{sql}: {}",summary.detail);
        assert!(run.trace.writes.is_empty()&&run.trace.controls.is_empty(),"{sql}");
        assert!(rows(&path).is_empty(),"{sql}");assert_eq!(legacy_image(&path),before,"{sql}");
    }
}

#[tokio::test]
async fn bossrealm101_changed_audit_after_preflight_stops_original_reserve_and_socket() {
    for point in ["before-journal-create","before-socket-enter"] {
        let f=fixture(options(),7,None,NOW).await;
        let path=f.source.join("diamond_spending.sqlite3");seed_prior(&path);
        let changed=std::rc::Rc::new(std::cell::Cell::new(false));
        let hit=changed.clone();let target=path.clone();
        crate::transport::bossrealm_native::set_test_hook(point,Box::new(move|_|{
            let db=Connection::open(&target).unwrap();
            assert_eq!(db.execute("DELETE FROM resolution_audit WHERE entry_id=?",[STAR]).unwrap(),1);
            hit.set(true);
        }));
        let run=execute(f,World::new(7),Fault::None).await;
        assert!(changed.get(),"not reached: {point}");
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0,"{point}");
        assert!(run.trace.writes.is_empty()&&run.trace.controls.is_empty(),"{point}");
        let saved=legacy_image(&path);assert_eq!(saved[0].len(),2);assert_eq!(saved[1].len(),1);
        if point=="before-journal-create"{assert!(rows(&path).is_empty());}
    }
}
