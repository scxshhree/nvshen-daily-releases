//! Storage callback contract only; no native execution or success authority.
use super::*;
use std::cell::{Cell,RefCell};

#[test]
fn recruit195_storage_four_callbacks_borrow_exact_original_transaction_and_see_owned_insert() {
    for behavior in [TransactionBehavior::Immediate,TransactionBehavior::Exclusive] {
        let fixture=database();
        let before=cleanup_before(&fixture.path,"callback195",7);
        let journal=journal(&before);
        let phases=RefCell::new(Vec::new());
        let borrowed=RefCell::new(Vec::new());
        let operation=Cell::new(None);
        journal.recruit_database_with_connection(behavior,|db| {
            let phase=phases.borrow().len();
            phases.borrow_mut().push(db.is_some());
            if let Some(db)=db {
                assert!(!db.is_autocommit());
                assert_eq!(db.path().map(std::path::Path::new),Some(fixture.path.as_path()));
                borrowed.borrow_mut().push(std::ptr::from_ref(db) as usize);
                assert_eq!(rows(db)?.len(),usize::from(phase==2));
            } else {
                let read=Connection::open_with_flags(&fixture.path,OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .map_err(|_|Error::Storage)?;
                assert_eq!(rows(&read)?.len(),usize::from(phase==3));
            }
            Ok(())
        },|db| {
            operation.set(Some(std::ptr::from_ref::<Connection>(db) as usize));
            insert_reserved(db,&before);
            Ok(())
        }).unwrap();
        assert_eq!(*phases.borrow(),vec![false,true,true,false]);
        let expected=operation.get().unwrap();
        assert_eq!(*borrowed.borrow(),vec![expected,expected]);
        assert_eq!(rows(&fixture.db).unwrap().len(),1);
    }
}

#[test]
fn recruit195_storage_old_callback_adapter_keeps_precommit_rollback_and_postcommit_pending() {
    for fail_at in [2,3] {
        let fixture=database();
        let before=cleanup_before(&fixture.path,"legacy-callback195",7);
        let calls=Cell::new(0);
        let result:Result<(),Error>=journal(&before).recruit_database(TransactionBehavior::Immediate,|| {
            let at=calls.get();calls.set(at+1);
            if at==fail_at {Err(Error::Proof)}else{Ok(())}
        },|db| {insert_reserved(db,&before);Ok(())});
        assert!(matches!(result,Err(Error::Proof)));
        assert_eq!(calls.get(),fail_at+1);
        let retained=rows(&fixture.db).unwrap();
        assert_eq!(retained.len(),usize::from(fail_at==3));
        if fail_at==3 {
            assert_eq!(retained[0].before.attempt,before.attempt);
            assert!(retained[0].pending());
            assert!(retained[0].terminal.is_none());
        }
    }
}

#[test]
fn recruit195_storage_borrowed_postbegin_refusal_never_enters_operation_or_commits() {
    let fixture=database();
    let before=cleanup_before(&fixture.path,"postbegin195",7);
    let calls=Cell::new(0);
    let entered=Cell::new(false);
    let result:Result<(),Error>=journal(&before).recruit_database_with_connection(TransactionBehavior::Immediate,|db| {
        let at=calls.get();calls.set(at+1);
        if at==0 {assert!(db.is_none());Ok(())}
        else {assert!(!db.unwrap().is_autocommit());Err(Error::Proof)}
    },|db| {entered.set(true);insert_reserved(db,&before);Ok(())});
    assert!(matches!(result,Err(Error::Proof)));
    assert_eq!(calls.get(),2);
    assert!(!entered.get());
    assert!(rows(&fixture.db).unwrap().is_empty());
}
