//! Real native fixture output, exact SQLite schema and complete-history replay.
use super::*;
#[tokio::test]
async fn story_journal_native_complete_and_pending_rows_are_independently_replayed_from_actual_tcp_fixture() {
    for pending in [false,true] {let (_root,path)=crate::transport::recruit_native_read::action::story_sweep_native_journal_fixture(pending).await;
        let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let records=rows(&db).unwrap();assert_eq!(records.len(),1);assert_eq!(records[0].pending(),pending);assert_eq!(check_replacement_clear(&db),if pending{Err(Error::Pending)}else{Ok(())});records[0].validate().unwrap();
    }
}
#[tokio::test]
async fn story_journal_terminal_phase_dto_native_counter_or_intermediate_asset_corruption_is_rejected_byte_exact() {
    let (_root,path)=crate::transport::recruit_native_read::action::story_sweep_native_journal_fixture(false).await;let db=Connection::open(&path).unwrap();let original=rows(&db).unwrap().remove(0);let raw=encode(&original).unwrap();
    for case in 0..7 {let mut value:Value=serde_json::from_str(&raw).unwrap();match case {
        0=>value["version"]=json!(4),1=>value["before"]["plan"]["target"]=json!(10040),2=>value["known"]["facts"]["swept"]=json!(0),
        3=>value["known"]["history"][0]["data"]["code"]=json!(0),4=>value["before"]["legacy"]["receipt"]["pending"]=json!({}),
        5=>value["before"]["run"]=json!("00000000000000000000000000000000"),_=>value["known"]["reads"][0]["floor"]=json!(999)}
        let changed=serde_json::to_string(&value).unwrap();db.execute("UPDATE story_sweep_attempts_v1 SET record_json=?",[&changed]).unwrap();assert!(rows(&db).is_err(),"{case}");
        assert_eq!(db.query_row::<String,_,_>("SELECT record_json FROM story_sweep_attempts_v1",[],|r|r.get(0)).unwrap(),changed);db.execute("UPDATE story_sweep_attempts_v1 SET record_json=?",[&raw]).unwrap();
    }
    assert_eq!(encode(&rows(&db).unwrap()[0]).unwrap(),raw);
}
#[test]
fn story_journal_schema_case_columns_indexes_and_triggers_fail_closed_instead_of_trusting_terminal_strings() {
    for ddl in ["CREATE TABLE story_sweep_attempts_v1 (id TEXT PRIMARY KEY,state TEXT)","CREATE TABLE STORY_SWEEP_ATTEMPTS_V1 (id TEXT)","CREATE VIEW story_sweep_attempts_v1 AS SELECT 'complete' state"] {
        let db=Connection::open_in_memory().unwrap();db.execute_batch(ddl).unwrap();assert!(rows(&db).is_err());
    }
    for extra in ["CREATE INDEX unexpected_sweep ON story_sweep_attempts_v1(identity)","CREATE TRIGGER unexpected_sweep AFTER INSERT ON story_sweep_attempts_v1 BEGIN SELECT 1; END"] {let db=Connection::open_in_memory().unwrap();db.execute_batch(SQL).unwrap();db.execute_batch(extra).unwrap();assert!(rows(&db).is_err());}
}

#[tokio::test]
async fn story_push_shape_journal_replays_real_native_ordinary_pushes_and_rejects_canonical_nonempty_or_metadata_corruption() {
    let (_root,path)=crate::transport::recruit_native_read::action::story_sweep_native_journal_fixture(false).await;
    let db=Connection::open(&path).unwrap();let original=rows(&db).unwrap().remove(0);original.validate().unwrap();
    assert_eq!(original.state,"complete");let raw=encode(&original).unwrap();
    assert!(original.known.as_ref().unwrap().history.iter().any(|fact|fact.command==10512));
    for fault in 0..4 {
        let mut changed=original.clone();let fact=changed.known.as_mut().unwrap().history.iter_mut().find(|fact|fact.command==10512).unwrap();
        let row=&mut fact.data["item_list"][0];
        match fault {
            0=>row["gemstones"]=json!([{"lev":1}]),
            1=>row["holy_eqm_attr"]=json!([{"pos":1,"attr_id":1,"attr_val":1}]),
            2=>row["storage"]=json!(2),_=>row["pos"]=json!(999),
        }
        fact.body=crate::codec::encode_fields(&Codec::bundled().unwrap().schema.recv["10512"],&fact.data,0).unwrap();
        fact.packet().unwrap();let corrupt=encode(&changed).unwrap();
        db.execute("UPDATE story_sweep_attempts_v1 SET record_json=?",[&corrupt]).unwrap();
        assert!(rows(&db).is_err(),"canonical native push corruption {fault}");
        assert_eq!(db.query_row::<String,_,_>("SELECT record_json FROM story_sweep_attempts_v1",[],|r|r.get(0)).unwrap(),corrupt);
        db.execute("UPDATE story_sweep_attempts_v1 SET record_json=?",[&raw]).unwrap();
        assert_eq!(encode(&rows(&db).unwrap()[0]).unwrap(),raw);
    }
}
