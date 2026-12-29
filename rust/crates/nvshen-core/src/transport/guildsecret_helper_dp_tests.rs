//! Actual helper/GS producers with final original SQL and fixed donor roles.
//! TYPE/NATIVE/LIVE UNRUN.
use super::*;
use super::super::helper_native_tests as helper;
use crate::transport::helper_current_sql_fixture as sql;
use crate::economic::guildsecret_helper_sql_observer as observer;
use std::sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}};
pub(crate) async fn unknown_donor(prefix:bool)->(tempfile::TempDir,PathBuf){
    let mut value=options();let mut world=World::new(7);
    if prefix{world.state["hp"]=json!(0);}else{value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);}
    let run=execute(fixture_alias(value,7,None,NOW,"gs-helper-donor").await,world,if prefix{Fault::SecondClaimUnknown}else{Fault::MissingAck}).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(prefix));assert_eq!(run.trace.writes.len(),1+usize::from(prefix));
    let path=run.source.join("diamond_spending.sqlite3");let records=rows(&path);assert_eq!(records.len(),1+usize::from(prefix));assert_eq!(records.last().unwrap()["state"],"wire_entered");if prefix{assert_eq!(records[0]["state"],"complete");assert_ne!(records[0]["before"]["attempt"],records[1]["before"]["attempt"]);}(run.root,path)
}
pub(crate) fn canonical(path:&Path,table:&str)->Vec<rusqlite::types::Value>{
    assert!(matches!(table,"helper_attempts_v1"|"guildsecret_attempts_v1"));let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut statement=db.prepare(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();let found=statement.query_map([],|row|(0..5).map(|column|row.get(column)).collect::<rusqlite::Result<Vec<rusqlite::types::Value>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap().into_iter().filter(|row|match &row[4]{rusqlite::types::Value::Text(raw)=>serde_json::from_str::<Value>(raw).unwrap()["state"]=="wire_entered",_=>false}).collect::<Vec<_>>();assert_eq!(found.len(),1);found.into_iter().next().unwrap()
}
async fn incoming(rid:u32,epoch:u32,late:bool,prefix:bool){
    let _reset=sql::Reset;let _observer=observer::Reset;
    let(_donor,path)=if prefix{Box::pin(helper::current_boundary::prefix_donor()).await}else{Box::pin(helper::helper_unknown_donor(7)).await};let before=fs::read(&path).unwrap();let mut images=vec![sql::image(&path,"helper_attempts_v1")];if prefix{images.push(sql::image(&path,"entries"));}
    let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);let f=fixture_alias(value,rid,None,epoch,"gs-helper-receiver-alias").await;let target=f.source.join("diamond_spending.sqlite3");if !late{fs::copy(&path,&target).unwrap();}
    let observed=Arc::new(AtomicUsize::new(0));let signal=observed.clone();let expected=Arc::new(Mutex::new(None::<Vec<rusqlite::types::Value>>));let original=expected.clone();let mut wait=None;
    if late{let(proof,hook)=sql::busy_delayed(images.clone());wait=Some(proof);let capture=target.clone();crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|{assert!(original.lock().unwrap().replace(canonical(&capture,"guildsecret_attempts_v1")).is_none());hook(&capture);}));
        observer::set("guildsecret",Box::new(move|seen|{assert_eq!(signal.fetch_add(1,Ordering::SeqCst),0);assert_eq!(seen.kind,"guildsecret");assert_eq!(seen.canonical,*expected.lock().unwrap().as_ref().unwrap());assert_eq!(seen.rejection,if rid==7{Some(crate::economic::Error::Pending.to_string())}else{None});}));}
    let mut world=World::new(rid);world.now=epoch;world.state["count_time"]=json!(epoch-100);world.state["end_time"]=json!(epoch+86400);
    let run=execute(f,world,Fault::None).await;if let Some(proof)=wait{proof.finish();assert_eq!(observed.load(Ordering::SeqCst),1,"the original held Connection/foreign result was not observed");}
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));assert!(run.trace.controls.is_empty());if rid==7{assert!(run.settings.guildboss_replacement_guard().is_err());}
    for image in images{image.assert_present(&target);}assert_eq!(fs::read(path).unwrap(),before);
}
#[tokio::test]
async fn guildsecret_dp_real_helper_unknown_fixed_role_saved_alias_other_role_and_next_day(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,false,false).await;}}}
#[tokio::test]
async fn guildsecret_dp_real_helper_during_final_immediate_wait_rechecks_original_canonical_and_result(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,true,false).await;}}}
#[tokio::test]
async fn guildsecret_dp_helper_real_confirmed_category_prefix_and_entries_keep_same_alias_refusal_other_role_positive(){for rid in[7,9]{incoming(rid,NOW+86400,true,true).await;}}
