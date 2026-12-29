use super::*;
#[tokio::test]
async fn interstellar_ack_loss_duplicate_partial_cancel_disconnect_and_missing_result_never_settle(){
    for fault in[Fault::MissingAck,Fault::DuplicateAck,Fault::PartialWrite,Fault::CancelAfterAck,Fault::DisconnectAfterAck,Fault::MissingResult]{
        let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;assert_eq!(result(&run).done,0,"{fault:?}");assert_eq!(result(&run).kind,Kind::Pending,"{fault:?}");
        assert!(run.trace.writes.len()<=1);if fault==Fault::PartialWrite{assert!(run.trace.partial);}else{assert_eq!(run.trace.writes.len(),1);}let records=parsed(&run);assert_eq!(records.len(),1);assert_ne!(records[0]["state"],"complete");assert!(records[0]["known"].is_null());
    }
}
#[tokio::test]
async fn interstellar_wrong_result_missing_credit_debit_refund_and_false_loss_health_remain_unknown(){
    for fault in[Fault::WrongResult,Fault::NoCredit,Fault::DebitRefund,Fault::NoHealthLoss]{let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;
        assert_eq!(result(&run).done,0,"{fault:?}");assert_eq!(result(&run).kind,Kind::Pending,"{fault:?}");assert_eq!(run.trace.writes.len(),1);assert_ne!(parsed(&run)[0]["state"],"complete");}
}
#[tokio::test]
async fn interstellar_actual_controls_refuse_foreign_type_and_unowned_initial_formation_without_replay(){
    for fault in[Fault::WrongCombatType,Fault::WrongTeam]{let mut saved=options();saved["skip_fight"]=json!(false);let run=execute(fixture(saved,7,None,NOW).await,World::new(7),fault).await;
        assert_eq!(result(&run).kind,Kind::Pending);assert_eq!(result(&run).done,0);assert!(run.trace.controls.is_empty());assert_eq!(run.trace.writes.len(),1);assert_ne!(parsed(&run)[0]["state"],"complete");}
}
#[tokio::test]
async fn interstellar_native_post_read_missing_duplicate_partial_late_identity_cycle_or_map_never_confirms(){
    for fault in[Fault::MissingPostState,Fault::DuplicatePostState,Fault::PartialPostState,Fault::LatePostState,Fault::ChangedCycle,Fault::ForeignRole,Fault::ChangedMap,Fault::DayAfterAck]{
        let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;assert_eq!(result(&run).kind,Kind::Pending,"{fault:?}");assert_eq!(result(&run).done,0,"{fault:?}");assert_eq!(run.trace.writes.len(),1);assert_ne!(parsed(&run)[0]["state"],"complete");}
}
#[tokio::test]
async fn interstellar_source_replacement_after_ack_keeps_original_record_and_stops_next_gameplay(){
    let f=fixture(options(),7,None,NOW).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let run=execute(f,World::new(7),Fault::SourceAfterAck).await;
    assert_eq!(result(&run).kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(result(&run).done,0);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_ne!(parsed(&run)[0]["state"],"complete");
}
#[tokio::test]
async fn interstellar_offer_identity_duplicate_and_missing_are_not_confirmed_empty_choices(){
    for fault in[Fault::WrongOffer,Fault::DuplicateOffer,Fault::MissingOffer]{let mut world=World::new(7);world.floor(1,3021);let run=execute(fixture(options(),7,None,NOW).await,world,fault).await;
        assert_eq!(result(&run).kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].1["action"],0);assert_eq!(result(&run).done,0);assert_ne!(parsed(&run)[0]["state"],"complete");}
}
#[tokio::test]
async fn interstellar_recovery_relic_hire_and_order_each_require_independent_actual_effect(){
    for(event,fault)in[(710203,Fault::NoRecovery),(3021,Fault::NoBuff),(710205,Fault::WrongHire),(710201,Fault::WrongOrder)]{
        let mut saved=options();let mut world=World::new(7);world.floor(1,event);world.heroes[0]["hp_per"]=json!(10);if fault==Fault::WrongOrder{saved["claim_order"]=json!(true);world.order["lev"]=json!(1);}
        let run=execute(fixture(saved,7,None,NOW).await,world,fault).await;assert_eq!(result(&run).kind,Kind::Pending,"{fault:?}");assert_eq!(result(&run).done,0);let records=parsed(&run);assert_ne!(records.last().unwrap()["state"],"complete");
        if [Fault::NoBuff,Fault::WrongHire].contains(&fault){assert_eq!(records.len(),2);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["accepted"],true);}else{assert_eq!(records.len(),1);}
    }
}
#[tokio::test]
async fn interstellar_explicit_server_rejection_is_recorded_with_unchanged_state_and_never_retried_in_same_run(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::Reject).await;assert_eq!(result(&run).done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(result(&run).kind,Kind::Completed);
    let records=parsed(&run);assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["accepted"],false);assert_eq!(records[0]["known"]["facts"]["awards"],json!({}));
}
