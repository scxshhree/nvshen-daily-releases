//! One sealed original story_sweep invocation on the existing Actor/socket.
use super::*;
use crate::{story_sweep as domain,economic::{Journal,story_sweep::SweepPermit},
    login::service::story_sweep::SweepAdmission,settings::story_sweep::{DeferredJournal,LegacyStoryReceipt},
    legacy_admission::story_sweep::StoryGuard};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type SweepHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<SweepHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&SweepOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {admission:SweepAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournal,legacy:Option<StoryGuard>,receipt:Option<Arc<LegacyStoryReceipt>>}
impl Invocation {
    fn original(&self)->Result<(),String> {
        self.admission.original()?;self.journal.original()?;
        if let Some(legacy)=&self.legacy {legacy.original(&self.admission.identity()?)?;}if let Some(receipt)=&self.receipt {receipt.original()?;}Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original story caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        if let Some(legacy)=&self.legacy {legacy.current(&self.admission.identity()?)?;}if let Some(receipt)=&self.receipt {receipt.current()?;}Ok(())
    }
}
struct OriginalSweep {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct SweepOwner(Arc<OriginalSweep>);
impl SweepOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)!=0 {return Err("Story sweep wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&SweepAdmission {&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
    pub(crate) fn legacy_evidence(&self)->Result<Value,String> {self.0.invocation.receipt.as_ref().ok_or("Original story receipt missing")?.evidence()}

}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct SweepState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<SweepOwner>,permit:Option<Arc<Mutex<SweepPermit>>>}
impl SweepState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192{return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102){return Err(Cause::ScopeChanged);}
            let entered=self.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2);
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),
                1199|13000|13006|13005|10500..=10503|20030=>Some(packet.command),_=>None};
            if let Some(command)=related {
                let own=self.query.as_ref().is_some_and(|q|q.command==command&&q.written&&packet.sequence>q.floor);
                if matches!(packet.command,10301|10302)&&entered&&!own {
                    // An actual own-action credit push is retained in native
                    // history; it cannot pretend to answer a different query.
                    if packet.command==10301 {
                        let role=self.invocation.admission.role();let data=packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                        if data["rid"]!=role.rid||data["srv_id"]!=role.server_id||data["name"]!=role.name {return Err(Cause::ScopeChanged);}
                    }
                }else{
                    let query=self.query.as_mut().filter(|q|q.command==command&&q.written&&packet.sequence>q.floor).ok_or(Cause::ScopeChanged)?;
                    let supplement=matches!(packet.command,10504|10505);
                    if !supplement&&query.replies.iter().any(|p|p.command==packet.command)
                        ||supplement&&(!query.replies.iter().any(|p|p.command==command)||query.replies.iter().any(|p|p.command==packet.command&&p.body==packet.body)){return Err(Cause::ScopeChanged);}
                    query.replies.push(packet.clone());
                }
            }
            if matches!(packet.command,10510..=10512)&&!entered{return Err(Cause::ScopeChanged);}
            if packet.command==13005 {
                if !entered{return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct SweepMessage {admission:SweepAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<SweepReport,Error>>,live:Arc<AtomicBool>}
impl SweepMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct SweepReport {pub(crate) swept:u32,pub(crate) free:u32,pub(crate) tickets:u32,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) before:Option<Value>,pub(crate) selected:Option<Value>,pub(crate) last:Option<Value>,
    pub(crate) facts:Vec<Value>,confirmed:std::collections::BTreeSet<uuid::Uuid>}
impl SweepReport {
    fn remember_terminal(&mut self,terminal:&crate::economic::story_sweep::SweepTerminal)->Result<(),Cause> {
        if let Some((facts,last))=terminal.confirmed().map_err(|_|Cause::ScopeChanged)? {
            let owner=terminal.owner();
            if self.confirmed.insert(owner.attempt()) {self.swept+=1;self.free+=u32::from(owner.plan().free);self.tickets+=u32::from(!owner.plan().free);self.facts.push(facts);self.last=Some(last);}
        }Ok(())
    }
}
impl Session {
    pub(crate) async fn run_story_sweep(&self,admission:SweepAdmission,cancel:&CancellationToken)->Result<SweepReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::StorySweep(Box::new(SweepMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn sweep_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        invocation.current().map_err(|_|Cause::ScopeChanged)?;
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    fn sweep_final(&mut self,owner:&SweepOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|_|Cause::ScopeChanged)?;self.sweep_check(true,false,true)?;
        let state=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged);}
        if let Some(query)=&state.query {if query.command!=13005||query.floor!=self.sequence
            ||query.body!=self.codec.encode(13005,&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn sweep_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.story_sweep else{return Ok(None);};
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if command==13005 {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.sweep_final(&owner,false).map_err(Failure::from)?;}
        else {self.sweep_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn sweep_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.story_sweep else{return Ok(());};
        if command==13005 {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.sweep_final(&owner,true).map_err(Failure::from)?;
        }else {self.sweep_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.story_sweep.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn sweep_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.story_sweep else{return Ok(());};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if command==13005&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn sweep_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.sweep_check(false,true,true)?;let invocation=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.sweep_check(false,true,true)
    }
    async fn sweep_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !matches!(command,1199|10300|10500..=10503|13000|13006|20030|13005) {return Err(Cause::ScopeChanged);}
        if command!=13005&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        self.sweep_check(command==13005,command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.story_sweep.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let end=(began+Duration::from_secs(6)).min(invocation.admission.deadline()?);
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None});
        let stop=self.stop.clone();
        if matches!(command,10500..=10503) {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            self.sweep_check(false,false,true)?;
            let query=self.story_sweep.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.sweep_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.story_sweep.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
                if ready {let at=*last.get_or_insert(Instant::now());if Instant::now()>=at+Duration::from_millis(250) {break;}}
                let due=last.map_or(end,|at|at+Duration::from_millis(250)).min(end);let input=self.stonedun_reads.input_counter();
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due),if ready=>{},
                    value=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                        self.remember(value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;last=if ready {Some(Instant::now())}else{None};
                    },
                }
            }
            self.sweep_check(false,false,true)?;
        }
        let state=self.story_sweep.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if command!=13005 {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }

    async fn sweep_counters(&mut self)->Result<domain::Counters,Cause> {
        let base=self.sweep_query(13000,json!({})).await?;let quick=self.sweep_query(13006,json!({})).await?;
        let base=base.iter().find(|p|p.command==13000).and_then(|p|p.data.as_ref()).ok_or(Cause::InvalidPacket)?;
        let quick=quick.iter().find(|p|p.command==13006).and_then(|p|p.data.as_ref()).ok_or(Cause::InvalidPacket)?;
        domain::Counters::observe(base,quick,&domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)
    }
    async fn sweep_snapshot(&mut self,credits:bool)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause> {
        let collected=Instant::now();self.sweep_clock_turn().await?;
        let floor=self.sequence;let start=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        for command in domain::SNAPSHOT_COMMANDS {
            if command==1199 {self.sweep_clock_turn().await?;}
            self.sweep_query(command,json!({})).await?;
        }
        self.sweep_check(false,false,true)?;
        let state=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let snapshot=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads,credits).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(snapshot.now)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60){return Err(Cause::ScopeChanged);}
        Ok((snapshot,packets,reads,collected))
    }
    async fn sweep_owned(&mut self,invocation:&Arc<Invocation>,report:&mut SweepReport)->Result<(),Cause> {
        let options=invocation.admission.options();if options.times==0{return Ok(());}
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        report.pending=invocation.receipt.as_ref().is_some_and(|r|r.pending())||journal.story_sweep_pending().map_err(|_|Cause::ScopeChanged)?;
        if report.pending&&!options.dry{return Ok(());}
        let rules=domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?;
        let mut counters=self.sweep_counters().await?;let target=counters.select(options,&rules).map_err(|_|Cause::InvalidPacket)?;
        report.before=Some(counters.base.clone());report.selected=target.map(|id|counters.row(id).cloned()).transpose().map_err(|_|Cause::InvalidPacket)?;
        if options.dry{return Ok(());}let Some(target)=target else{return Ok(());};
        for _ in 0..options.times {
            let fresh=self.sweep_counters().await?;
            if fresh!=counters{return Err(Cause::ScopeChanged);}
            if counters.next(target,options,&rules).map_err(|_|Cause::InvalidPacket)?.is_none(){break;}
            let (before,packets,reads,collected)=self.sweep_snapshot(false).await?;
            if before.counters!=counters{return Err(Cause::ScopeChanged);}
            let Some(plan)=before.plan(target,options,&rules).map_err(|_|Cause::InvalidPacket)? else{break;};
            let owner=SweepOwner(Arc::new(OriginalSweep {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,
                plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            self.story_sweep.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
            #[cfg(all(test,windows))]
            test_point("before-journal-create",&owner);
            invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.reserve_story_sweep(&owner,||self.sweep_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            let permit=Arc::new(Mutex::new(permit));self.story_sweep.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?.publish(&owner).map_err(|_|Cause::ScopeChanged)?;
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.sweep_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            let replies=self.sweep_query(13005,owner.plan().values()).await?;
            let ack=replies.iter().filter(|p|p.command==13005).collect::<Vec<_>>();if ack.len()!=1{return Err(Cause::ScopeChanged);}
            if !domain::ack(&self.codec,owner.plan(),ack[0]).map_err(|_|Cause::ScopeChanged)? {
                permit.lock().map_err(|_|Cause::ScopeChanged)?.rejected().map_err(|_|Cause::ScopeChanged)?;
                let terminal=permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal().map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
                invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?.clear_terminal(&terminal).map_err(|_|Cause::ScopeChanged)?;
                report.stopped=Some("副本掃蕩被明确拒绝，原待核记录已按本次证据结清；未重发".into());
                let state=self.story_sweep.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;return Ok(());
            }
            let (after,after_packets,after_reads,after_at)=self.sweep_snapshot(true).await?;
            let cursor=self.sequence;let state=self.story_sweep.as_ref().ok_or(Cause::ScopeChanged)?;
            let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;
            let history=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=domain::confirmed(&self.codec,owner.snapshot(),&after,owner.plan(),&history).map_err(|_|Cause::ScopeChanged)?;
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,facts.clone(),|| {
                self.sweep_check(false,false,true).map_err(|e|e.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60){return Err("Original story postread changed or expired".into());}invocation.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            let terminal=permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal().map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
            report.remember_terminal(&terminal)?;
            #[cfg(all(test,windows))]
            test_point("before-receipt-clear",&owner);
            if invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?.clear_terminal(&terminal).is_err() {report.pending=true;return Err(Cause::ScopeChanged);}
            counters=after.counters;report.last=Some(counters.base.clone());
            let state=self.story_sweep.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;
        }
        Ok(())
    }
    pub(in crate::transport) async fn sweep_message(&mut self,message:SweepMessage)->bool {
        let SweepMessage {admission,cancel,reply,live}=message;
        if admission.options().times==0 {let _=reply.send(Ok(SweepReport::default()));return false;}
        let initialized=(|| {
            if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.heaven.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some(){return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournal::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            let legacy=if admission.options().writes(){
                let identity=admission.identity().map_err(|_|Cause::ScopeChanged)?;
                Some(StoryGuard::capture(admission.settings_origin(),&identity).map_err(|_|Cause::ScopeChanged)?)
            }else{None};
            let role=admission.role();let receipt=admission.source_folder().map(|source|LegacyStoryReceipt::capture(source,role.rid,&role.server_id,admission.options().dry)).transpose().map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,legacy,receipt}))
        })();
        let invocation=match initialized {Ok(v)=>v,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.story_sweep=Some(SweepState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=SweepReport::default();let result=Box::pin(self.sweep_owned(&invocation,&mut report)).await;let mut entered=false;
        if let Some(owner)=self.story_sweep.as_ref().and_then(|s|s.owner.clone()) {
            entered=owner.0.wire.load(Ordering::SeqCst)!=0;
            if result.is_err(){
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    let Some(mut permit)=journal.recover_story_sweep(&owner).map_err(|_|Cause::ScopeChanged)? else{return Ok(None);};
                    if permit.terminal().map_err(|_|Cause::ScopeChanged)?.is_none()&&!entered {permit.not_sent().map_err(|_|Cause::ScopeChanged)?;}
                    permit.terminal().map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(terminal))=>{
                        // Native COMMIT is retained independently of legacy cleanup.
                        // The attempt set makes post-COMMIT recovery idempotent.
                        if report.remember_terminal(&terminal).is_err() {report.pending=true;}
                        let cleanup=(|| {
                            let receipt=invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?;
                            if receipt.published_for(&owner).map_err(|_|Cause::ScopeChanged)? {receipt.clear_terminal(&terminal).map_err(|_|Cause::ScopeChanged)?;}
                            Ok::<_,Cause>(())
                        })();
                        if cleanup.is_err() {report.pending=true;}
                    },
                    Ok(None) if !entered=>{if invocation.receipt.as_ref().is_none_or(|r|r.published_for(&owner).unwrap_or(true)){report.pending=true;}},
                    _=>report.pending=true,
                }
            }
        }
        if let Err(cause)=result {report.stopped.get_or_insert_with(||cause.to_string());}
        let unfinished_query=self.story_sweep.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.story_sweep.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.story_sweep=None;let _=reply.send(Ok(report));fatal
    }
}
#[cfg(all(test,windows))]
thread_local! {static COMMIT_SWEEP:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    COMMIT_SWEEP.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_SWEEP.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='story_sweep_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM story_sweep_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target {let hook=COMMIT_SWEEP.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl Actor {
    pub(in crate::transport) fn sweep_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.story_sweep.as_ref() else{return Ok(None);};
        let Some(owner)=state.owner.clone() else{return Ok(None);};
        if command!=13005{return Ok(None);}
        let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("sweep-lease-before-lock",owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("sweep-lease-before-lock",owner.path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.sweep_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
    }
}
