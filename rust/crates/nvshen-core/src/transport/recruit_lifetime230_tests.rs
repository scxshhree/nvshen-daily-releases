//! Actual native cleanup/draw/journal lifecycle fixtures, authored UNRUN.
use super::*;
use crate::transport::recruit_native_read::{attempt193::{Attempt193,NativeOwner193},cleanup::CleanupPublication};
use std::{cell::RefCell,sync::{Arc,Mutex,Weak}};
use tokio::sync::Notify;

#[derive(Clone,Copy,PartialEq,Eq)]
enum Mode230 {PoisonResult,DropReply,DropActor,Cancel}
struct Observed230 {
    results:Weak<Mutex<Vec<Arc<CleanupPublication>>>>,
    attempts:Weak<Mutex<Vec<Attempt193>>>,
    publications:Vec<Weak<CleanupPublication>>,
    owners:Vec<Box<dyn Fn()->usize>>,
}
struct Plan230 {mode:Mode230,wire:Arc<Notify>,draws:u32,observed:Option<Observed230>,poisoned:bool}
thread_local! {static PLAN230:RefCell<Option<Plan230>>=const {RefCell::new(None)};}
struct Reset230;
impl Drop for Reset230 {fn drop(&mut self) {PLAN230.with(|slot|{slot.borrow_mut().take();});}}
fn install230(mode:Mode230)->(Reset230,Arc<Notify>) {
    let wire=Arc::new(Notify::new());PLAN230.with(|slot|assert!(slot.borrow_mut().replace(Plan230 {
        mode,wire:wire.clone(),draws:0,observed:None,poisoned:false}).is_none()));(Reset230,wire)
}
fn capture230(call:&CallLife)->Observed230 {
    let results=call.cleanup_results180.as_ref().expect("actual configured result sink");
    let attempts=call.attempts193.as_ref().expect("actual configured attempt sink");
    let publications=match results.lock() {Ok(rows)=>rows.iter().map(Arc::downgrade).collect(),
        Err(poison)=>poison.into_inner().iter().map(Arc::downgrade).collect()};
    let rows=match attempts.lock() {Ok(rows)=>rows,Err(poison)=>poison.into_inner()};
    let owners=rows.iter().map(|attempt|match attempt.native() {
        NativeOwner193::Draw(owner)=>Box::new(owner.test_owner_probe230()) as Box<dyn Fn()->usize>,
        NativeOwner193::Cleanup(owner)=>Box::new(owner.test_owner_probe230()) as Box<dyn Fn()->usize>,
    }).collect();
    Observed230 {results:Arc::downgrade(results),attempts:Arc::downgrade(attempts),publications,owners}
}
pub(crate) fn after_attempt_retained230(call:&CallLife) {
    PLAN230.with(|slot| {
        if let Some(plan)=slot.borrow_mut().as_mut() {
            let captured=capture230(call);
            if plan.mode==Mode230::DropActor&&!captured.publications.is_empty()&&!plan.poisoned {
                poison230(call);plan.poisoned=true;
            }
            plan.observed=Some(captured);
        }
    });
}
fn poison230(call:&CallLife) {
    let sink=call.cleanup_results180.as_ref().unwrap();
    assert_eq!(sink.lock().unwrap().len(),1,"native completed cleanup must really be retained");
    let outcome=std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _original_guard=sink.lock().unwrap();panic!("synthetic native cleanup sink poison230");
    }));
    assert!(outcome.is_err());assert!(sink.is_poisoned());
}
pub(crate) fn before_sink_drain230(call:&CallLife) {
    PLAN230.with(|slot| {
        let mut slot=slot.borrow_mut();let Some(plan)=slot.as_mut() else {return;};
        plan.observed=Some(capture230(call));
        if plan.mode==Mode230::PoisonResult {
            assert!(!plan.poisoned);poison230(call);plan.poisoned=true;
        }
    });
}
fn lock230(path:&Path)->std::fs::File {
    std::fs::OpenOptions::new().read(true).write(true).open(path.join("unattended.lock")).unwrap()
}
pub(crate) fn after_actual_draw230(journal:&Path)->bool {
    PLAN230.with(|slot| {
        let mut slot=slot.borrow_mut();let Some(plan)=slot.as_mut() else {return false;};
        plan.draws+=1;assert_eq!(plan.draws,1,"lifecycle case must never issue a second intended draw");
        let rows=draw_rows(journal);assert_eq!(rows.len(),1);assert_eq!(rows[0].state,"wire_entered");
        assert!(rows[0].wire.is_some()&&rows[0].handoff.is_some()&&rows[0].terminal.is_none()&&rows[0].ack.is_none());
        let db=Connection::open_with_flags(journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let completed:u32=db.query_row("SELECT COUNT(*) FROM recruit_cleanup_attempts_v1 WHERE state='complete' AND terminal_json IS NOT NULL",[],|row|row.get(0)).unwrap();
        assert_eq!(completed,1,"cleanup publication was durably completed before the real draw bytes");drop(db);
        let held=lock230(journal.parent().unwrap());
        assert!(fs2::FileExt::try_lock_exclusive(&held).is_err(),"actual original legacy guard must still be held");
        if plan.mode==Mode230::PoisonResult {false}else {plan.wire.notify_one();true}
    })
}
fn assert_released230(source:&Path) {
    PLAN230.with(|slot| {
        let slot=slot.borrow();let plan=slot.as_ref().unwrap();assert_eq!(plan.draws,1);
        let observed=plan.observed.as_ref().expect("real retained native owners were captured");
        assert_eq!(observed.publications.len(),1);assert_eq!(observed.owners.len(),2);
        assert!(observed.publications.iter().all(|weak|weak.strong_count()==0),"native publication cycle remains");
        assert!(observed.owners.iter().all(|count|count()==0),"native original owner still strongly held");
        assert_eq!(observed.results.strong_count(),0,"original result sink leaked");
        assert_eq!(observed.attempts.strong_count(),0,"original attempt sink leaked");
    });
    let released=lock230(source);fs2::FileExt::try_lock_exclusive(&released)
        .expect("original native legacy source ownership must really release after result/Actor drop");
    fs2::FileExt::unlock(&released).unwrap();
}
fn pending_rows230(path:&Path)->(String,String,String,String) {
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let cleanup:(String,String)=db.query_row("SELECT id,state FROM recruit_cleanup_attempts_v1",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    let draw:(String,String)=db.query_row("SELECT id,state FROM recruit_draw_attempts_v1 WHERE terminal_json IS NULL",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(cleanup.1,"complete");assert_eq!(draw.1,"wire_entered");(cleanup.0,cleanup.1,draw.0,draw.1)
}
fn full_world230()->World180 {
    let mut world=World180::new(1,2,0);world.capacity=21;world.roster=(1..=21).collect();world
}

#[tokio::test]
async fn recruit230_actual_poisoned_completed_cleanup_sink_retains_native_facts_reports_failure_and_releases_owners() {
    let (_reset,_)=install230(Mode230::PoisonResult);
    let mut fixture=fixture180(json!({"high_times":1,"normal_times":0}),Purpose::Manual).await;
    let run=run180(&mut fixture,full_world230(),Fault180::None).await;
    assert_eq!(run.report.end(),InvocationEnd180::Failed);assert!(run.report.must_stop());assert!(!run.report.completed());
    assert_eq!(run.report.confirmed_count(),1);assert_eq!(run.report.evidence()["cleanupRemoved"],1);
    assert_eq!(run.report.evidence()["cleanupSinkPoisoned"],true);assert!(!run.report.pending());
    assert_eq!(run.rows.len(),1);assert_eq!(run.rows[0].state,"complete");
    let cleanup=&run.report.evidence()["cleanupNativeResults"][0];assert_eq!(cleanup["phase"],"complete");
    assert_eq!(cleanup["facts"]["gross"]["releasedSlots"],1);
    assert_eq!(cleanup["facts"]["gross"]["removedOwnedIds"].as_array().unwrap().len(),1);
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let original=crate::economic::Journal::for_role(&fixture.journal(),&identity,7,"ns_300").unwrap();
    assert!(original.recruit_pending().unwrap().is_empty(),"strict actual stored native proofs remain valid after poison");
    let held=lock230(&fixture.source);assert!(fs2::FileExt::try_lock_exclusive(&held).is_err());drop(held);
    PLAN230.with(|slot|assert!(slot.borrow().as_ref().unwrap().poisoned));
    drop(run);assert_released230(&fixture.source);
}

async fn abandoned230(mode:Mode230) {
    let (_reset,wire)=install230(mode);
    let mut fixture=fixture180(json!({"high_times":2,"normal_times":0}),Purpose::Manual).await;
    let actor=fixture.actor.take().unwrap();let mut peer=fixture.peer.take().unwrap();let cancel=CancellationToken::new();
    let journal=fixture.journal();let mut world=full_world230();
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,fixture.native_started,&fixture.source,&fixture.settings,&journal);
    let queued=async {
        let mut operation=Box::pin(fixture.authority.recruit180_configured(None,&cancel));
        if mode==Mode230::DropReply {
            tokio::select! {biased;
                result=&mut operation=>panic!("original configured invocation returned before pending wire: {:?}",result.err()),
                _=wire.notified()=>{},
            }
            drop(operation);
            fixture.authority.close().await;
        } else if mode==Mode230::Cancel {
            tokio::select! {biased;
                result=&mut operation=>panic!("configured cancellation completed before native pending wire: {:?}",result.err()),
                _=wire.notified()=>{},
            }
            cancel.cancel();let report=operation.await.unwrap();
            assert!(report.pending()&&report.must_stop());assert_eq!(report.confirmed_count(),0);
            assert_eq!(report.evidence()["cleanupRemoved"],1);drop(report);fixture.authority.close().await;
        } else {
            let error=match operation.await {Err(error)=>error,Ok(_)=>panic!("hard-dropped actual Actor lost no reply")};
            assert_eq!(error.outcome,Outcome::UnknownWrite);fixture.authority.close().await;
        }
    };
    let actor_work=async {
        if mode==Mode230::DropActor {
            let mut actual=Box::pin(actor.run());
            tokio::select! {biased;
                _=&mut actual=>panic!("Actor returned before explicit hard drop boundary"),
                _=wire.notified()=>{},
            }
            // This drops the WHOLE real Actor future during the pending native
            // request. Its normal configured function drain is never reached.
            drop(actual);
        } else {actor.run().await;}
    };
    let ((),(),trace)=tokio::join!(queued,actor_work,server);
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),1);
    assert_eq!(trace.iter().filter(|request|request.command==11076).count(),1);
    let pending=pending_rows230(&journal);let bytes=std::fs::read(&journal).unwrap();
    if mode==Mode230::DropActor {PLAN230.with(|slot|assert!(slot.borrow().as_ref().unwrap().poisoned));}
    assert_released230(&fixture.source);
    // Fresh original selection must observe the SAME durable pending row and
    // stop without another delete/draw. No row is restored or relabelled.
    let mut restart=fixture.restart(Purpose::Manual).await;
    let again=run180(&mut restart,World180::new(1,2,0),Fault180::None).await;
    assert!(again.report.pending()&&again.report.must_stop());assert!(again.trace.is_empty());
    assert_eq!(pending_rows230(&journal),pending);assert_eq!(std::fs::read(&journal).unwrap(),bytes);
}
#[tokio::test]
async fn recruit230_actual_outer_session_reply_drop_after_completed_cleanup_keeps_pending_and_releases_native_cycles() {
    abandoned230(Mode230::DropReply).await;
}
#[tokio::test]
async fn recruit230_actual_hard_actor_future_drop_during_pending_draw_drains_both_native_sinks_without_reconcile_or_replay() {
    abandoned230(Mode230::DropActor).await;
}
#[tokio::test]
async fn recruit230_actual_cancellation_after_completed_cleanup_retains_original_pending_and_releases_native_sinks() {
    abandoned230(Mode230::Cancel).await;
}
