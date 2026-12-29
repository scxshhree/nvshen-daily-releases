//! Actual saved account/service/Actor/TCP/original same-DB definitions.
//! UNCOMPILED / UNRUN. The old registry entry is used only for manual dispatch.
use super::*;

#[tokio::test]
async fn endless_r2_full_direct_result_zero_one_two_after_real_ack_settles_once_without_preparation(){
    for(fault,result)in[(EndlessFault::FullDirect0,0),(EndlessFault::FullDirect1,1),(EndlessFault::FullDirect2,2)]{
        let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),fault).await;
        let summary=&run.batch.as_ref().unwrap().results[0];assert_eq!(summary.kind,Kind::Completed);assert_eq!(summary.done,1);
        assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![23901]);
        let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
        assert_eq!(rows[0]["known"]["facts"]["settlements"],1);assert_eq!(rows[0]["known"]["facts"]["win"],result==1);assert_eq!(rows[0]["known"]["facts"]["rewards"],json!({}));
        assert_eq!(rows[0]["known"]["history"].as_array().unwrap().iter().filter(|p|p["command"]==20006).count(),1);assert!(rows[0]["controls"].as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn endless_r2_full_direct_nonempty_reward_requires_actual_original_resource_credit(){
    for fault in[EndlessFault::FullDirectReward,EndlessFault::FullDirectMissingReward]{
        let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),fault).await;
        let summary=&run.batch.as_ref().unwrap().results[0];let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
        assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![23901]);
        if fault==EndlessFault::FullDirectReward{assert_eq!(summary.kind,Kind::Completed);assert_eq!(summary.done,1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["rewards"]["1"],100);
            let old=rows[0]["before"]["snapshot"]["assets"]["coin"].as_u64().unwrap();assert_eq!(rows[0]["known"]["facts"]["after"]["assets"]["coin"].as_u64(),Some(old+100));}
        else{assert_eq!(summary.kind,Kind::Pending);assert_eq!(summary.done,0);assert_ne!(rows[0]["state"],"complete");assert!(rows[0]["known"].is_null());}
    }
}

#[tokio::test]
async fn endless_r2_full_direct_20002_runs_actual_speed_playback_buff_and_durable_controls(){
    let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::FullDirect20002).await;
    assert_eq!(run.batch.unwrap().results[0].done,1);let writes=run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>();assert_eq!(&writes[..3],&[23901,20022,20019]);
    let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");
    assert!(!writes.contains(&20001)||writes.iter().position(|c|*c==20001).unwrap()>2);
    for command in[20022,20019,23911]{assert!(rows[0]["controls"].as_array().unwrap().iter().any(|c|c["command"]==command&&c["written"]==true));}
}

#[tokio::test]
async fn endless_r2_full_new_preparation_still_requires_its_real_ack_and_keeps_unknown(){
    let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::FullPrepareMissingAck).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![23901,20001]);
    let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");assert!(rows[0]["known"].is_null());
}

#[tokio::test]
async fn endless_r2_daily_satisfied_zero_formation_and_want_read_original_objective_without_challenge(){
    for finish in[1,2]{let mut options=endless2_options();options["formation"]=json!(0);options["want"]=json!(0);options["hidden"]=json!({"keep":false});
        let fixture=endless2_fixture(options.clone(),7,None,NOW).await;let params=fs::read(fixture.source.join("task_params.json")).unwrap();let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.finish=finish;
        let run=run_endless2(fixture,world,EndlessFault::None).await;let summary=&run.batch.as_ref().unwrap().results[0];assert_ne!(summary.kind,Kind::Failed);assert_ne!(summary.kind,Kind::Pending);assert_eq!(summary.done,0);
        assert!(run.trace.commands.contains(&10400));assert!(!run.trace.commands.contains(&20060));assert!(!run.trace.commands.contains(&23900));assert!(run.trace.writes.is_empty());
        assert!(endless2_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),params);
    }
}

#[tokio::test]
async fn endless_r2_unsatisfied_daily_zero_range_rejects_after_native_daily_and_combat_with_no_write(){
    let mut options=endless2_options();options["formation"]=json!(0);options["want"]=json!(0);
    let run=run_endless2(endless2_fixture(options,7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;
    let summary=&run.batch.as_ref().unwrap().results[0];assert_eq!(summary.kind,Kind::Failed);assert_eq!(summary.done,0);assert!(run.trace.commands.contains(&10400));assert!(run.trace.commands.contains(&20060));assert!(!run.trace.commands.contains(&23900));assert!(run.trace.writes.is_empty());assert!(endless2_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn endless_r2_full_and_dry_zero_range_keep_original_rejection_and_zero_gameplay(){
    for dry in[false,true]{let mut options=full_options();options["dry_run"]=json!(dry);options["formation"]=json!(0);options["want"]=json!(0);
        let run=run_endless2(endless2_fixture(options,7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::None).await;
        assert!(run.batch.is_err()||run.batch.as_ref().is_ok_and(|batch|batch.results[0].kind==Kind::Failed));assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&23901));assert!(endless2_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
    }
}
