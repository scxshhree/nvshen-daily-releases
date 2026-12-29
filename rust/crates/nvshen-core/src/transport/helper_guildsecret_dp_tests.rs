//! Reverse actual producers; common pair/SQL lease is retained across partial write.
//! TYPE/NATIVE/LIVE UNRUN.
use super::*;
use super::super::guildsecret_native_tests::current_helper as gs;
use super::super::festivalclaim_native_tests::helper_boundary as free;
use crate::transport::helper_current_sql_fixture as sql;
use crate::economic::guildsecret_helper_sql_observer as observer;
use std::sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}};
async fn incoming(rid:u32,epoch:u32,late:bool,prefix:bool){
    let _reset=sql::Reset;let _observer=observer::Reset;let(_donor,path)=Box::pin(gs::unknown_donor(prefix)).await;let before=fs::read(&path).unwrap();let image=sql::image(&path,"guildsecret_attempts_v1");
    let f=free::target_fixture(true,rid,epoch,None,"helper-gs-receiver-alias").await;let target=f.source.join("diamond_spending.sqlite3");if !late{fs::copy(&path,&target).unwrap();}
    let observed=Arc::new(AtomicUsize::new(0));let signal=observed.clone();let expected=Arc::new(Mutex::new(None::<Vec<rusqlite::types::Value>>));let original=expected.clone();let mut wait=None;
    if late{let(proof,hook)=sql::busy_delayed(vec![image.clone()]);wait=Some(proof);let capture=target.clone();crate::transport::helper_native::set_test_hook("socket-before-lock",Box::new(move|_|{assert!(original.lock().unwrap().replace(gs::canonical(&capture,"helper_attempts_v1")).is_none());hook(&capture);}));
        observer::set("helper",Box::new(move|seen|{assert_eq!(signal.fetch_add(1,Ordering::SeqCst),0);assert_eq!(seen.kind,"helper");assert_eq!(seen.canonical,*expected.lock().unwrap().as_ref().unwrap());assert_eq!(seen.rejection,if rid==7{Some(crate::economic::Error::Pending.to_string())}else{None});}));}
    let mut world=HelperWorld::new(rid);world.now=epoch;let run=run_helper_fixture(f,world,HelperFault::None).await;if let Some(proof)=wait{proof.finish();assert_eq!(observed.load(Ordering::SeqCst),1,"the original held Connection/foreign result was not observed");}
    assert_eq!(run.result.as_ref().unwrap().done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));if rid==7{assert!(run.settings.guildboss_replacement_guard().is_err());}image.assert_present(&target);assert_eq!(fs::read(path).unwrap(),before);
}
#[tokio::test]
async fn helper_dp_real_guildsecret_unknown_fixed_role_saved_alias_other_role_and_next_day(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,false,false).await;}}}
#[tokio::test]
async fn helper_dp_real_guildsecret_during_final_immediate_wait_rechecks_original_canonical_and_result(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,true,false).await;}}}
#[tokio::test]
async fn helper_dp_guildsecret_complete_first_then_unknown_second_remains_exact_during_next_day_final_checks(){for rid in[7,9]{incoming(rid,NOW+86400,true,true).await;}}
#[tokio::test]
async fn helper_dp_original_partial_10980_keeps_common_pair_and_both_original_sql_writers_locked(){
    let _reset=sql::Reset;let _observer=observer::Reset;let f=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;let economic=f.source.join("diamond_spending.sqlite3");let free=f.root.path().join("free-rewards-v1.sqlite3");let target=economic.clone();let observed=Arc::new(AtomicUsize::new(0));let signal=observed.clone();
    observer::set("helper",Box::new(move|seen|{assert_eq!(signal.fetch_add(1,Ordering::SeqCst),0);assert!(seen.rejection.is_none());
        let pair=std::fs::OpenOptions::new().read(true).write(true).open(target.with_extension("guildsecret-free.lock")).unwrap();assert!(fs2::FileExt::try_lock_exclusive(&pair).is_err(),"original common pair must still be held");
        for path in[&target,&free]{let other=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();other.busy_timeout(Duration::from_millis(1)).unwrap();assert!(other.execute_batch("BEGIN IMMEDIATE").is_err(),"both original SQL writers must be held before the actual partial socket write");}
    }));
    let(waited,wait)=std::sync::mpsc::channel();
    crate::receipts::helper_boundary::set_test_hook("helper-economic-before-pair",Box::new(move|path|{
        assert!(!path.exists());let target=path.to_path_buf();let pair=std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path.with_extension("guildsecret-free.lock")).unwrap();fs2::FileExt::lock_exclusive(&pair).unwrap();let started=std::time::Instant::now();
        std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));assert!(!target.exists(),"the original helper creator must wait for the common pair before create_new");fs2::FileExt::unlock(&pair).unwrap();waited.send(started.elapsed()).unwrap();});
    }));
    crate::transport::helper_native::set_partial_10980_write();let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;assert!(wait.recv_timeout(Duration::from_secs(5)).unwrap()>=Duration::from_millis(120));assert_eq!(observed.load(Ordering::SeqCst),1);assert_eq!(run.result.as_ref().unwrap().kind,Kind::Pending);assert_eq!(run.result.as_ref().unwrap().done,0);assert!(run.trace.writes.is_empty());assert_eq!(run.trace.partial.len(),1);assert_eq!(helper_rows(&economic)[0]["state"],"wire_entered");
}
