//! Actual delegated cleanup read retains final CURRENT after send-fact assembly.
use super::*;
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
struct SendReset213;
impl Drop for SendReset213 {
    fn drop(&mut self) {let _=super::super::super::SEND_LIFE_HOOK.with(|hook|hook.borrow_mut().take());}
}

async fn changed_after_signature_boundary213(account:bool) {
    let _reset=Reset;
    let _send_reset=SendReset213;
    let mut fixture=Fixture::new().await;
    let path=if account {fixture.accounts.clone()}else{fixture.source.join("task_params.json")};
    let fired=Arc::new(AtomicBool::new(false));let selected=fired.clone();
    PREVIEW_HOOK.with(|preview| {
        assert!(preview.borrow().is_none());
        *preview.borrow_mut()=Some(Box::new(move || {
            // The next query is the actual delegated1199 recheck. Its original
            // full pre-signature boundary has completed when this hook runs.
            super::super::super::SEND_LIFE_HOOK.with(|hook| {
                assert!(hook.borrow().is_none());
                *hook.borrow_mut()=Some(Box::new(move || {
                    assert!(!selected.swap(true,Ordering::SeqCst));equal_replace(&path);
                }));
            });
        }));
    });
    let run=fixture.run(World::full(21),Fault::None).await;
    let _=super::super::super::SEND_LIFE_HOOK.with(|hook|hook.borrow_mut().take());
    assert!(fired.load(Ordering::SeqCst),"actual delegated send boundary must be reached");
    let error=run.result.as_ref().err().expect("final cleanup_sending full CURRENT must reject replacement");
    assert_eq!(error.cause,Cause::ScopeChanged);assert_eq!(error.outcome,Outcome::NotSent);
    assert_eq!(run.trace.commands.last(),Some(&11075),"no delegated query bytes may pass the replacement");
    assert!(!run.trace.commands.iter().any(|command|matches!(command,11076|23201)));
    assert!(run.cleanup.is_empty());assert!(run.draw.is_empty());
}
#[tokio::test]
async fn recruit213_actual_delegated_read_source_replacement_after_presignature_check_is_refused_before_bytes() {
    changed_after_signature_boundary213(false).await;
}
#[tokio::test]
async fn recruit213_actual_delegated_read_account_equal_byte_replacement_after_presignature_check_is_refused_before_bytes() {
    changed_after_signature_boundary213(true).await;
}
