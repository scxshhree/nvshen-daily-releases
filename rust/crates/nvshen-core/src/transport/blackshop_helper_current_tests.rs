//! New DN cross definitions. Every donor originates in its real saved service/Actor.
//! TYPE/NATIVE/LIVE UNRUN.
use super::*;
use crate::transport::helper_current_sql_fixture as sql;
use crate::economic::blackshop_helper_sql_observer as observer;
use super::super::helper_native_tests as helper;
use std::sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}};

pub(crate) async fn unknown_donor(prefix:bool)->(tempfile::TempDir,PathBuf){
    let mut options=cart();let mut world=ShopWorld::new();
    if prefix{options["items"]=json!("14001:2");world.shelf["item_list"]=json!([shop_offer(14001,11,1,100),shop_offer(14001,12,1,100)]);world.shelf["num"]=json!(2);}
    let run=shop_run(shop_fixture(options,0).await,world,if prefix{ShopFault::SecondMissingAck}else{ShopFault::MissingAck}).await;
    assert_eq!(run.result.as_ref().unwrap().kind,Kind::Pending);assert_eq!(run.result.as_ref().unwrap().done,usize::from(prefix));assert_eq!(run.trace.writes.len(),1+usize::from(prefix));
    let path=run.source.join("diamond_spending.sqlite3");let rows=shop_rows(&path);assert_eq!(rows.len(),1+usize::from(prefix));assert_eq!(rows.last().unwrap()["state"],"wire_entered");if prefix{assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["coinSpent"],100);}
    (run.root,path)
}
pub(crate) fn canonical(path:&Path,table:&str)->Vec<rusqlite::types::Value>{
    assert!(matches!(table,"helper_attempts_v1"|"blackshop_attempts_v1"));let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut statement=db.prepare(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} ORDER BY rowid DESC")).unwrap();
    let rows=statement.query_map([],|row|(0..5).map(|column|row.get(column)).collect::<rusqlite::Result<Vec<rusqlite::types::Value>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let found=rows.into_iter().filter(|row|match &row[4]{rusqlite::types::Value::Text(raw)=>serde_json::from_str::<Value>(raw).unwrap()["state"]=="wire_entered",_=>false}).collect::<Vec<_>>();assert_eq!(found.len(),1);found.into_iter().next().unwrap()
}
async fn incoming(rid:u32,epoch:u32,late:bool,prefix:bool){
    let _sql_reset=sql::Reset;let _observation_reset=observer::Reset;
    let(_donor,path)=if prefix{helper::current_boundary::prefix_donor().await}else{helper::helper_unknown_donor(7).await};let before=fs::read(&path).unwrap();
    let mut images=vec![sql::image(&path,"helper_attempts_v1")];if prefix{images.push(sql::image(&path,"entries"));}
    let baseline=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(baseline.result.as_ref().unwrap().done,1);
    let baseline_path=baseline.source.join("diamond_spending.sqlite3");
    let fixture=boundaries::alias_fixture(if late{&baseline_path}else{&path},rid,epoch).await;let target=fixture.source.join("diamond_spending.sqlite3");
    let observed=Arc::new(AtomicUsize::new(0));let seen=observed.clone();let expected=Arc::new(Mutex::new(None::<Vec<rusqlite::types::Value>>));let recorded=expected.clone();let mut wait=None;
    if late{
        let(proof,hook)=sql::delayed(images.clone());wait=Some(proof);let capture=target.clone();
        crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|_|{assert!(recorded.lock().unwrap().replace(canonical(&capture,"blackshop_attempts_v1")).is_none());hook(&capture);}));
        observer::set("blackshop",Box::new(move|observation|{assert_eq!(seen.fetch_add(1,Ordering::SeqCst),0);assert_eq!(observation.kind,"blackshop");assert_eq!(observation.canonical,*expected.lock().unwrap().as_ref().unwrap());assert_eq!(observation.rejection,if rid==7{Some(crate::economic::Error::Pending.to_string())}else{None});}));
    }
    let mut world=ShopWorld::new();world.rid=rid;world.now=epoch;let run=shop_run(fixture,world,ShopFault::None).await;
    if let Some(proof)=wait{proof.finish();assert_eq!(observed.load(Ordering::SeqCst),1,"must reach original same-Connection canonical and actual foreign result after real SQL wait");}
    let result=run.result.unwrap();assert_eq!(result.done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));if rid==7{assert!(matches!(result.kind,Kind::Pending|Kind::Failed));assert!(run.settings.guildboss_replacement_guard().is_err());}
    for image in &images{image.assert_present(&target);}assert_eq!(fs::read(path).unwrap(),before);
}
#[tokio::test]
async fn blackshop_dn_original_helper_unknown_same_saved_alias_other_role_and_next_day_are_distinct(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,false,false).await;}}}
#[tokio::test]
async fn blackshop_dn_real_helper_unknown_during_final_sql_wait_rechecks_same_connection_canonical_and_role(){for epoch in[NOW,NOW+86400]{for rid in[7,9]{incoming(rid,epoch,true,false).await;}}}
#[tokio::test]
async fn blackshop_dn_helper_confirmed_prefix_and_real_entries_survive_final_foreign_refusal_and_other_role_control(){for rid in[7,9]{incoming(rid,NOW+86400,true,true).await;}}

pub(crate) async fn guildsecret_reverse(from:&Path,rid:u32){
    let image=sql::image(from,"guildsecret_attempts_v1");let original=fs::read(from).unwrap();
    let fixture=boundaries::alias_fixture(from,rid,NOW+86400).await;
    let mut world=ShopWorld::new();world.rid=rid;world.now=NOW+86400;
    let run=shop_run(fixture,world,ShopFault::None).await;
    assert_eq!(run.result.as_ref().unwrap().done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));
    if rid==9{assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3")).last().unwrap()["state"],"complete");}
    image.assert_present(&run.source.join("diamond_spending.sqlite3"));assert_eq!(fs::read(from).unwrap(),original);
}
