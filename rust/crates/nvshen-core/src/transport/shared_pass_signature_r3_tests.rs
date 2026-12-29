//! Real original four-family TCP and same SQLite signatures; definitions UNRUN.
use super::*;
fn confirmed_native_signature(probe:&shared25231::SignatureProbeR3){
 assert!(probe.entered);let native=probe.native_now.unwrap();let original=probe.original_now.unwrap();assert!(native>=original&&native<original+9);assert_eq!(probe.encoded_now,Some(u32::try_from(native).unwrap()));assert_eq!(probe.peer_times,vec![probe.encoded_now.unwrap()]);
}
#[tokio::test]
async fn pass_signature_r3_manual_four_uses_fresh_native_time_despite_legacy_wall_offset(){
 let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);shared25231::arm_signature_case_r3(1);
 let run=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;let probe=shared25231::finish_signature_case_r3();assert_eq!(run.result().kind,Kind::Completed,"{}",run.result().detail);assert_eq!(run.result().done,4);assert_eq!(run.writes(),[24953,29333,29622,25231]);confirmed_native_signature(&probe);assert!(probe.legacy_now.unwrap()<probe.original_now.unwrap());let rows=original.rows();assert_eq!(rows.len(),4);assert!(rows.iter().all(|row|!row.progress.pending()&&row.progress.native_close.is_some()));assert!(original.budget_rows().is_empty());
}
#[tokio::test]
async fn pass_signature_r3_external_wire_one_second_before_original_is_still_rejected(){
 let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);shared25231::arm_signature_case_r3(5);
 let run=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;let probe=shared25231::finish_signature_case_r3();assert!(probe.old_wire_rejected);assert_eq!(run.result().kind,Kind::Completed,"{}",run.result().detail);assert_eq!(run.result().done,4);confirmed_native_signature(&probe);assert_eq!(run.writes(),[24953,29333,29622,25231]);
}
async fn refuse_original_shared_signature(kind:u8){
 let mut row=options();row["meme_only"]=json!(false);let original=OriginalFixture::new(row);shared25231::arm_signature_case_r3(kind);
 let run=run(&original,Entry::Canonical,Plan::new(Profile::FourEarned)).await;let probe=shared25231::finish_signature_case_r3();assert!(probe.entered);assert_eq!(run.result().kind,Kind::Failed);assert_eq!(run.result().done,3);assert_eq!(run.writes(),[24953,29333,29622]);assert!(probe.peer_times.is_empty());let rows=original.rows();assert_eq!(rows.len(),4);assert_eq!(rows.iter().filter(|row|!row.progress.pending()).count(),3);assert!(rows.iter().find(|row|row.target.query==25219).unwrap().progress.pending());assert!(original.sentinel().exists());
}
#[tokio::test]
async fn pass_signature_r3_wrong_prepared_stage_or_body_never_encodes_shared_frame(){for kind in[2,3]{refuse_original_shared_signature(kind).await;}}
#[tokio::test]
async fn pass_signature_r3_foreign_nonce_keeps_last_attempt_unknown_without_shared_write(){refuse_original_shared_signature(4).await;}
#[tokio::test]
async fn pass_signature_r3_expired_native_guard_keeps_original_window_without_shared_write(){refuse_original_shared_signature(6).await;}
#[tokio::test]
async fn pass_signature_r3_without_real_flight_cannot_mint_signature_time(){
 let(session,mut actor,mut peer,_)=seeded().await;let body=actor.codec.encode(25231,&json!({"group_id":1,"id":1})).unwrap();assert!(actor.pass_shared_signing_time25231(25231,&body).is_err());assert_eq!(actor.pass_shared_signing_time25231(1199,&[]).unwrap(),None);session.disconnect();drop(actor);let mut byte=[0];assert_eq!(peer.read(&mut byte).await.unwrap(),0);
}
