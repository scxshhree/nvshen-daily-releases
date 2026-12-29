//! Child of original117 real queued fixture, additive only and UNRUN.
use super::*;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Mode {FreshDelayed,MissingRefresh,Regressed,ForeignRole,DayChanged,CancelRefresh,
    SuspendPartialCancel,WalletUpdates}
struct Plan {mode:Mode,cancel:Option<CancellationToken>,sample:Option<std::time::Instant>,
    at_control_ms:Option<u128>,at_refresh_ms:Option<u128>,refreshes:u32,partial_bytes:usize}
thread_local! {static PLAN:std::cell::RefCell<Option<Plan>>=const {std::cell::RefCell::new(None)};}
struct PlanGuard;
impl Drop for PlanGuard {fn drop(&mut self){let _=PLAN.with(|slot|slot.borrow_mut().take());}}
fn install(mode:Mode)->PlanGuard {PLAN.with(|slot|*slot.borrow_mut()=Some(Plan {mode,cancel:None,sample:None,
    at_control_ms:None,at_refresh_ms:None,refreshes:0,partial_bytes:0}));PlanGuard}
pub(super) fn bind_cancel(cancel:&CancellationToken) {
    PLAN.with(|slot|if let Some(plan)=slot.borrow_mut().as_mut(){plan.cancel=Some(cancel.clone());});
}
pub(in crate::transport::recruit_native_read::cleanup) fn before_query(owner:&CleanupOwner,command:u16) {
    if command!=11076 {return;}
    let mode=PLAN.with(|slot|slot.borrow().as_ref().map(|plan|plan.mode));
    if !matches!(mode,Some(Mode::FreshDelayed|Mode::MissingRefresh|Mode::Regressed|Mode::ForeignRole|Mode::DayChanged|Mode::CancelRefresh)) {
        return;
    }
    let sample=owner.original_before().0.frames.iter().rev().find(|frame|frame.packet.command==1199).unwrap().original_at;
    // Age the SAME retained1199 sample to5100ms. Preparation may already have
    // consumed part of this interval; no production timestamp or query timer moves.
    let minimum=Duration::from_millis(5100);
    while sample.elapsed()<minimum {
        std::thread::sleep(minimum.saturating_sub(sample.elapsed()));
    }
    PLAN.with(|slot|{let mut slot=slot.borrow_mut();let plan=slot.as_mut().unwrap();plan.sample=Some(sample);
        plan.at_control_ms=Some(sample.elapsed().as_millis());assert!(plan.at_control_ms.unwrap()>=5100);assert!(plan.at_control_ms.unwrap()<9000);});
}
pub(in crate::transport::recruit_native_read::cleanup) fn timing_enabled145()->bool {
    PLAN.with(|slot|slot.borrow().as_ref().is_some_and(|plan|matches!(plan.mode,
        Mode::FreshDelayed|Mode::MissingRefresh|Mode::Regressed|Mode::ForeignRole|Mode::DayChanged|Mode::CancelRefresh)))
}
pub(super) async fn delayed_delete_reply(_cancel:&CancellationToken) {
    let delayed=PLAN.with(|slot|slot.borrow().as_ref().is_some_and(|plan|matches!(plan.mode,
        Mode::FreshDelayed|Mode::MissingRefresh|Mode::Regressed|Mode::ForeignRole|Mode::DayChanged|Mode::CancelRefresh)));
    if delayed {
        let began=Instant::now();
        PLAN.with(|slot|eprintln!("[cleanup145-peer-time] phase=delay-begin retained_clock_age_ms={:?}",
            slot.borrow().as_ref().and_then(|plan|plan.sample).map(|at|at.elapsed().as_millis())));
        // Retain a real delayed result and >10s original sample age while
        // leaving the original six-second request its full quiet tail.
        tokio::time::sleep(Duration::from_millis(5000)).await;
        PLAN.with(|slot|eprintln!("[cleanup145-peer-time] phase=delay-end delay_elapsed_ms={} retained_clock_age_ms={:?}",
            began.elapsed().as_millis(),slot.borrow().as_ref().and_then(|plan|plan.sample).map(|at|at.elapsed().as_millis())));
    }
}
pub(in crate::transport::recruit_native_read::cleanup) async fn pause_socket(command:u16,stream:&mut TcpStream,bytes:&[u8],diagnostic:&crate::transport::CloseState)->Result<(),Failure> {
    let cancel=PLAN.with(|slot|slot.borrow().as_ref().filter(|plan|plan.mode==Mode::SuspendPartialCancel)
        .and_then(|plan|plan.cancel.clone()));
    let Some(cancel)=cancel.filter(|_|command==11076) else{return Ok(());};
    let first=u32::from_be_bytes(bytes.get(..4).unwrap().try_into().unwrap()) as usize;
    let offset=first.checked_add(4).unwrap();
    assert_eq!(u16::from_be_bytes(bytes.get(4..6).unwrap().try_into().unwrap()),1197);
    assert_eq!(u16::from_be_bytes(bytes.get(offset+4..offset+6).unwrap().try_into().unwrap()),11076);
    let prefix=offset+7;assert!(prefix<bytes.len());
    // Actual signed native prefix enters the socket, then the SAME send future
    // remains suspended until its actual cancellation branch drops it.
    diagnostic.actchain_wire_entry(command);
    stream.write_all(&bytes[..prefix]).await.map_err(|error|Failure::io(WireOperation::Write,&error,0))?;
    PLAN.with(|slot|slot.borrow_mut().as_mut().unwrap().partial_bytes=prefix);
    cancel.cancel();std::future::pending::<()>().await;Ok(())
}
pub(super) fn native_response(request:&Request,world:&mut World,fault:Fault,started:Instant,
    cancel:&CancellationToken)->Option<Vec<u8>> {
    let mode=PLAN.with(|slot|slot.borrow().as_ref().map(|plan|plan.mode))?;
    if mode==Mode::WalletUpdates && request.command==10300 && !world.deleted {
        let mut bytes=world.response(request,fault,started);
        let old=world.wallet["gold"].as_u64().unwrap();world.wallet["gold"]=json!(old-50);
        bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":old-50}]})));return Some(bytes);
    }
    if world.deleted&&!world.drawn&&request.command==1199 {
        PLAN.with(|slot|{let mut slot=slot.borrow_mut();let plan=slot.as_mut().unwrap();plan.refreshes+=1;
            if plan.refreshes==1 {plan.at_refresh_ms=plan.sample.map(|sample|sample.elapsed().as_millis());
                if plan.sample.is_some(){assert!(plan.at_refresh_ms.unwrap()>=10000);}}});
        return match mode {
            Mode::MissingRefresh=>Some(vec![]),Mode::Regressed=>Some(frame(1199,json!({"time":NOW-1}))),
            Mode::DayChanged=>Some(frame(1199,json!({"time":NOW+86400}))),
            Mode::CancelRefresh=>{cancel.cancel();Some(frame(1199,json!({"time":NOW+started.elapsed().as_secs() as u32})))},
            _=>None,
        };
    }
    if world.deleted&&!world.drawn&&request.command==10300&&mode==Mode::ForeignRole {
        let mut bytes=frame(10301,json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80}));
        bytes.extend(frame(10302,world.wallet.clone()));return Some(bytes);
    }
    None
}
fn journal(fixture:&Fixture)->Journal {let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    Journal::for_role(&fixture.journal(),&identity,7,"ns_300").unwrap()}

#[tokio::test]
async fn cleanup145_actual_delayed_valid_delete_result_refreshes_fixed1199_after_observation_sample_expires() {
    let _plan=install(Mode::FreshDelayed);let mut fixture=Fixture::new().await;
    let run=fixture.run(World::full(21),Fault::None).await;
    let report=run.result.as_ref().unwrap();assert!(report.settled,"{}",report.detail);assert!(report.cleanup_mutated);
    assert_eq!(run.cleanup[0].state,"complete");assert_eq!(run.draw[0].state,"complete");
    PLAN.with(|slot|{let slot=slot.borrow();let plan=slot.as_ref().unwrap();
        assert!(plan.at_control_ms.unwrap()>=5100);
        assert!(plan.at_control_ms.unwrap()<9000);assert!(plan.at_refresh_ms.unwrap()>=10000);assert!(plan.refreshes>=1);});
    let delete=run.trace.commands.iter().position(|command|*command==11076).unwrap();
    assert_eq!(run.trace.commands.get(delete+1),Some(&1199));
    assert_eq!(run.trace.commands.iter().filter(|command|**command==11076).count(),1);
}
#[tokio::test]
async fn cleanup145_actual_fixed_refresh_missing_regressed_foreign_day_and_cancel_keep_same_delete_pending() {
    for mode in [Mode::MissingRefresh,Mode::Regressed,Mode::ForeignRole,Mode::DayChanged,Mode::CancelRefresh] {
        let _plan=install(mode);let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::None).await;
        run.pending();assert!(run.cleanup[0].ack.is_some());assert!(run.cleanup[0].known.is_none());
        assert!(!run.trace.commands.contains(&23201));
        let id=run.cleanup[0].id.clone();let mut restarted=fixture.restart().await;
        let retry=restarted.run(World::full(21),Fault::None).await;
        assert_eq!(retry.cleanup[0].id,id);assert!(!retry.trace.commands.iter().any(|command|matches!(command,11075|11076|23201)));
    }
}
#[tokio::test]
async fn cleanup145_actual_cancel_during_suspended_partial_socket_send_reports_mutation_and_same_pending_restart() {
    let _plan=install(Mode::SuspendPartialCancel);let mut fixture=Fixture::new().await;
    let run=fixture.run(World::full(21),Fault::Partial).await;run.pending();
    assert!(matches!(&run.result,Err(Error {cause:Cause::Cancelled,outcome:Outcome::UnknownWrite})));
    assert_eq!(run.cleanup[0].state,"wire_entered");assert!(run.cleanup[0].ack.is_none());
    PLAN.with(|slot|assert!(slot.borrow().as_ref().unwrap().partial_bytes>0));
    let id=run.cleanup[0].id.clone();let mut restarted=fixture.restart().await;
    let retry=restarted.run(World::full(21),Fault::None).await;
    assert_eq!(retry.cleanup[0].id,id);assert!(retry.cleanup[0].terminal.is_none());
    assert!(!retry.trace.commands.iter().any(|command|matches!(command,11075|11076|23201)));
}
#[tokio::test]
async fn cleanup145_actual_postcleanup_slot_failure_retains_prior_mutation_without_inventing_draw_pending() {
    CREDIT_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(|credit,admission,before|{
        let _used=credit.clone().consume(admission,before).unwrap();
    })));
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::None).await;
    assert_eq!(run.cleanup[0].state,"complete");assert!(run.cleanup[0].terminal.is_some());assert!(run.draw.is_empty());
    assert!(matches!(&run.result,Err(Error {outcome:Outcome::UnknownWrite,..})));
    assert!(!run.trace.commands.contains(&23201));assert!(journal(&fixture).recruit_pending().unwrap().is_empty());
}
#[tokio::test]
async fn cleanup145_actual_positive_native10305_projection_remains_complete_and_old_journal_accepts() {
    let _plan=install(Mode::WalletUpdates);let mut fixture=Fixture::new().await;
    let run=fixture.run(World::full(21),Fault::None).await;
    assert_eq!(run.cleanup[0].state,"complete");assert_eq!(run.draw[0].state,"complete");
    let before:Value=serde_json::from_str(&run.cleanup[0].before).unwrap();
    let read=&before["original_before"]["rechecked"];
    assert!(read["walletUpdates"].as_array().unwrap().iter().any(|packet|packet["command"]==10305));
    assert!(journal(&fixture).pending().unwrap().is_empty());
}
#[tokio::test]
async fn cleanup145_actual_coherently_resealed_omitted10305_projection_is_rejected_by_old_journal_and_gate() {
    let _plan=install(Mode::WalletUpdates);let mut fixture=Fixture::new().await;
    let run=fixture.run(World::full(21),Fault::MissingAck).await;run.pending();
    let proof=crate::economic::recruit::coherent_omit_cleanup_wallet_update145(&fixture.journal()).unwrap();
    assert_eq!(proof["stillInFrames"],true);assert_eq!(proof["coherentlyResealed"],true);
    let changed=fs::read(fixture.journal()).unwrap();
    assert!(matches!(journal(&fixture).pending(),Err(crate::economic::Error::Storage)));
    let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;
    policy.categories.insert("other".into(),1000);
    let gate=crate::spending::Gate::new(&fixture.journal(),"recruit71","gjx",7,"ns_300",policy).unwrap();
    assert!(matches!(gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()),Err(crate::spending::Error::Storage)));
    assert_eq!(fs::read(fixture.journal()).unwrap(),changed);
}
