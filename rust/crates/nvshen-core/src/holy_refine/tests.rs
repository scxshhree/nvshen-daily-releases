use super::*;
use serde_json::json;
use std::collections::BTreeMap;
fn input(ids:&[u32])->public::Input{public::Input{desired:ids.into(),limit:36,diamonds:200,unlimited:false}}
#[test]fn holy_refine_multiset_policy_matches_original_36_rolls_and_full_value_semantics(){
 let max=BTreeMap::from([(10,10),(30,30)]);let mut s=State{count:35,saved:BTreeMap::from([(1,(10,2)),(2,(30,3))]),pending:BTreeMap::from([(1,(20,4)),(2,(10,2))])};
 assert_eq!(decide(&s,&input(&[10,30]),&max).unwrap(),Decision::Roll(vec![]));s.count=36;
 assert_eq!(decide(&s,&input(&[10,30]),&max).unwrap(),Decision::Roll(vec![1,2]));
 s.pending=BTreeMap::from([(1,(10,10)),(2,(30,30))]);assert_eq!(decide(&s,&input(&[10,30]),&max).unwrap(),Decision::Save);
 s.saved=s.pending.clone();assert_eq!(decide(&s,&input(&[10,30]),&max).unwrap(),Decision::Done);
 s.saved=BTreeMap::from([(1,(10,1)),(2,(20,2))]);s.pending=BTreeMap::new();assert_eq!(decide(&s,&input(&[10,10]),&max).unwrap(),Decision::Roll(vec![1]));
 s.pending=BTreeMap::from([(1,(30,30)),(2,(30,30))]);assert_eq!(decide(&s,&input(&[10,30]),&max).unwrap(),Decision::Roll(vec![1]));
}
fn item()->serde_json::Value{json!({"id":99,"base_id":14100204,"main_attr":[],"holy_eqm_attr":[{"pos":1,"attr_id":101,"attr_val":1},{"pos":2,"attr_id":104,"attr_val":1}],"extra":[{"extra_k":10,"extra_v":36}]})}
#[test]fn holy_refine_original_role_folder_pending_is_not_replayed_after_reopen_or_alias(){
 let dir=tempfile::tempdir().unwrap();let source=dir.path();let store=receipts::Store::acquire(source,7,"ns_300").unwrap();
 let name=store.prepare(10,99,"roll",&[1,2],&item(),Some(&json!({"gold":1000,"coin":2_000_000,"red_gold":0})),200).unwrap();drop(store);
 let path=source.join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()).join(name);
 let before=std::fs::read(&path).unwrap();for _ in 0..2{assert!(receipts::Store::acquire(source,7,"ns_300").is_err());}assert_eq!(std::fs::read(path).unwrap(),before);
 assert!(receipts::Store::acquire(source,9,"ns_300").is_ok());
}
#[test]fn holy_refine_legacy_finished_extensions_preserved_and_foreign_receipt_mutation_refused(){
 let dir=tempfile::tempdir().unwrap();let folder=dir.path().join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap());std::fs::create_dir_all(&folder).unwrap();
 let value=json!({"schema":1,"status":"finished","partner":10,"item":99,"action":"save","locks":[],"before":item(),"after":item(),"unknownLegacyField":{"credit":"unconfirmed"}});
 let path=folder.join("original.json");let before=serde_json::to_vec(&value).unwrap();std::fs::write(&path,&before).unwrap();let store=receipts::Store::acquire(dir.path(),7,"ns_300").unwrap();store.current().unwrap();assert_eq!(std::fs::read(&path).unwrap(),before);
 std::fs::write(&path,serde_json::to_vec(&json!({"schema":1,"status":"pending"})).unwrap()).unwrap();assert!(store.current().is_err());
}
#[test]fn holy_refine_original_windows_json_case_is_preserved_and_pending_still_blocks_replay(){
 let dir=tempfile::tempdir().unwrap();let folder=dir.path().join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap());std::fs::create_dir_all(&folder).unwrap();
 let path=folder.join("original.JsOn");let mut value=json!({"schema":1,"status":"finished","partner":10,"item":99,"action":"save","locks":[],"before":item(),"after":item(),"unknownLegacyField":{"credit":"unconfirmed"}});
 let finished=serde_json::to_vec(&value).unwrap();std::fs::write(&path,&finished).unwrap();let store=receipts::Store::acquire(dir.path(),7,"ns_300").unwrap();store.current().unwrap();assert_eq!(std::fs::read(&path).unwrap(),finished);drop(store);
 value["status"]=json!("pending");let pending=serde_json::to_vec(&value).unwrap();std::fs::write(&path,&pending).unwrap();assert!(receipts::Store::acquire(dir.path(),7,"ns_300").err().unwrap().contains("待核实"));assert_eq!(std::fs::read(&path).unwrap(),pending);
 assert!(receipts::Store::acquire(dir.path(),9,"ns_300").is_ok());
}
#[test]fn holy_refine_confirmed_and_not_sent_finish_replace_only_the_owned_original_pending(){
 for not_sent in [false,true]{let dir=tempfile::tempdir().unwrap();let store=receipts::Store::acquire(dir.path(),7,"ns_300").unwrap();let before=item();
  let name=store.prepare(10,99,"roll",&[1,2],&before,Some(&json!({"gold":1000,"coin":2_000_000,"red_gold":0})),200).unwrap();
  store.finish(&name,if not_sent{None}else{Some(&before)},not_sent).unwrap();store.current().unwrap();drop(store);
  let reopened=receipts::Store::acquire(dir.path(),7,"ns_300").unwrap();reopened.current().unwrap();
  let path=dir.path().join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()).join(name);let row:serde_json::Value=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();assert_eq!(row["status"],"finished");assert_eq!(row["before"],before);assert_eq!(row["native_not_sent"].as_bool(),not_sent.then_some(true));
 }
}
#[test]fn holy_refine_options_save_reopens_and_preserves_unrelated_settings(){
 let dir=tempfile::tempdir().unwrap();let store=crate::settings::Store::new(dir.path().join("settings.protected"));let before=store.snapshot().unwrap();
 let saved=store.save_holy_refine_options(before.revision.as_deref(),input(&[101,104])).unwrap();let reopened=store.holy_refine_options(saved.revision.as_deref()).unwrap();assert_eq!(reopened.options,input(&[101,104]));
 let after=store.snapshot().unwrap();assert_eq!(serde_json::to_value(before.params).unwrap(),serde_json::to_value(after.params).unwrap());assert_eq!(before.care,after.care);
 assert!(store.save_holy_refine_options(saved.revision.as_deref(),public::Input{limit:0,..input(&[101])}).is_err());assert_eq!(store.snapshot().unwrap().revision,saved.revision);
}
