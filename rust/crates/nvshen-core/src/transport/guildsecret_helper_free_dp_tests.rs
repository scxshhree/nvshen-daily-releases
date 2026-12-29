//! Original free owners keep both GS and helper pending checks on one ATTACH connection.
//! TYPE/NATIVE/LIVE UNRUN.
use super::*;
use super::super::super::helper_native_tests as helper;
async fn reverse(composite:bool,rid:u32,epoch:u32,prefix:bool,corrupt:bool){
    let _reset=sql::Reset;let(_donor,path)=if prefix{Box::pin(helper::current_boundary::prefix_donor()).await}else{Box::pin(helper::helper_unknown_donor(7)).await};let before=fs::read(&path).unwrap();let mut images=vec![sql::image(&path,"helper_attempts_v1")];if prefix{images.push(sql::image(&path,"entries"));}
    let f=fixture_as(params(if composite{"festival"}else{"none"},false),rid,epoch,None,"attached-helper-dp-alias").await;
    let(proof,hook)=if corrupt{sql::busy_delayed_with(images.clone(),Box::new(|db|{assert!(db.execute("UPDATE entries SET reserved=reserved+1",[]).unwrap()>0);} ))}else{sql::busy_delayed(images.clone())};
    crate::receipts::helper_boundary::set_test_hook("free-helper-attached-before-sql",hook);
    let run=if composite{public(f,festival_world(rid,epoch),Fault::None).await}else{super::super::revision2::ordinary(f,"sign",World::new("generic",rid,epoch),Fault::None).await};proof.finish();let own=rows(&run.free);assert_eq!(own.len(),1);
    if rid==7||corrupt{assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(own[0].1,"not_sent");}
    else{assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![if composite{24812}else{14101}]);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(own[0].1,"confirmed");}
    if !corrupt{for image in images{image.assert_present(&run.source.join("diamond_spending.sqlite3"));}}assert_eq!(fs::read(path).unwrap(),before);
}
#[tokio::test]
async fn guildsecret_dp_both_free_original_senders_keep_helper_same_alias_next_day_refusal_and_other_role_positive_on_attached_sql(){for composite in[false,true]{for epoch in[NOW,NOW+86400]{for rid in[7,9]{reverse(composite,rid,epoch,false,false).await;}}}}
#[tokio::test]
async fn guildsecret_dp_both_free_original_senders_validate_real_helper_prefix_entries_on_attached_economic_schema(){for composite in[false,true]{for corrupt in[false,true]{reverse(composite,9,NOW+86400,true,corrupt).await;}}}
#[tokio::test]
async fn guildsecret_dp_both_free_original_senders_legitimately_create_absent_economic_once_and_finish_without_self_lock(){
    for composite in[false,true]{let _reset=sql::Reset;let f=fixture(params(if composite{"festival"}else{"none"},false),7,NOW,None).await;let path=f.source.join("diamond_spending.sqlite3");assert!(!path.exists());
        let run=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
        let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('helper_attempts_v1','guildsecret_attempts_v1')",[],|row|row.get(0)).unwrap(),0,"cross exclusion may not manufacture a producer record or completion");
    }
}
