//! Invocation-local memory cleanup only; Drop never observes or changes a receipt.
use super::*;

pub(super) struct SinkGuard230 {
    results:Option<Arc<Mutex<Vec<Arc<super::super::super::cleanup::CleanupPublication>>>>>,
    attempts:Option<Arc<Mutex<Vec<Attempt193>>>>,
}
fn take230<T>(sink:&Option<Arc<Mutex<Vec<T>>>>)->(Vec<T>,bool) {
    let Some(sink)=sink else {return (Vec::new(),false);};
    match sink.lock() {
        Ok(mut rows)=>(std::mem::take(&mut *rows),false),
        Err(poison)=>(std::mem::take(&mut *poison.into_inner()),true),
    }
}
impl SinkGuard230 {
    pub(super) fn original(call:&CallLife)->Self {
        Self {results:call.cleanup_results180.clone(),attempts:call.attempts193.clone()}
    }
    pub(super) fn take_results(&self)->(Vec<Arc<super::super::super::cleanup::CleanupPublication>>,bool) {
        take230(&self.results)
    }
    pub(super) fn take_attempts(&self)->(Vec<Attempt193>,bool) {take230(&self.attempts)}
}
impl Drop for SinkGuard230 {
    fn drop(&mut self) {
        // Never drop a retained owner's CallLife while either sink lock is held.
        let (results,_)=self.take_results();
        let (attempts,_)=self.take_attempts();
        drop(attempts);
        drop(results);
    }
}
