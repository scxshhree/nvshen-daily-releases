//! Reverse DN cross definitions: actual helper retains its original owner/lease.
//! TYPE/NATIVE/LIVE UNRUN.
use super::*;
use crate::transport::helper_current_sql_fixture as sql;
use crate::economic::blackshop_helper_sql_observer as observer;
use super::super::blackshop_native_tests::current_cross as shop;
use super::super::festivalclaim_native_tests::helper_boundary as free;
use std::sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}};

async fn incoming(rid:u32,epoch:u32,late:bool,prefix:bool){
    let _sql_reset=sql::Reset;let _observation_reset=observer::Reset;
    let(_donor,path)=Box::pin(shop::unknown_donor(prefix)).await;let before=fs::read(&path).unwrap();let image=sql::image(&path,"blackshop_attempts_v1");
    let fixture=free::target_fixture(true,rid,epoch,None,"helper-blackshop-alias").await;let target=fixture.source.join("diamond_spending.sqlite3");
    if !late{fs::copy(&path,&target).unwrap();}
    let observed=Arc::new(AtomicUsize::new(0));let seen=observed.clone();let expected=Arc::new(Mutex::new(None::<Vec<rusqlite::types::Value>>));let recorded=expected.clone();let mut wait=None;
    if late{
        let(proof,hook)=sql::delayed(vec![image.clone()]);wait=Some(proof);let capture=target.clone();
        crate::transport::helper_native::set_test_hook("socket-before-lock",Box::new(move|_|{assert!(recorded.lock().unwrap().replace(shop::canonical(&capture,"helper_attempts_v1")).is_none());hook(&capture);}));
        observer::set("helper",Box::new(move|observation|{assert_eq!(seen.fetch_add(1,Ordering::SeqCst),0);assert_eq!(observation.kind,"helper");assert_eq!(observation.canonical,*expected.lock().unwrap().as_ref().unwrap());assert_eq!(observation.rejection,if rid==7{Some(crate::economic::Error::Pending.to_string())}else{None});}));
    }
    let mut world=HelperWorld::new(rid);world.now=epoch;let run=run_helper_fixture(fixture,world,HelperFault::None).await;
    if let Some(proof)=wait{proof.finish();assert_eq!(observed.load(Ordering::SeqCst),1,"must reach original same-Connection canonical and actual foreign result after real SQL wait");}
    let result=run.result.unwrap();assert_eq!(result.done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));if rid==7{assert!(matches!(result.kind,Kind::Pending|Kind::Failed));assert!(run.settings.guildboss_replacement_guard().is_err());}
    image.assert_present(&target);assert_eq!(fs::read(path).unwrap(),before);
}
#[tokio::test]
async fn helper_dn_original_blackshop_unknown_same_saved_alias_other_role_and_next_day_are_distinct(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,false,false).await;}}}
#[tokio::test]
async fn helper_dn_real_blackshop_unknown_during_final_sql_wait_rechecks_same_connection_canonical_and_role(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,true,false).await;}}}
#[tokio::test]
async fn helper_dn_blackshop_confirmed_first_purchase_and_unknown_second_remain_exact_through_final_foreign_checks(){for rid in[7,9]{incoming(rid,NOW+86400,true,true).await;}}
