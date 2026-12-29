//! Both original free producers use the one current physical economic custody.
//! TYPE/NATIVE/LIVE UNRUN.
use super::*;
use super::super::super::blackshop_native_tests::current_cross as shop;

async fn reverse(composite:bool,rid:u32,epoch:u32,prefix:bool){
    let _reset=sql::Reset;let(_donor,path)=Box::pin(shop::unknown_donor(prefix)).await;let before=fs::read(&path).unwrap();let image=sql::image(&path,"blackshop_attempts_v1");
    let f=fixture_as(params(if composite{"festival"}else{"none"},false),rid,epoch,None,"free-blackshop-dn-alias").await;
    let(proof,hook)=sql::delayed(vec![image.clone()]);crate::receipts::helper_boundary::set_test_hook("free-helper-before-sql",hook);
    let run=if composite{public(f,festival_world(rid,epoch),Fault::None).await}else{super::super::revision2::ordinary(f,"sign",World::new("generic",rid,epoch),Fault::None).await};proof.finish();
    let economic=run.source.join("diamond_spending.sqlite3");image.assert_present(&economic);assert_eq!(fs::read(path).unwrap(),before);let own=rows(&run.free);assert_eq!(own.len(),1);
    if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(own[0].1,"not_sent");assert!(run.settings.guildboss_replacement_guard().is_err());}
    else{assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![if composite{24812}else{14101}]);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(own[0].1,"confirmed");}
}
#[tokio::test]
async fn blackshop_dn_both_original_free_senders_recheck_late_same_alias_unknown_on_held_economic_connection(){for composite in[false,true]{for epoch in[NOW,NOW+86400]{reverse(composite,7,epoch,false).await;}}}
#[tokio::test]
async fn blackshop_dn_both_original_free_senders_keep_other_role_positive_after_real_economic_sql_wait(){for composite in[false,true]{reverse(composite,9,NOW,false).await;}}
#[tokio::test]
async fn blackshop_dn_confirmed_purchase_prefix_and_unknown_second_survive_both_free_final_rejections(){for composite in[false,true]{reverse(composite,7,NOW+86400,true).await;}}
#[tokio::test]
async fn blackshop_dn_absent_economic_source_is_created_once_by_original_free_lease_without_stale_second_capture(){
    for composite in[false,true]{let _reset=sql::Reset;let f=fixture(params(if composite{"festival"}else{"none"},false),7,NOW,None).await;let path=f.source.join("diamond_spending.sqlite3");assert!(!path.exists());
        let run=if composite{public(f,festival_world(7,NOW),Fault::None).await}else{super::super::revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![if composite{24812}else{14101}]);assert_eq!(rows(&run.free)[0].1,"confirmed");
        let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let count:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('blackshop_attempts_v1','helper_attempts_v1')",[],|row|row.get(0)).unwrap();assert_eq!(count,0,"exclusion creates no native producer attempt or completion");
    }
}
