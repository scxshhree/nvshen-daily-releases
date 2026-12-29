//! Original shared-time expiry at the actual queued nonconsuming skip boundary.
use super::*;
use std::{cell::RefCell,sync::{Arc,atomic::{AtomicBool,Ordering}}};

enum Boundary201 {Deadline(crate::run_scope::Constraints),NativeControlAge}
struct Hook201 {boundary:Boundary201,fired:Arc<AtomicBool>}
thread_local! {
    static SKIP201:RefCell<Option<Hook201>>=const {RefCell::new(None)};
}
struct Reset201;
impl Drop for Reset201 {
    fn drop(&mut self) {SKIP201.with(|slot|{slot.borrow_mut().take();});}
}
pub(crate) fn before_skip201(actor:&mut Actor,before:&RecruitBefore) {
    let Some(hook)=SKIP201.with(|slot|slot.borrow_mut().take()) else {return;};
    assert!(!hook.fired.swap(true,Ordering::SeqCst));
    let sequence=actor.sequence;let cursor=actor.recruit_reads.cursor;
    let input=actor.recruit_reads.origin.input.load(Ordering::SeqCst);
    let version=actor.recruit_reads.origin.version.load(Ordering::SeqCst);
    assert!(actor.buffer.is_empty());
    // Both paths change only actual shared time; no packet is invented,
    // no clock/role is replaced, and no planner transition is called here.
    match hook.boundary {
        Boundary201::Deadline(mut original)=>original.bound_deadline(Instant::now()),
        Boundary201::NativeControlAge=>{
            let sampled=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
            let target=sampled+Duration::from_secs(9)+Duration::from_millis(2);
            while Instant::now()<target {
                std::thread::sleep(target.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)));
            }
            let age=Instant::now().duration_since(sampled);
            assert!(age>=Duration::from_secs(9));assert!(age<Duration::from_secs(10));
            assert!(!actor.native_clock.as_ref().unwrap().recent_for(crate::run_scope::NativeClockUse::MutationPreparation));
        },
    }
    assert_eq!(actor.sequence,sequence);assert_eq!(actor.recruit_reads.cursor,cursor);
    assert_eq!(actor.recruit_reads.origin.input.load(Ordering::SeqCst),input);
    assert_eq!(actor.recruit_reads.origin.version.load(Ordering::SeqCst),version);
    assert!(actor.buffer.is_empty());
    before.check_collection_age(Instant::now()).expect("original15second protection ages must still be live");
    assert_eq!(before.0.cursor,sequence);assert_eq!(before.0.input,input);assert_eq!(before.0.version,version);
}

async fn expired201(control_age:bool) {
    let _reset=Reset201;
    let mut fixture=fixture180(json!({"high_times":1,"normal_times":1,"friend_times":0}),Purpose::Manual).await;
    let boundary=if control_age {Boundary201::NativeControlAge}
        else {Boundary201::Deadline(fixture.authority.constraints().clone())};
    let fired=Arc::new(AtomicBool::new(false));
    SKIP201.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some(Hook201 {boundary,fired:fired.clone()});});
    let mut world=World180::new(0,2,0);world.high_unlocked=false;
    let run=run180(&mut fixture,world,Fault180::None).await;
    assert!(fired.load(Ordering::SeqCst),"actual queued unavailable skip boundary was not reached");
    assert!(run.report.must_stop());assert_eq!(run.report.confirmed_count(),0);
    let evidence=run.report.evidence();assert_eq!(evidence["configuredCursor"],0);
    assert_eq!(evidence["skippedUnavailable"],0);assert_eq!(evidence["settledDraws"],0);
    assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    assert!(!run.trace.iter().any(|request|matches!(request.command,11075|11076|23201)));
    assert!(run.trace.iter().any(|request|request.command==1199),"native acquisition must actually run");
}
#[tokio::test]
async fn recruit201_actual_same_constraints_deadline_tightened_at_final_skip_refuses_cursor_advance_without_input() {
    expired201(false).await;
}
#[tokio::test]
async fn recruit201_actual_original_native_control_nine_second_expiry_at_final_skip_refuses_without_input() {
    expired201(true).await;
}
