//! The original BOSS socket receives real guildsecret exclusion rows.
use super::*;
use super::super::guildsecret_native_tests::current_combination as secret;
#[tokio::test]async fn guildsecret_actual_same_role_alias_unknown_blocks_original_boss_final_socket_other_role_keeps_fight(){
 for rid in[7,9]{let(_donor,source)=secret::pending_donor(rid).await;let donor=source.clone();let original=fs::read(&source).unwrap();let mut value=options();value["max_fights"]=json!(1);let f=fixture(value,7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
  crate::transport::bossrealm_native::set_test_hook("before-socket-enter",Box::new(move|_|secret::copy_native(&source,&destination)));
  let run=execute(f,World::new(7),Fault::None).await;if rid==7{assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());}
  else{assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
  assert_eq!(fs::read(donor).unwrap(),original);let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let raw:String=db.query_row("SELECT record_json FROM guildsecret_attempts_v1",[],|r|r.get(0)).unwrap();assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["state"],"wire_entered");
 }
}
