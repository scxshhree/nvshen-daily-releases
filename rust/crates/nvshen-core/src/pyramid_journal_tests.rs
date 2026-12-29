//! Same real schema and transaction shape tests. UNCOMPILED/UNRUN.
use super::*;
#[test]
fn pyramid_journal_absent_table_is_read_only_and_exact_original_table_is_accepted(){let db=Connection::open_in_memory().unwrap();assert!(!validate_schema(&db).unwrap());assert!(rows(&db).unwrap().is_empty());db.execute_batch(SQL).unwrap();assert!(validate_schema(&db).unwrap());assert!(check_replacement_clear(&db).is_ok());}
#[test]
fn pyramid_journal_rejects_foreign_case_extra_index_trigger_and_wrong_table(){
    for sql in ["CREATE TABLE PYRAMID_ATTEMPTS_V1(id TEXT)","CREATE TABLE pyramid_attempts_v1(id TEXT)"]{let db=Connection::open_in_memory().unwrap();db.execute_batch(sql).unwrap();assert_eq!(validate_schema(&db),Err(Error::Storage));}
    for sql in ["CREATE INDEX foreign_index ON pyramid_attempts_v1(identity)","CREATE TRIGGER foreign_trigger AFTER INSERT ON pyramid_attempts_v1 BEGIN SELECT 1;END"]{let db=Connection::open_in_memory().unwrap();db.execute_batch(SQL).unwrap();db.execute_batch(sql).unwrap();assert_eq!(validate_schema(&db),Err(Error::Storage));}
}
#[test]
fn pyramid_journal_never_treats_malformed_historical_json_as_a_clear_table(){let db=Connection::open_in_memory().unwrap();db.execute_batch(SQL).unwrap();db.execute("INSERT INTO pyramid_attempts_v1 VALUES ('id','identity','role','{}')",[]).unwrap();assert!(rows(&db).is_err());assert!(check_replacement_clear(&db).is_err());}
#[test]
fn pyramid_journal_same_connection_exclusive_wait_is_not_a_new_nested_connection(){let mut db=Connection::open_in_memory().unwrap();let tx=db.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();tx.execute_batch(SQL).unwrap();assert!(validate_schema(&tx).unwrap());assert!(check_replacement_clear(&tx).is_ok());tx.rollback().unwrap();assert!(!validate_schema(&db).unwrap());}
