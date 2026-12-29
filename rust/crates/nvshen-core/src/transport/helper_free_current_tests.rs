//! Current saved ordinary/composite service routes against real helper donors.
use super::*;
use crate::transport::helper_current_sql_fixture as sql;
use super::super::helper_native_tests::helper_unknown_donor;

fn festival_world(rid:u32,now:u32)->World{
    let mut world=World::new("festival",rid,now);
    for event in &mut world.events{if event["bid"]==93018{event["panel_type"]=json!(102);event["cli_type"]=json!(55);event["title"]=json!("Helper matrix original Festival");}}
    world
}
pub(crate) struct FreeDonor {pub(crate) root:tempfile::TempDir,pub(crate) source:PathBuf,pub(crate) free:PathBuf,pub(crate) image:sql::Image,pub(crate) bytes:Vec<u8>}
pub(crate) async fn free_donor(composite:bool,rid:u32)->FreeDonor {
    let tag=if composite{"festival"}else{"none"};let f=fixture(params(tag,false),rid,NOW,None).await;
    let run=if composite{public(f,festival_world(rid,NOW),Fault::MissingAck).await}else{super::revision2::ordinary(f,"sign",World::new("generic",rid,NOW),Fault::MissingAck).await};
    let expected=if composite{24812}else{14101};assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![expected],"real donor must actually send its original mutation");
    let rows=rows(&run.free);assert_eq!(rows.len(),1);assert_eq!(rows[0].1,"attempted");let before:Value=serde_json::from_str(&rows[0].2).unwrap();assert_eq!(before.get(crate::receipts::ordinary::ORIGIN_KEY).is_some(),composite);
    let image=sql::image(&run.free,"free_reward_receipts");let bytes=fs::read(&run.free).unwrap();FreeDonor{root:run.root,source:run.source,free:run.free,image,bytes}
}
pub(crate) async fn target_fixture(helper:bool,rid:u32,epoch:u32,shared:Option<(PathBuf,PathBuf)>,account:&str)->Fixture {
    let mut saved=params("none",false);if helper{saved["helper"]=json!({"dj_1":1});}else{saved["battlepass"]=crate::transport::battlepass_executor::tests::pass_fixture274::options274();}
    fixture_as(saved,rid,epoch,shared,account).await
}
async fn reverse(composite:bool,rid:u32,epoch:u32){
    let _reset=sql::Reset;let(_donor,source)=Box::pin(helper_unknown_donor(rid)).await;let original=fs::read(&source).unwrap();let image=sql::image(&source,"helper_attempts_v1");
    let f=fixture_as(params(if composite{"festival"}else{"none"},false),7,epoch,None,"free-helper-alias").await;
    let(proof,hook)=sql::delayed(vec![image.clone()]);crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",hook);
    let run=if composite{public(f,festival_world(7,epoch),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,epoch),Fault::None).await};proof.finish();image.assert_present(&run.source.join("diamond_spending.sqlite3"));assert_eq!(fs::read(&source).unwrap(),original);
    let own=rows(&run.free);assert_eq!(own.len(),1);let batch=run.batch.as_ref().unwrap();
    if composite&&rid!=7 {eprintln!("[helper-free-original-positive-result] donor_rid={rid}; epoch={epoch}; summary={:?}; writes={:?}; own_states={:?}",batch.results[0],run.trace.writes,own.iter().map(|row|(&row.0,&row.1)).collect::<Vec<_>>());}
    if rid==7 {assert!(run.trace.writes.is_empty());assert_eq!(batch.results[0].done,0);assert_eq!(own[0].1,"not_sent","original transport must prove no entry before foreign refusal");assert!(run.settings.guildboss_replacement_guard().is_err());}
    else {assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![if composite{24812}else{14101}]);assert_eq!(batch.results[0].done,1);assert_eq!(own[0].1,"confirmed");}
}

#[tokio::test]
async fn helper_current_both_free_owners_restart_next_day_keep_original_helper_raw_and_refuse_source_update(){
    for composite in[false,true]{let _reset=sql::Reset;let(_root,donor)=Box::pin(helper_unknown_donor(7)).await;let original=sql::image(&donor,"helper_attempts_v1");let f=fixture_as(params(if composite{"festival"}else{"none"},false),7,NOW,None,"first-free-alias").await;
        let(proof,hook)=sql::delayed(vec![original.clone()]);crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",hook);
        let first=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};proof.finish();assert!(first.trace.writes.is_empty());assert_eq!(rows(&first.free)[0].1,"not_sent");
        let path=first.source.join("diamond_spending.sqlite3");let bytes=fs::read(&path).unwrap();let old_free=sql::image(&first.free,"free_reward_receipts");let saved=fs::read(first.root.path().join("settings.protected")).unwrap();let next=first.root.path().join("next-source");fs::create_dir(&next).unwrap();fs::write(next.join("task_params.json"),b"{}").unwrap();assert!(first.settings.import_folder(first.settings.snapshot().unwrap().revision.as_deref(),&next).is_err());assert!(first.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(first.root.path().join("settings.protected")).unwrap(),saved);
        let f=fixture_as(params(if composite{"festival"}else{"none"},false),7,NOW+86400,Some((first.source.clone(),first.free.clone())),"restart-free-alias").await;
        let second=if composite{public(f,festival_world(7,NOW+86400),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,NOW+86400),Fault::None).await};assert!(second.trace.writes.is_empty());assert_eq!(second.batch.as_ref().unwrap().results[0].done,0);original.assert_present(&path);old_free.assert_present(&first.free);assert_eq!(fs::read(path).unwrap(),bytes);
    }
}

#[derive(Clone,Copy,Debug)]enum Changed{Raw,Identity,Day,Schema,Trigger,Index,Entries}
fn change(db:&Connection,changed:Changed){match changed{
    Changed::Raw=>{db.execute("UPDATE helper_attempts_v1 SET record_json=record_json||' '",[]).unwrap();},
    Changed::Identity=>{db.execute("UPDATE helper_attempts_v1 SET identity=?",["0".repeat(64)]).unwrap();},
    Changed::Day=>{let raw:String=db.query_row("SELECT record_json FROM helper_attempts_v1",[],|r|r.get(0)).unwrap();let mut v:Value=serde_json::from_str(&raw).unwrap();v["before"]["day"]=json!(v["before"]["day"].as_i64().unwrap()+1);db.execute("UPDATE helper_attempts_v1 SET record_json=?",[serde_json::to_string(&v).unwrap()]).unwrap();},
    Changed::Schema=>{db.execute_batch("ALTER TABLE helper_attempts_v1 ADD COLUMN unexpected TEXT").unwrap();},
    Changed::Trigger=>{db.execute_batch("CREATE TRIGGER helper_boundary_untrusted AFTER UPDATE ON helper_attempts_v1 BEGIN SELECT 1; END").unwrap();},
    Changed::Index=>{db.execute_batch("CREATE INDEX helper_boundary_untrusted ON helper_attempts_v1(identity)").unwrap();},
    Changed::Entries=>{db.execute("UPDATE entries SET reserved=reserved+1",[]).unwrap();},
}}
#[tokio::test]
async fn helper_current_both_free_owners_recheck_other_role_original_raw_identity_day_schema_trigger_index_entries_after_wait(){
    for composite in[false,true]{for changed in[Changed::Raw,Changed::Identity,Changed::Day,Changed::Schema,Changed::Trigger,Changed::Index,Changed::Entries]{let _reset=sql::Reset;let donor=super::super::helper_native_tests::current_boundary::prefix_donor_role(9).await;let before=fs::read(&donor.1).unwrap();let images=vec![sql::image(&donor.1,"helper_attempts_v1"),sql::image(&donor.1,"entries")];let f=fixture_as(params(if composite{"festival"}else{"none"},false),7,NOW,None,"strict-free-alias").await;
        let(proof,hook)=sql::delayed_with(images,Box::new(move|db|change(db,changed)));crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",hook);
        let run=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};proof.finish();assert!(run.trace.writes.is_empty(),"{composite}/{changed:?}");assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(rows(&run.free)[0].1,"not_sent");assert_eq!(fs::read(&donor.1).unwrap(),before);
    }}
}

#[tokio::test]
async fn helper_current_both_free_owners_refuse_equal_foreign_journal_leaf_replacement_before_final_sql(){
    for composite in[false,true]{let _reset=sql::Reset;let reached=Arc::new(std::sync::atomic::AtomicUsize::new(0));let signal=reached.clone();crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",Box::new(move|path|{signal.fetch_add(1,std::sync::atomic::Ordering::SeqCst);equal_replace(path);}));
        let f=fixture(params(if composite{"festival"}else{"none"},false),7,NOW,None).await;let run=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};assert_eq!(reached.load(std::sync::atomic::Ordering::SeqCst),1);assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"not_sent","composite={composite} result={:?}",run.batch);
    }
}
#[tokio::test]
async fn helper_current_ordinary_foreign_leaf_refusal_cannot_retarget_changed_own_free_file_or_canonical_before(){
    for replace in [false,true]{
        let _reset=sql::Reset;
        crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|path|{
            if replace{equal_replace(path);}else{
                let db=Connection::open(path).unwrap();
                assert_eq!(db.execute("UPDATE free_reward_receipts SET before_json=before_json||' ' WHERE task='sign' AND state='attempted'",[]).unwrap(),1);
            }
        }));
        crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",Box::new(equal_replace));
        let f=fixture(params("none",false),7,NOW,None).await;
        let run=super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await;
        assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
        let original=rows(&run.free);assert_eq!(original.len(),1);assert_eq!(original[0].1,"attempted");
        if !replace{assert!(original[0].2.ends_with(' '));}
    }
}
#[tokio::test]async fn helper_current_ordinary_final_sql_wait_blocks_same_role_alias_unknown_without_any_sign_wire(){reverse(false,7,NOW).await;}
#[tokio::test]async fn helper_current_composite_final_sql_wait_blocks_same_role_alias_unknown_and_keeps_original_not_sent(){reverse(true,7,NOW).await;}
#[tokio::test]async fn helper_current_ordinary_other_role_unknown_keeps_original_sign_usable_after_real_sql_wait(){reverse(false,9,NOW).await;}
#[tokio::test]async fn helper_current_composite_other_role_unknown_keeps_original_festival_usable_after_real_sql_wait(){reverse(true,9,NOW).await;}
#[tokio::test]async fn helper_current_both_free_owners_recheck_old_helper_unknown_after_new_day_sql_wait(){for composite in[false,true]{reverse(composite,7,NOW+86400).await;}}

#[tokio::test]
async fn helper_current_ordinary_and_composite_actual_partial_writes_keep_original_attempted_canonical_rows(){
    for composite in[false,true]{let _reset=sql::Reset;let command=if composite{24812}else{14101};crate::receipts::helper_boundary::partial_next(command);
        let f=fixture(params(if composite{"festival"}else{"none"},false),7,NOW,None).await;
        let run=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};
        let written=crate::receipts::helper_boundary::take_partial_written();assert_eq!(written.len(),1);assert_eq!(written[0].0,command);assert!(written[0].1>0&&written[0].1<written[0].2);assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"attempted");assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.settings.guildboss_replacement_guard().is_err());
    }
}

#[tokio::test]
async fn helper_current_helper_prefix_survives_ordinary_and_composite_final_foreign_refusal(){
    for composite in[false,true]{let _reset=sql::Reset;let donor=super::super::helper_native_tests::current_boundary::prefix_donor().await;let before=fs::read(&donor.1).unwrap();
        let images=vec![sql::image(&donor.1,"helper_attempts_v1"),sql::image(&donor.1,"entries")];let f=fixture_as(params(if composite{"festival"}else{"none"},false),7,NOW,None,"prefix-free-alias").await;let(proof,hook)=sql::delayed(images.clone());crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",hook);
        let run=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};proof.finish();assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"not_sent");for image in images{image.assert_present(&run.source.join("diamond_spending.sqlite3"));}assert_eq!(fs::read(&donor.1).unwrap(),before);
    }
}

#[path="blackshop_free_dn_tests.rs"]
pub(crate) mod current_blackshop;
#[path="guildsecret_helper_free_dp_tests.rs"]
pub(crate) mod current_guildsecret;
