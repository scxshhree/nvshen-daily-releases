//! Additional typed operations of the one original arena Actor.
use super::*;
use crate::arena235_domain::completion::ControlKind;
use std::collections::BTreeSet;

struct OriginalControl {invocation:Arc<Invocation235>,attempt:uuid::Uuid,kind:ControlKind,bought:u32,
    seen:BTreeSet<(u32,String)>,before:domain::Before,packets:Vec<Packet>,reads:Vec<Value>,
    collected_at:Instant,wire:AtomicU8,policy:Option<crate::spending::Policy>}
#[derive(Clone)]
pub(crate) struct ControlOwner(Arc<OriginalControl>);
impl ControlOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(super) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)!=0 {return Err("Arena control may already have reached the wire".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn kind(&self)->ControlKind {self.0.kind}
    pub(crate) fn bought(&self)->u32 {self.0.bought}
    pub(crate) fn seen(&self)->&BTreeSet<(u32,String)> {&self.0.seen}
    pub(crate) fn role(&self)->&crate::login::gateway::Role {self.0.invocation.admission.role()}
    pub(crate) fn account(&self)->&str {self.0.invocation.admission.account()}
    pub(crate) fn channel(&self)->&str {self.0.invocation.admission.channel()}
    pub(crate) fn identity(&self)->Result<String,String> {self.0.invocation.admission.identity()}
    pub(crate) fn source(&self)->Result<Value,String> {self.0.invocation.admission.evidence()}
    pub(crate) fn path(&self)->&Path {self.0.invocation.journal.path()}
    pub(crate) fn day(&self)->Result<i64,String> {self.0.invocation.admission.day().map_err(|error|error.to_string())}
    pub(crate) fn options(&self)->&Value {self.0.invocation.admission.options()}
    pub(crate) fn effective_options(&self)->&Value {self.0.invocation.admission.execution_goals().effective()}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[Value] {&self.0.reads}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn balance(&self)->Result<u64,String> {self.0.before.wallet_gold()}
    pub(crate) fn wire_state(&self)->u8 {self.0.wire.load(Ordering::SeqCst)}
    pub(crate) fn enter_wire(&self)->Result<(),Cause> {
        self.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).map(|_|()).map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn mark_written(&self)->Result<(),Cause> {
        self.0.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).map(|_|()).map_err(|_|Cause::ScopeChanged)
    }
}
impl Actor {
    pub(super) fn arena_control_final(&mut self,owner:&ControlOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        self.arena235_check(true,false,true)?;
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.control_owner.as_ref().is_none_or(|original|!Arc::ptr_eq(&original.0,&owner.0))
            ||!state.invocation.admission.same(&owner.0.invocation.admission)||self.sequence!=owner.0.before.cursor()
            ||!self.buffer.is_empty()||owner.0.collected_at.elapsed()>=Duration::from_secs(15)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged);}
        if let Some(query)=&state.query {
            if query.command!=owner.kind().command()||query.floor!=self.sequence
                ||query.body!=self.codec.encode(owner.kind().command(),&owner.kind().values()).map_err(|_|Cause::InvalidPacket)?
                ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}
        }
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    #[inline(never)]
    pub(super) fn arena_control<'a>(&'a mut self,invocation:&'a Arc<Invocation235>,journal:&'a Journal,kind:ControlKind,bought:u32,
        seen:&'a BTreeSet<(u32,String)>,before:domain::Before,packets:Vec<Packet>,reads:Vec<Value>,collected_at:Instant)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=Result<Value,Cause>>+Send+'a>> {
        Box::pin(self.arena_control_inner(invocation,journal,kind,bought,seen,before,packets,reads,collected_at))
    }
    async fn arena_control_inner(&mut self,invocation:&Arc<Invocation235>,journal:&Journal,kind:ControlKind,bought:u32,
        seen:&BTreeSet<(u32,String)>,before:domain::Before,packets:Vec<Packet>,reads:Vec<Value>,collected_at:Instant)
        ->Result<Value,Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("phase.control");
        before.control_allowed(kind,invocation.admission.execution_goals().effective(),bought).map_err(|_|Cause::ScopeChanged)?;
        if kind==ControlKind::Refresh&&!before.exhausted(seen) {return Err(Cause::ScopeChanged);}
        let policy=if kind==ControlKind::Buy {Some(invocation.admission.purchase_policy().map_err(|_|Cause::ScopeChanged)?)}else{None};
        let owner=ControlOwner(Arc::new(OriginalControl {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),kind,bought,
            seen:seen.clone(),before,packets,reads,collected_at,wire:AtomicU8::new(0),policy}));
        self.arena235.as_mut().ok_or(Cause::ScopeChanged)?.control_owner=Some(owner.clone());
        let permit=journal.reserve_arena_control(&owner,||self.arena_control_final(&owner,false).map_err(|error|error.to_string()))
            .map_err(|_|Cause::ScopeChanged)?;
        let permit=Arc::new(Mutex::new(permit));
        self.arena235.as_mut().ok_or(Cause::ScopeChanged)?.control_permit=Some(permit.clone());
        permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.arena_control_final(&owner,false).map_err(|error|error.to_string()))
            .map_err(|_|Cause::ScopeChanged)?;
        let accepted=self.arena235_query(kind.command(),kind.values()).await?;
        if accepted.len()!=1||accepted[0].data.as_ref().and_then(|value|value["code"].as_u64())!=Some(1) {return Err(Cause::ScopeChanged);}
        let (after,after_packets,after_reads,after_at)=self.arena235_before().await?;
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        let history=state.frames.iter().filter(|packet|packet.sequence>owner.0.before.cursor()).cloned().collect::<Vec<_>>();
        let facts=domain::completion::settle_control(&self.codec,&owner.0.before,kind,owner.effective_options(),bought,&history,&after)
            .map_err(|_|Cause::ScopeChanged)?;
        let cursor=self.sequence;
        permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,facts.clone(),|| {
            self.arena235_check(false,false,true).map_err(|error|error.to_string())?;
            if self.sequence!=cursor||after_at.elapsed()>=Duration::from_secs(15) {return Err("Arena control postread changed or expired".into());}
            invocation.current()
        }).map_err(|_|Cause::ScopeChanged)?;
        let state=self.arena235.as_mut().ok_or(Cause::ScopeChanged)?;
        state.control_owner=None;state.control_permit=None;Ok(facts)
    }
    pub(super) async fn arena_refresh_wait(&mut self,invocation:&Arc<Invocation235>,before:&domain::Before)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("phase.refresh-wait");
        let seconds=before.refresh_at().map_err(|_|Cause::InvalidPacket)?.saturating_sub(i64::from(before.server_now()));
        if seconds>20 {return Err(Cause::ScopeChanged);}
        let end=(Instant::now()+Duration::from_secs(seconds.max(0) as u64)).min(invocation.admission.deadline()?);
        while Instant::now()<end {
            self.arena235_check(false,false,true)?;
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.observation(self.session_nonce)?
                .original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh {self.arena235_query(1199,json!({})).await?;continue;}
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(refresh))=>{},
            }
        }
        invocation.current().map_err(|_|Cause::ScopeChanged)
    }
}
