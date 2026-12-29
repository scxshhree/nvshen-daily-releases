//! The original Endless socket receives real guildsecret exclusion rows.
use super::*;
use super::super::guildsecret_native_tests::current_combination as secret;
#[tokio::test]async fn guildsecret_actual_same_role_alias_unknown_blocks_original_endless_final_socket_other_role_keeps_daily(){
 for rid in[7,9]{let(_donor,source)=secret::pending_donor(rid).await;let f=endless2_fixture(endless2_options(),7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
  crate::transport::endless2_native::set_test_hook("socket-entering",Box::new(move|_|secret::copy_native(&source,&destination)));
  let run=run_endless2(f,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;if rid==7{assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());}
  else{assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![23901,23911]);assert_eq!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
  let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let raw:String=db.query_row("SELECT record_json FROM guildsecret_attempts_v1",[],|r|r.get(0)).unwrap();assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["state"],"wire_entered");
 }
}
