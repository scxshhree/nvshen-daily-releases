//! Confirmed native goal never bypasses original final source/cancel checks.
use super::*;
thread_local!{static FINISH_HOOK:RefCell<Option<Box<dyn FnOnce()>>>=const{RefCell::new(None)};}
pub(super) fn point(point:&str){if point=="after-confirmed-goal"{if let Some(hook)=FINISH_HOOK.with(|slot|slot.borrow_mut().take()){hook();}}}
struct ResetGoal;
impl Drop for ResetGoal{fn drop(&mut self){FINISH_HOOK.with(|slot|{slot.borrow_mut().take();});}}

#[tokio::test]
async fn arena_goal_after_actual_commit_equal_byte_source_replacement_refuses_final_success_and_keeps_confirmed_prefix(){
    let _reset=ResetGoal;let fixture=fixture235(options235(1)).await;let path=fixture.source.join("task_params.json");
    FINISH_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(move||equal_replace(&path))));
    let run=run235(fixture,ArenaWorld235::new(1),ArenaFault235::None).await;let report=run.report.as_ref().unwrap();
    assert_eq!(report.settled,1);assert_eq!(report.wins,1);assert!(!report.goal_reached);assert!(report.stopped.is_some());
    assert_eq!(run.trace.draws.len(),1);let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(row["state"],"complete");assert_eq!(row["known"]["facts"]["result"],1);
}

#[tokio::test]
async fn arena_goal_after_actual_commit_caller_cancellation_refuses_final_success_without_replaying_confirmed_battle(){
    let _reset=ResetGoal;let mut fixture=fixture235(options235(1)).await;
    let actor=fixture.actor.take().unwrap();let mut peer=fixture.peer.take().unwrap();let mut world=ArenaWorld235::new(1);
    let cancel=CancellationToken::new();let at_finish=cancel.clone();
    FINISH_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(move||at_finish.cancel())));
    let queued=async{let result=fixture.authority.arena235(&cancel).await;fixture.authority.close().await;result};
    let(report,(),trace)=tokio::join!(queued,actor.run(),serve235(&mut peer,&mut world,ArenaFault235::None,&cancel,fixture.native_started,&fixture.source));
    let report=report.unwrap();assert_eq!(report.settled,1);assert_eq!(report.wins,1);assert!(!report.goal_reached);assert!(report.stopped.is_some());
    assert_eq!(trace.draws.len(),1);let rows=states235(&fixture.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(row["state"],"complete");assert_eq!(row["known"]["facts"]["result"],1);
}
