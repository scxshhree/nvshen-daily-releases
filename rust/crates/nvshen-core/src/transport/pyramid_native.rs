//! One sealed original pyramid invocation on the existing Actor/socket.
use super::*;
use crate::{pyramid as domain,economic::{Journal,pyramid::PyramidPermit},
    login::service::pyramid::PyramidAdmission,settings::pyramid::{DeferredJournal,LegacyPyramidReceipt},
    legacy_admission::pyramid::PyramidGuard};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type PyramidHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<PyramidHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&PyramidOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {admission:PyramidAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournal,legacy:Option<PyramidGuard>,receipt:Option<Arc<LegacyPyramidReceipt>>}
impl Invocation {
    fn original(&self)->Result<(),String> {
        self.admission.original()?;self.journal.original()?;
        if let Some(legacy)=&self.legacy {legacy.original(&self.admission.identity()?)?;}if let Some(receipt)=&self.receipt {receipt.original()?;}Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original pyramid caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        if let Some(legacy)=&self.legacy {legacy.current(&self.admission.identity()?)?;}if let Some(receipt)=&self.receipt {receipt.current()?;}Ok(())
    }
}
struct OriginalPyramid {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct PyramidOwner(Arc<OriginalPyramid>);
impl PyramidOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Pyramid sweep wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&PyramidAdmission {&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
    pub(crate) fn legacy_evidence(&self)->Result<Value,String> {self.0.invocation.receipt.as_ref().ok_or("Original pyramid receipt missing")?.evidence()}

}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct PyramidState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<PyramidOwner>,permit:Option<Arc<Mutex<PyramidPermit>>>}
impl PyramidState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192{return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102){return Err(Cause::ScopeChanged);}
            let entered=self.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2);
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),
                1199|16601|16605|30111|30112|10500..=10503=>Some(packet.command),_=>None};
            if let Some(command)=related {
                let own=self.query.as_ref().is_some_and(|q|q.command==command&&q.written&&packet.sequence>q.floor);
                if matches!(packet.command,10301|10302|30111)&&entered&&!own {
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
            if packet.command==30112 {
                if !entered{return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();if let Err(cause)=&result {self.failure.get_or_insert(*cause);}
    }
}
pub(in crate::transport) struct PyramidMessage {admission:PyramidAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<PyramidReport,Error>>,live:Arc<AtomicBool>}
impl PyramidMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
enum OutcomeProof {
    Read {disposition:crate::daily_complete::StepDisposition,at:i64,frames:Vec<domain::Frame>},
    Confirmed(crate::economic::pyramid::PyramidTerminal),
    ReadFailed {invocation:Arc<Invocation>,owner:Option<PyramidOwner>,
        terminal:Option<crate::economic::pyramid::PyramidTerminal>,at:i64,
        frames:Vec<domain::Frame>,cause:Cause},
}
/// Constructed only by this actual producer, never from the public summary.
pub(crate) struct PyramidConclusion {admission:PyramidAdmission,proof:OutcomeProof}
impl PyramidConclusion {
    pub(crate) fn confirmed_count(&self)->usize{usize::from(matches!(self.proof,OutcomeProof::Confirmed(_)))}
    pub(crate) fn require(&self,admission:&PyramidAdmission)->Result<(),String>{
        if !self.admission.same(admission){return Err("Foreign native pyramid conclusion".into());}self.admission.original()?;
        match &self.proof {
            OutcomeProof::Confirmed(terminal)=>{terminal.current()?;if !terminal.owner().admission().same(admission)||terminal.confirmed().map_err(|e|e.to_string())?.is_none(){return Err("Pyramid terminal not confirmed".into());}},
            OutcomeProof::Read {at,frames,..}=>{Self::read_history(admission,*at,frames)?;},
            OutcomeProof::ReadFailed {invocation,owner,terminal,at,frames,cause:_}=>{
                invocation.original()?;
                if !invocation.admission.same(admission){return Err("Foreign pyramid failed invocation".into());}
                Self::read_history(admission,*at,frames)?;
                match (owner,terminal) {
                    (Some(owner),Some(terminal))=>{owner.never_entered()?;terminal.current()?;
                        if !Arc::ptr_eq(&owner.0,&terminal.owner().0)||terminal.state()!="not_sent"||terminal.confirmed().map_err(|e|e.to_string())?.is_some(){return Err("Pyramid failure is not original not_sent".into());}},
                    (Some(owner),None)=>{owner.never_entered()?;
                        let role=owner.admission().role();let identity=owner.admission().identity()?;
                        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                        if journal.recover_pyramid(owner).map_err(|e|e.to_string())?.is_some(){return Err("Pyramid pre-reserve attempt changed".into());}},
                    (None,None)=>{},
                    _=>return Err("Pyramid failed custody changed".into()),
                }
            },
        }Ok(())
    }
    fn read_history(admission:&PyramidAdmission,at:i64,frames:&[domain::Frame])->Result<(),String>{
        let mut cursor=0;for frame in frames {frame.packet()?;if frame.sequence<=cursor{return Err("Pyramid read history changed".into());}cursor=frame.sequence;}
        if crate::spending::server_day(at).map_err(|e|e.to_string())?!=admission.day().map_err(|e|e.to_string())?{return Err("Pyramid read day changed".into());}Ok(())
    }
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{OutcomeProof::Read{at,..}|OutcomeProof::ReadFailed{at,..}=>*at,OutcomeProof::Confirmed(t)=>i64::from(t.owner().snapshot().now)}}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{match &self.proof{OutcomeProof::Read{disposition,..}=>*disposition,OutcomeProof::Confirmed(_)=>crate::daily_complete::StepDisposition::Confirmed,OutcomeProof::ReadFailed{..}=>crate::daily_complete::StepDisposition::ReadFailed}}
}
#[derive(Default)]
pub(crate) struct PyramidReport {pub(crate) draws:u32,pub(crate) pending:bool,pub(crate) stopped:Option<String>,
    pub(crate) before:Option<Value>,pub(crate) selected:Option<Value>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,
    pub(crate) conclusion:Option<PyramidConclusion>,confirmed:std::collections::BTreeSet<uuid::Uuid>}
impl PyramidReport {
    fn remember_terminal(&mut self,terminal:crate::economic::pyramid::PyramidTerminal)->Result<(),Cause>{
        if let Some((facts,last))=terminal.confirmed().map_err(|_|Cause::ScopeChanged)?{
            let admission=terminal.owner().admission().clone();let id=terminal.owner().attempt();
            if self.confirmed.insert(id){self.draws+=1;self.facts.push(facts);self.last=Some(last);}
            self.conclusion=Some(PyramidConclusion{admission,proof:OutcomeProof::Confirmed(terminal)});
        }Ok(())
    }
    fn failed_terminal(&mut self,invocation:&Arc<Invocation>,state:&PyramidState,cause:Cause)->Result<(),Cause>{
        if self.pending||self.draws!=0||self.conclusion.is_some() {return Err(Cause::ScopeChanged);}
        invocation.original().map_err(|_|Cause::ScopeChanged)?;
        let terminal=if let Some(owner)=&state.owner {
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;
            let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
            match journal.recover_pyramid(owner).map_err(|_|Cause::ScopeChanged)? {
                Some(permit)=>{let terminal=permit.terminal().map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
                    if terminal.state()!="not_sent" {return Err(Cause::ScopeChanged);}Some(terminal)},
                None=>{if state.permit.is_some()||invocation.receipt.as_ref().is_some_and(|r|r.published_for(owner).unwrap_or(true)){return Err(Cause::ScopeChanged);}None},
            }
        }else{if state.permit.is_some(){return Err(Cause::ScopeChanged);}None};
        let frames=state.frames.iter().map(domain::Frame::capture).collect::<Result<Vec<_>,_>>().map_err(|_|Cause::ScopeChanged)?;
        let proof=PyramidConclusion{admission:invocation.admission.clone(),proof:OutcomeProof::ReadFailed{
            invocation:invocation.clone(),owner:state.owner.clone(),terminal,at:invocation.admission.started(),frames,cause}};
        proof.require(&invocation.admission).map_err(|_|Cause::ScopeChanged)?;self.conclusion=Some(proof);Ok(())
    }
    fn read_terminal(&mut self,invocation:&Arc<Invocation>,state:&PyramidState,at:u32,disposition:crate::daily_complete::StepDisposition)->Result<(),Cause>{
        invocation.original().map_err(|_|Cause::ScopeChanged)?;
        let frames=state.frames.iter().map(domain::Frame::capture).collect::<Result<Vec<_>,_>>().map_err(|_|Cause::ScopeChanged)?;
        let proof=PyramidConclusion{admission:invocation.admission.clone(),proof:OutcomeProof::Read{disposition,at:i64::from(at),frames}};
        proof.require(&invocation.admission).map_err(|_|Cause::ScopeChanged)?;self.conclusion=Some(proof);Ok(())
    }
}

impl Session {
    pub(crate) async fn run_pyramid(&self,admission:PyramidAdmission,cancel:&CancellationToken)->Result<PyramidReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Pyramid(Box::new(PyramidMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn pyramid_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        invocation.current().map_err(|_|Cause::ScopeChanged)?;
        self.pyramid_check_after_current(control,refresh,drain)?;
        invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    // Private synchronous body. Its only callers retain a complete original
    // invocation.current before and after all Actor/clock/input checks.
    fn pyramid_check_after_current(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        invocation.admission.clock_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        Ok(())
    }
    fn pyramid_final(&mut self,owner:&PyramidOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-first-refusal] point=final-owner error={error}");Cause::ScopeChanged})?;
        self.pyramid_check_after_current(true,false,true).map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-first-refusal] point=final-current cause={cause:?}");cause})?;
        let state=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=Duration::from_secs(15)||owner.0.selected.elapsed()>=Duration::from_secs(10)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {
            #[cfg(all(test,windows))]eprintln!("[pyramid-first-refusal] point=final-shape own_output={own_output} cursor={} retained_cursor={:?} buffer={} collected_ms={} selected_ms={} wire={}",self.sequence,owner.0.packets.last().map(|packet|packet.sequence),self.buffer.len(),owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis(),owner.0.wire.load(Ordering::SeqCst));
            return Err(Cause::ScopeChanged);
        }
        if let Some(query)=&state.query {if query.command!=30112||query.floor!=self.sequence
            ||query.body!=self.codec.encode(30112,&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        let now=owner.admission().control_time_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),
            self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-first-refusal] point=final-clock cause={cause:?}");cause})?;
        if now>=i64::from(owner.plan().end) {return Err(Cause::ScopeChanged);}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn pyramid_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.pyramid else{return if command==30112 {Err(Cause::ScopeChanged.into())}else{Ok(None)};};
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if command==30112 {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.pyramid_final(&owner,false).map_err(Failure::from)?;}
        else {self.pyramid_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-first-refusal] point=final-account-permit error={error}");Failure::from(Cause::ScopeChanged)})
    }
    pub(in crate::transport) fn pyramid_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.pyramid else{return if command==30112 {Err(Cause::ScopeChanged.into())}else{Ok(())};};
        if command==30112 {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-first-refusal] point=wire-journal error={error:?}");Failure::from(Cause::ScopeChanged)})?;
            self.pyramid_final(&owner,true).map_err(Failure::from)?;
        }else {self.pyramid_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.pyramid.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn pyramid_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.pyramid else{return if command==30112 {Err(Cause::ScopeChanged.into())}else{Ok(())};};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if command==30112&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    // Called directly before an actual socket write, after the SQL/sending
    // stages and test pause boundaries. The original scope is checked afresh.
    pub(in crate::transport) fn pyramid_socket_enter(&mut self,command:u16)->Result<(),Failure>{
        if command!=30112 {return Ok(());}
        let owner=self.pyramid.as_ref().and_then(|s|s.owner.clone()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        test_point("before-socket-enter",&owner);
        self.pyramid_final(&owner,true).map_err(Failure::from)?;
        if owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn pyramid_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.pyramid_check(false,true,true)?;let invocation=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.pyramid_check(false,true,true)
    }
    async fn pyramid_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !matches!(command,1199|10300|10500..=10503|16601|16605|30111|30112) {return Err(Cause::ScopeChanged);}
        if command!=30112&&values!=if command==16605{json!({"bid_list":[{"bid":domain::BID}]})}else{json!({})} {return Err(Cause::ScopeChanged);}
        self.pyramid_check(command==30112,command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.pyramid.as_mut().ok_or(Cause::ScopeChanged)?;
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
            self.pyramid_check(false,false,true)?;
            let query=self.pyramid.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.pyramid_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.pyramid.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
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
            self.pyramid_check(false,false,true)?;
        }
        let state=self.pyramid.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if command!=30112 {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }


    async fn pyramid_snapshot(&mut self,_credits:bool)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        // Deliberate test aging belongs before a new bounded collection.
        // The original invocation deadline/day/expiry are retained throughout;
        // this same Actor's first1199 must refresh before any resource read.
        #[cfg(all(test,windows))]
        if let Some(scope)=self.pyramid.as_ref().and_then(|state|state.invocation.admission.composite()){crate::receipts::festivalclaim::test_hooks::point("pyramid-before-resource-clock",scope);}
        let collected=Instant::now();self.pyramid_clock_turn().await.map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=collection-initial-clock credits={} cause={cause:?}",_credits);cause})?;
        let floor=self.sequence;let start=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        for command in domain::SNAPSHOT_COMMANDS {
            if command==1199{self.pyramid_clock_turn().await.map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=collection-clock-turn credits={} cause={cause:?}",_credits);cause})?;}
            let values=if command==16605{json!({"bid_list":[{"bid":domain::BID}]})}else{json!({})};
            self.pyramid_query(command,values).await.map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=collection-query credits={} command={command} cause={cause:?}",_credits);cause})?;
        }
        self.pyramid_check(false,false,true).map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=collection-final-check credits={} cause={cause:?}",_credits);cause})?;
        let holiday=self.pass_read.pyramid_holiday(self.session_nonce,self.sequence).map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=collection-holiday credits={} cause={cause:?}",_credits);cause})?.iter().map(domain::Frame::capture).collect::<Result<Vec<_>,_>>().map_err(|_|Cause::ScopeChanged)?;
        let state=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let snapshot=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads,&holiday).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=snapshot-replay credits={} reads={} error={error}",_credits,reads.len());Cause::ScopeChanged})?;
        state.invocation.admission.require_composite_event(&snapshot.event).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(snapshot.now)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=Duration::from_secs(15){#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=collection-day-or-age actual_ms={} credits={}",collected.elapsed().as_millis(),_credits);return Err(Cause::ScopeChanged);}
        Ok((snapshot,packets,reads,collected))
    }

    async fn pyramid_owned(&mut self,invocation:&Arc<Invocation>,report:&mut PyramidReport)->Result<(),Cause>{
        use crate::daily_complete::StepDisposition;
        let options=invocation.admission.options();if options.no_query(){return Err(Cause::ScopeChanged);}
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        report.pending=invocation.receipt.as_ref().is_some_and(|r|r.blocked())||journal.pyramid_pending().map_err(|_|Cause::ScopeChanged)?;
        if report.pending&&!options.dry{if let Ok(at)=u32::try_from(invocation.admission.started()){report.read_terminal(invocation,self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?,at,StepDisposition::HistoricalFence)?;}return Ok(());}
        self.pyramid_clock_turn().await?;
        let time=self.pyramid_query(1199,json!({})).await?;let now=time.iter().find(|p|p.command==1199).and_then(|p|p.data.as_ref()).and_then(|v|v["time"].as_u64()).and_then(|n|u32::try_from(n).ok()).ok_or(Cause::ScopeChanged)?;
        let catalog=self.pyramid_query(16601,json!({})).await?;let catalog=catalog.iter().find(|p|p.command==16601).and_then(|p|p.data.as_ref()).ok_or(Cause::ScopeChanged)?;
        let entry=domain::catalog(catalog).map_err(|_|Cause::ScopeChanged)?;
        if entry.is_none(){report.read_terminal(invocation,self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?,now,if options.dry{StepDisposition::Preview}else{StepDisposition::AlreadySatisfied})?;return Ok(());}
        report.selected=entry;
        let state=self.pyramid_query(30111,json!({})).await?;let state=state.iter().find(|p|p.command==30111).and_then(|p|p.data.as_ref()).ok_or(Cause::ScopeChanged)?;
        let state=domain::state(state).map_err(|_|Cause::ScopeChanged)?;report.before=Some(state.clone());
        if state["cnt"]!=0||state["end_time"]==0||options.dry{
            report.read_terminal(invocation,self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?,now,if options.dry{StepDisposition::Preview}else{StepDisposition::AlreadySatisfied})?;return Ok(());
        }
        let (before,packets,reads,collected)=self.pyramid_snapshot(false).await?;
        let rules=domain::Rules::bundled().map_err(|_|Cause::ScopeChanged)?;
        let plan=before.plan(options,&rules).map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
        if report.selected.as_ref().is_none_or(|entry|!domain::event_same(entry,&before.event)){return Err(Cause::ScopeChanged);}
        let owner=PyramidOwner(Arc::new(OriginalPyramid {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,
            plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
        if invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?.completed().map_err(|_|Cause::ScopeChanged)?.is_some_and(|value|value["end_time"].as_u64().is_some_and(|end|end>=u64::from(owner.plan().end)))
            ||journal.pyramid_completed_for(&owner).map_err(|_|Cause::ScopeChanged)?{
            report.pending=true;report.read_terminal(invocation,self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?,owner.snapshot().now,StepDisposition::HistoricalFence)?;return Ok(());
        }
        self.pyramid.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
        #[cfg(all(test,windows))]
        test_point("before-journal-create",&owner);
        invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
        let permit=journal.reserve_pyramid(&owner,||self.pyramid_final(&owner,false).map_err(|e|e.to_string())).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=reserve error={error:?}");Cause::ScopeChanged})?;
        let permit=Arc::new(Mutex::new(permit));self.pyramid.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
        invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?.publish(&owner).map_err(|_|Cause::ScopeChanged)?;
        permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.pyramid_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
        let replies=self.pyramid_query(30112,owner.plan().values()).await?;
        let acks=replies.iter().filter(|p|p.command==30112).collect::<Vec<_>>();if acks.len()!=1{return Err(Cause::ScopeChanged);}
        // Original code0 receipt remains unknown. There is no implicit retry or
        // "rejected" terminal which could clear this old authoritative fence.
        if !domain::ack(&self.codec,owner.plan(),acks[0]).map_err(|_|Cause::ScopeChanged)?{report.pending=true;return Err(Cause::ScopeChanged);}
        let(after,after_packets,after_reads,after_at)=self.pyramid_snapshot(true).await?;
        let cursor=self.sequence;let state=self.pyramid.as_ref().ok_or(Cause::ScopeChanged)?;
        let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;
        let history=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();
        let facts=domain::confirmed(&self.codec,owner.snapshot(),&after,owner.plan(),acks[0],&history).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=confirmed-replay error={error}");Cause::ScopeChanged})?;
        permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,&after.holiday,facts,||{
            self.pyramid_check(false,false,true).map_err(|e|e.to_string())?;
            if self.sequence!=cursor||after_at.elapsed()>=Duration::from_secs(15){return Err("Original pyramid postread changed or expired".into());}invocation.current()
        }).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=complete-native error={error:?}");Cause::ScopeChanged})?;
        let terminal=permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal().map_err(|error|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=confirmed-terminal error={error:?}");Cause::ScopeChanged})?.ok_or(Cause::ScopeChanged)?;
        // Preserve the durable confirmed result before touching legacy receipt.
        report.remember_terminal(terminal).map_err(|cause|{#[cfg(all(test,windows))]eprintln!("[pyramid-refusal] point=remember-terminal cause={cause:?}");cause})?;
        #[cfg(all(test,windows))]
        test_point("before-receipt-clear",&owner);
        let terminal=permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal().map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
        if invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?.clear_terminal(&terminal).is_err(){report.pending=true;return Err(Cause::ScopeChanged);}
        let state=self.pyramid.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;Ok(())
    }

    pub(in crate::transport) async fn pyramid_message(&mut self,message:PyramidMessage)->bool {
        let PyramidMessage {admission,cancel,reply,live}=message;
        if admission.options().no_query() {let _=reply.send(Err(Error::before(Cause::ScopeChanged)));return false;}
        let initialized=(|| {
            if self.bossrealm.is_some()||self.endless2.is_some()||self.stonedun_battle.is_active()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some()||self.stargod_send.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournal::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            let legacy=if admission.options().writes(){Some(admission.legacy_guard().map_err(|_|Cause::ScopeChanged)?)}else{None};
            let role=admission.role();let identity=admission.identity().map_err(|_|Cause::ScopeChanged)?;
            let native_pending=Journal::for_role(journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?.pyramid_pending().map_err(|_|Cause::ScopeChanged)?;
            let receipt=admission.source_folder().map(|source|{
                let probe=LegacyPyramidReceipt::capture(source,role.rid,&role.server_id,true)?;
                if admission.options().dry||native_pending||probe.blocked(){Ok(probe)}else{drop(probe);LegacyPyramidReceipt::capture(source,role.rid,&role.server_id,false)}
            }).transpose().map_err(|_:String|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,legacy,receipt}))
        })();
        let invocation=match initialized {Ok(v)=>v,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.pyramid=Some(PyramidState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=PyramidReport::default();let result=Box::pin(self.pyramid_owned(&invocation,&mut report)).await;let mut entered=false;
        if let Some(owner)=self.pyramid.as_ref().and_then(|s|s.owner.clone()) {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err(){
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    let Some(mut permit)=journal.recover_pyramid(&owner).map_err(|_|Cause::ScopeChanged)? else{return Ok(None);};
                    if permit.terminal().map_err(|_|Cause::ScopeChanged)?.is_none()&&!entered {permit.not_sent().map_err(|_|Cause::ScopeChanged)?;}
                    permit.terminal().map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(terminal))=>{
                        // Native COMMIT is retained independently of legacy cleanup.
                        // The attempt set makes post-COMMIT recovery idempotent.
                        if let Ok((_,last))=terminal.confirmed().and_then(|v|v.ok_or(crate::economic::Error::Proof)) {report.last=Some(last);}
                        let _confirmed=terminal.confirmed().ok().flatten();
                        if let Some((facts,_))=&_confirmed{if report.confirmed.insert(terminal.owner().attempt()){report.draws+=1;report.facts.push(facts.clone());}}
                        // Cleanup below still uses the same opaque terminal.
                        let _=report.conclusion.take();
                        let cleanup=(|| {
                            let receipt=invocation.receipt.as_ref().ok_or(Cause::ScopeChanged)?;
                            if receipt.published_for(&owner).map_err(|_|Cause::ScopeChanged)? {receipt.clear_terminal(&terminal).map_err(|_|Cause::ScopeChanged)?;}
                            Ok::<_,Cause>(())
                        })();
                        if cleanup.is_err() {report.pending=true;}
                        if _confirmed.is_some(){let admission=terminal.owner().admission().clone();report.conclusion=Some(PyramidConclusion{admission,proof:OutcomeProof::Confirmed(terminal)});}
                    },
                    Ok(None) if !entered=>{if invocation.receipt.as_ref().is_none_or(|r|r.published_for(&owner).unwrap_or(true)){report.pending=true;}},
                    _=>report.pending=true,
                }
            }
        }
        if let Err(cause)=&result {
            #[cfg(all(test,windows))]
            eprintln!("[pyramid-refusal] point=owning-result cause={cause:?} entered={entered} pending={} draws={} reads={} commands={:?}",report.pending,report.draws,self.pyramid.as_ref().map_or(0,|state|state.reads.len()),self.pyramid.as_ref().map(|state|state.reads.iter().map(|read|read.command).collect::<Vec<_>>()));
            report.stopped.get_or_insert_with(||cause.to_string());
            if !entered&&!report.pending&&report.conclusion.is_none() {
                if let Some(state)=&self.pyramid {let _=report.failed_terminal(&invocation,state,*cause);}
            }
        }
        let unfinished_query=self.pyramid.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.pyramid.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.pyramid=None;let _=reply.send(Ok(report));fatal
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
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='pyramid_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM pyramid_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target {let hook=COMMIT_SWEEP.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl Actor {
    pub(in crate::transport) fn pyramid_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.pyramid.as_ref() else{return Ok(None);};
        if !matches!(command,30112){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("pyramid-lease-before-lock",owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("pyramid-lease-before-lock",owner.path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.pyramid_final(&owner,true).map_err(Failure::from)?;
        Ok(Some(guard))
    }
}
