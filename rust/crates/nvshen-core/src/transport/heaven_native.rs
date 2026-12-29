//! One sealed original heaven invocation on the existing Actor/socket.
use super::*;
use crate::{heaven as domain,economic::{Journal,heaven::HeavenPermit},
    login::service::heaven::HeavenAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type HeavenHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<HeavenHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&HeavenOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {admission:HeavenAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody}
impl Invocation {
    fn original(&self)->Result<(),String> {
        self.admission.original()?;self.journal.original()?;
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original heaven caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        Ok(())
    }
}
struct OriginalHeaven {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,policy:Option<crate::spending::Policy>,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct HeavenOwner(Arc<OriginalHeaven>);
impl HeavenOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Heaven wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&HeavenAdmission {&self.0.invocation.admission}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
fn heaven_mutates(command:u16)->bool {matches!(command,25215|25231|25217|25208)}
pub(in crate::transport) struct HeavenState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<HeavenOwner>,permit:Option<Arc<Mutex<HeavenPermit>>>}
impl HeavenState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102|20000..=20008|25205|25206|25207|25210|25211|25216|25230) {return Err(Cause::ScopeChanged);}
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),1199|10500|10501|10502|10503|25200|25201|25219|25215|25231|25217|25208=>Some(packet.command),_=>None};
            let related=if matches!(packet.command,25200|25201|25219|10302)&&self.query.as_ref().is_none_or(|query|Some(query.command)!=related)
                &&self.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2) {None}else{related};
            if let Some(command)=related {
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505)&&query.replies.iter().any(|old|old.command==packet.command)
                    ||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|old|old.command==command) {return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if matches!(packet.command,10510..=10512)&&self.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
            if matches!(packet.command,25215|25231|25217|25208) {
                if self.owner.as_ref().is_none_or(|owner|owner.plan().command()!=packet.command) {return Err(Cause::ScopeChanged);}
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct HeavenMessage {admission:HeavenAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<HeavenReport,Error>>,live:Arc<AtomicBool>}
impl HeavenMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct HeavenReport {pub(crate) used:u32,pub(crate) claims:u32,pub(crate) progress_claims:u32,pub(crate) draws:u32,pub(crate) sweeps:u32,pub(crate) gold:u32,pub(crate) red_gold:u32,pub(crate) daily:Option<NativeDailyHeavenFacts>,terminals:Vec<NativeTerminal>,confirmed_attempts:std::collections::BTreeSet<uuid::Uuid>,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,
    pub(crate) interrupted_command:Option<u16>}
impl Session {
    pub(crate) async fn run_heaven(&self,admission:HeavenAdmission,cancel:&CancellationToken)->Result<HeavenReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Heaven(Box::new(HeavenMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn heaven_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        self.heaven_check_inner(control,refresh,drain,true).map(|_|())
    }
    // The read poll retains lineage, custody identity and liveness. Full
    // source checks remain mandatory under the send lock and at snapshot end.
    fn heaven_read_poll(&mut self,refresh:bool,drain:bool)->Result<(),Cause> {
        if self.heaven.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|heaven_mutates(query.command)){return Err(Cause::ScopeChanged);}
        self.heaven_check_inner(false,refresh,drain,false).map(|_|())
    }
    fn heaven_check_inner(&mut self,control:bool,refresh:bool,drain:bool,full:bool)->Result<Option<i64>,Cause> {
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in [1197u16,1199,10300,10301,10302,10305,10500,10501,10502,10503,10504,10505,10510,10511,10512,25200,25201,25203,25204,25208,25215,25217,25219,25231]{
            if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())||self.codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){return Err(Cause::InvalidPacket);}
        }

        let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        if full {invocation.current().map_err(|_|Cause::ScopeChanged)?;}
        else {invocation.original().map_err(|_|Cause::ScopeChanged)?;invocation.admission.live().map_err(|_|Cause::ScopeChanged)?;}
        // A read can become ready during the full source check. Check the
        // queue again at this boundary without repeating the file reads.
        if full&&drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        let now=invocation.admission.clock_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        Ok(now)
    }
    fn heaven_final(&mut self,owner:&HeavenOwner,own_output:bool)->Result<(),Cause> {
        self.heaven_send_check(owner,own_output,true)
    }
    fn heaven_send_check(&mut self,owner:&HeavenOwner,own_output:bool,full:bool)->Result<(),Cause> {
        let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission()) {return Err(Cause::ScopeChanged);}
        let now=self.heaven_check_inner(true,false,true,full).inspect_err(|cause|
            eprintln!("[heaven] scope={cause:?} full={full} staged={own_output} elapsed_ms={}",owner.0.selected.elapsed().as_millis())
        )?.ok_or(Cause::ScopeChanged)?;
        if !owner.plan().clock_valid(now) {
            eprintln!("[heaven] plan clock invalid");
            return Err(Cause::ScopeChanged);
        }
        let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;
        if self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {
            eprintln!("[heaven-refusal] point=final collected_ms={} selected_ms={} own_output={own_output} cursor_changed={} buffered={}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis(),owner.0.packets.last().is_none_or(|p|p.sequence!=self.sequence),self.buffer.len());
            return Err(Cause::ScopeChanged);
        }
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(15) {
                eprintln!("[heaven] query mismatch command={} elapsed_ms={}",query.command,query.began.elapsed().as_millis());
                return Err(Cause::ScopeChanged);}}
        Ok(())
    }
    pub(in crate::transport) fn heaven_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        if command==25215&&self.additional_play.is_some(){return Ok(None); }self.pass_refuse_active_heaven_conflict25231(command)?;
        let Some(state)=&self.heaven else{if command==25231{return self.pass_shared_heaven_before25231(body);}if matches!(command,25215|25231|25217|25208){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        if self.codec.schema.send.get(&command.to_string())!=Codec::bundled().map_err(|_|Failure::from(Cause::InvalidPacket))?.schema.send.get(&command.to_string()){return Err(Cause::InvalidPacket.into());}
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if heaven_mutates(command) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            // Reservation and handoff already checked the full source. Check
            // it again under the final database guard, not twice while staging.
            self.heaven_send_check(&owner,false,false).map_err(Failure::from)?;
            admission.account_send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
        } else {
            self.heaven_read_poll(command==1199,false).map_err(Failure::from)?;
            admission.account_send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
        }
    }
    pub(in crate::transport) fn heaven_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        self.pass_refuse_active_heaven_conflict25231(command)?;
        if command==25215&&self.additional_play.is_some(){return Ok(());}let Some(state)=&self.heaven else{if command==25231{return self.pass_shared_heaven_sending25231(body,wire,floor);}if matches!(command,25215|25231|25217|25208){return Err(Cause::ScopeChanged.into());}return Ok(());};
        if matches!(command,25215|25231|25217|25208) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire)
                .inspect_err(|e|eprintln!("[heaven] wire reservation failed: {e:?}")).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.heaven_send_check(&owner,true,false).map_err(Failure::from)?;
        }else {
            // Read requests already hold the original account permit.
            // Full disk/source validation brackets the collected snapshot.
            self.heaven_read_poll(command==1199,false).map_err(Failure::from)?;
        }
        let query=self.heaven.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn heaven_written(&mut self,command:u16)->Result<(),Failure> {
        self.pass_refuse_active_heaven_conflict25231(command)?;
        if command==25215&&self.additional_play.is_some(){return Ok(());}let Some(state)=&mut self.heaven else{if command==25231{return self.pass_shared_heaven_written25231();}if matches!(command,25215|25231|25217|25208){return Err(Cause::ScopeChanged.into());}return Ok(());};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if matches!(command,25215|25231|25217|25208)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn heaven_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let invocation=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
        if invocation.admission.daily().is_some() {
            self.heaven_read_poll(true,false)?;
            self.wait_daily_clock(sampled,invocation.admission.deadline()?,&invocation.cancel).await?;
            return self.heaven_read_poll(true,true);
        }
        let end=(sampled+Duration::from_secs(1)).min(self.heaven.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.heaven_read_poll(true,true)?;let invocation=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.heaven_read_poll(true,true)
    }
    async fn heaven_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !matches!(command,1199|10300|10500|10501|10502|10503|25200|25201|25219|25215|25231|25217|25208) {return Err(Cause::ScopeChanged);}
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(Cause::InvalidPacket);}
        if !matches!(command,25201|25215|25231|25217|25208)&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        let mutating=heaven_mutates(command);
        // The mutation checks its exact owner under the final writer lock.
        // Only reads need a separate turn before creating their query.
        if !mutating {self.heaven_read_poll(command==1199,true)?;}
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.heaven.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();
        let deadline=invocation.admission.deadline()?;
        let end=(began+Duration::from_secs(if mutating {15} else {6})).min(deadline);
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None});
        let stop=self.stop.clone();
        if matches!(command,10500..=10503) {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            self.heaven_read_poll(false,true)?;
            let query=self.heaven.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            // Live daily sessions already receive wallet changes. Keep the
            // separate inventory reads for verifying individual deliveries.
            let assets=if command==10300 && state.owner.is_some() && invocation.admission.daily().is_none(){
                AssetRead::Server
            }else{AssetRead::SessionPair};
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,Box::pin(self.send_inner(command,&body,assets)))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            // Durable handoff precedes the socket write. Give the reply its own
            // window without extending the invocation or retrying the mutation.
            let end=if mutating {(Instant::now()+Duration::from_secs(6)).min(deadline)} else {end};
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                // The mutation has already entered the socket. Poll only
                // its retained lineage here; the full check still closes
                // the reply window before any snapshot or settlement.
                if mutating {self.heaven_check_inner(false,false,false,false)?;}
                else {self.heaven_read_poll(command==1199&&last.is_none(),false)?;}
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.heaven.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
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
            if mutating {self.heaven_check(false,false,true)?;}
            else {self.heaven_read_poll(false,true)?;}
        }
        let state=self.heaven.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !mutating {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }
    async fn heaven_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause> {
        self.heaven_clock_turn().await?;let collected=Instant::now();
        let floor=self.sequence;let start=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        self.heaven_query(1199,json!({})).await?;
        let state=self.heaven_query(25200,json!({})).await?;if state.len()!=1{return Err(Cause::ScopeChanged);}
        let rules=domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?;
        let state=domain::state(state[0].data.as_ref().ok_or(Cause::InvalidPacket)?,rules).map_err(|_|Cause::InvalidPacket)?;
        self.heaven_query(25219,json!({})).await?;
        for chapter in state["chapter_info"].as_array().ok_or(Cause::InvalidPacket)?.iter().rev(){
            if chapter["all_star"].as_u64().is_none_or(|n|n<3){continue;}
            let id=chapter["id"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Cause::InvalidPacket)?;
            let packets=self.heaven_query(25201,json!({"id":id})).await?;if packets.len()!=1{return Err(Cause::ScopeChanged);}
            let detail=domain::detail(packets[0].data.as_ref().ok_or(Cause::InvalidPacket)?,id,rules).map_err(|_|Cause::InvalidPacket)?;
            if detail["dun_info"].as_array().ok_or(Cause::InvalidPacket)?.iter().any(|r|r["state"]==2&&r["star"]==3){break;}
        }
        // Retain real1199 packets at both resource boundaries in this same
        // bounded collection; never rebuild the original invocation or target.
        self.heaven_clock_turn().await?;self.heaven_query(1199,json!({})).await?;
        for command in [10500,10501]{self.heaven_query(command,json!({})).await?;}
        self.heaven_clock_turn().await?;self.heaven_query(1199,json!({})).await?;
        for command in [10502,10503,10300]{self.heaven_query(command,json!({})).await?;}
        self.heaven_clock_turn().await?;self.heaven_query(1199,json!({})).await?;
        self.heaven_check(false,false,true)?;
        let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let (snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60) {
            #[cfg(all(test,windows))]
            eprintln!("[heaven-refusal] point=snapshot-day-or-age collected_ms={}",collected.elapsed().as_millis());
            return Err(Cause::ScopeChanged);
        }
        Ok((snapshot,packets,reads,collected))
    }
    async fn heaven_owned(&mut self,invocation:&Arc<Invocation>,report:&mut HeavenReport)->Result<(),Cause> {
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if invocation.admission.options().writes()&&journal.heaven_pending().map_err(|_|Cause::ScopeChanged)? {report.pending=true;return Ok(());}
        let options=invocation.admission.options();
        if let Some(step)=invocation.admission.daily().filter(|_|options.writes()) {
            // Replay large exploration histories before sampling the server clock.
            // The reservation and wire transactions still validate current rows.
            for pending in [Journal::labyrinth_pending, Journal::interstellar_pending] {
                if pending(&journal).map_err(|_|Cause::ScopeChanged)? {
                    return Err(Cause::ScopeChanged);
                }
            }
            self.heaven_clock_turn().await?;
            let floor=self.sequence;
            self.heaven_query(1199,json!({})).await?;
            self.heaven_query(25200,json!({})).await?;
            self.heaven_query(25219,json!({})).await?;
            self.heaven_clock_turn().await?;
            self.heaven_query(1199,json!({})).await?;
            self.heaven_check(false,false,true)?;
            let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;
            let packets=&state.frames[state.frames.partition_point(|p|p.sequence<=floor)..];
            if let Some(at)=domain::daily_empty_at(&self.codec,packets,&state.reads,options).map_err(|_|Cause::ScopeChanged)? {
                let at=i64::from(at);
                if crate::spending::server_day(at).ok()!=Some(invocation.admission.day()?) {return Err(Cause::ScopeChanged);}
                step.read_current(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;
                step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
                report.last=Some(json!({"checkedAt":at,"remainingSweeps":0,"availableRewards":0}));
                report.daily=Some(NativeDailyHeavenFacts {
                    step:step.clone(),admission:invocation.admission.clone(),terminal:None,
                    packets:packets.to_vec(),reads:state.reads.clone(),terminals:Vec::new(),at,
                    disposition:crate::daily_complete::StepDisposition::AlreadySatisfied,failure:None,not_sent:None,
                });
                return Ok(());
            }
        }
        let mut progress=domain::Progress::default();let mut terminal=self.heaven_snapshot().await?;report.last=Some(terminal.0.evidence());
        let mut disposition=if options.dry{crate::daily_complete::StepDisposition::Preview}else if !options.writes(){crate::daily_complete::StepDisposition::ConfiguredNoAction}else{crate::daily_complete::StepDisposition::AlreadySatisfied};
        loop{
            let(before,packets,reads,collected)=terminal;
            let Some(plan)=before.plan(options,&progress).map_err(|_|Cause::InvalidPacket)?else{report.daily=NativeDailyHeavenFacts::capture(invocation,&before,&packets,&reads,&mut report.terminals,disposition)?;break;};
            if plan.cost!=0{return Err(Cause::ScopeChanged);}let owner=HeavenOwner(Arc::new(OriginalHeaven{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,policy:None,
                plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            self.heaven.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
            #[cfg(all(test,windows))]test_point("before-journal-create",&owner);
            invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.reserve_heaven(&owner,||self.heaven_final(&owner,false).map_err(|e|e.to_string())).map_err(|reason| { eprintln!("[heaven-reserve] {reason} collected_ms={} selected_ms={}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis()); Cause::ScopeChanged })?;
            let permit=Arc::new(Mutex::new(permit));self.heaven.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.heaven_final(&owner,false).map_err(|e|e.to_string())).map_err(|reason| { eprintln!("[heaven-handed] {reason} collected_ms={} selected_ms={}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis()); Cause::ScopeChanged })?;
            #[cfg(all(test,windows))]test_point("after-handed",&owner);
            let replies=self.heaven_query(owner.plan().command(),owner.plan().values()).await?;if replies.len()!=1{return Err(Cause::ScopeChanged);}
            let after_tuple=self.heaven_snapshot().await?;let(after,after_packets,after_reads,after_at)=&after_tuple;let cursor=self.sequence;
            let state=self.heaven.as_ref().ok_or(Cause::ScopeChanged)?;let floor=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence;
            let history=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=domain::delivered(&self.codec,owner.snapshot(),after,owner.plan(),&replies[0],&history,floor).map_err(|_|Cause::ScopeChanged)?;

            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,after_packets,after_reads,facts.clone(),||{
                self.heaven_check(false,false,true).map_err(|e|e.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60){return Err("Original heaven postread changed".into());}Ok(())
            }).map_err(|_|Cause::ScopeChanged)?;
            report.retain_for(&owner,&facts);report.last=Some(after.evidence());
            report.terminals.push(NativeTerminal{owner:owner.clone(),permit:permit.clone(),history,after:after_packets.clone(),reads:after_reads.clone()});
            {let state=self.heaven.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;}
            if facts["rejected"]==true{report.daily=NativeDailyHeavenFacts::capture(invocation,after,after_packets,after_reads,&mut report.terminals,crate::daily_complete::StepDisposition::ExplicitRejection)?;report.stopped=Some("天界副本明确拒绝，未重发".into());break;}
            progress.claims+=facts["claims"].as_u64().ok_or(Cause::InvalidPacket)? as u32;progress.progress+=facts["progressClaims"].as_u64().ok_or(Cause::InvalidPacket)? as u32;
            progress.draws+=facts["draws"].as_u64().ok_or(Cause::InvalidPacket)? as u32;progress.sweeps+=facts["sweeps"].as_u64().ok_or(Cause::InvalidPacket)? as u32;
            if owner.plan().phase==domain::Phase::Draw{progress.groups.insert(owner.plan().group);}disposition=crate::daily_complete::StepDisposition::Confirmed;terminal=after_tuple;
        }
        Ok(())
    }
    pub(in crate::transport) async fn heaven_message(&mut self,message:HeavenMessage)->bool {
        let HeavenMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.bossrealm.is_some()||self.endless2.is_some()||self.stonedun_battle.is_active()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some()||self.stargod_send.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.heaven=Some(HeavenState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=HeavenReport::default();let result=Box::pin(self.heaven_owned(&invocation,&mut report)).await;
        let mut entered=false;
        if let Some(state)=&self.heaven {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if entered && result.is_err() && owner.plan().cost==0 {
                report.interrupted_command=Some(owner.plan().command());
            }
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_heaven(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            if facts["partial"]==true {report.pending=true;}report.retain_for(owner,&facts);report.last=Some(last);
                            if let Ok(Some((history,after,reads)))=original.confirmed_parts_original(){if !report.terminals.iter().any(|terminal|terminal.owner.attempt()==owner.attempt()){
                                report.terminals.push(NativeTerminal{owner:owner.clone(),permit:Arc::new(Mutex::new(original)),history,after,reads});}}

                        },
                        Ok(None) if !entered=>{if original.not_sent().is_err() {report.pending=true;}},
                        _=>report.pending=true,
                    },
                    Ok(None) if !entered=>{},
                    _=>report.pending=true,
                }
            }
        }}
        if result.is_err()&&report.daily.is_none()&&!report.pending&&!report.terminals.is_empty(){
            let last=report.terminals.last().ok_or(Cause::ScopeChanged).and_then(|terminal|domain::native_snapshot(&self.codec,invocation.admission.role(),&terminal.after,&terminal.reads)
                .map(|(snapshot,_)|(snapshot,terminal.after.clone(),terminal.reads.clone())).map_err(|_|Cause::ScopeChanged));
            if let Ok((snapshot,packets,reads))=last{report.daily=NativeDailyHeavenFacts::capture_original(&invocation,&snapshot,&packets,&reads,&mut report.terminals,crate::daily_complete::StepDisposition::ReadFailed).ok().flatten();}
        }
        if let Err(cause)=result{if report.daily.is_none()&&!report.pending&&report.facts.is_empty(){if let Some(state)=self.heaven.as_ref(){report.daily=NativeDailyHeavenFacts::before_write_failure(&invocation,state,cause).ok().flatten();}}}
        if let Err(cause)=result {
            #[cfg(all(test,windows))]
            eprintln!("[heaven-refusal] point=owning-result cause={cause:?} entered={entered} pending={} used={} query={:?} native_age_ms={:?}",report.pending,report.used,self.heaven.as_ref().and_then(|state|state.query.as_ref()).map(|query|(query.command,query.floor,query.replies.len(),query.written,query.began.elapsed().as_millis())),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_millis()));
            let state=self.heaven.as_ref();
            let stage=state.and_then(|s|s.query.as_ref()).map(|q|format!("请求 {}",q.command))
                .or_else(||state.and_then(|s|s.reads.last().map(|r|format!("读取 {} 后（{} 次查询）",r.command,s.reads.len()))))
                .unwrap_or_else(||"准备".into());
            report.stopped=Some(format!("{stage}：{cause}"));
        }
        let unfinished_query=self.heaven.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=!self.buffer.is_empty()||(entered&&self.heaven.as_ref().is_some_and(|state|state.failure.is_some()));
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.heaven=None;let _=reply.send(Ok(report));fatal
    }
}

#[cfg(all(test,windows))]
thread_local! {static COMMIT_HEAVEN:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    COMMIT_HEAVEN.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_HEAVEN.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='heaven_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM heaven_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target {let hook=COMMIT_HEAVEN.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl HeavenReport{fn retain_for(&mut self,owner:&HeavenOwner,facts:&Value){if !self.confirmed_attempts.insert(owner.attempt()){return;}self.facts.push(facts.clone());self.used+=facts["done"].as_u64().unwrap_or(0) as u32;self.claims+=facts["claims"].as_u64().unwrap_or(0) as u32;
 self.progress_claims+=facts["progressClaims"].as_u64().unwrap_or(0) as u32;self.draws+=facts["draws"].as_u64().unwrap_or(0) as u32;self.sweeps+=facts["sweeps"].as_u64().unwrap_or(0) as u32;}}

impl Actor {pub(in crate::transport) fn heaven_socket_entering(&mut self,command:u16)->Result<(),Failure> {if command==25215&&self.additional_play.is_some(){return Ok(());}
 self.pass_refuse_active_heaven_conflict25231(command)?;
 if command==25231&&self.heaven.is_none(){return self.pass_shared_heaven_socket25231();}
 if heaven_mutates(command)&&self.heaven.as_ref().and_then(|state|state.owner.as_ref()).is_none(){return Err(Cause::ScopeChanged.into());}
 Ok(())
}

    pub(in crate::transport) fn heaven_enter_native_wire(&mut self,command:u16,guard:Option<&crate::economic::bossrealm::BossrealmSocketGuard>)->Result<(),Failure>{
        if !heaven_mutates(command)||self.heaven.is_none(){return Ok(());}
        let owner=self.heaven.as_ref().and_then(|state|state.owner.clone()).ok_or(Cause::ScopeChanged)?;
        if guard.is_none()||owner.plan().command()!=command {return Err(Cause::ScopeChanged.into());}
        #[cfg(all(test,windows))]test_point("at-socket-enter",&owner);
        self.heaven_final(&owner,true).map_err(Failure::from)?;
        // The journal remains locked until write_all returns. Before this
        // point any refusal proves nothing reached the socket.
        owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|Cause::ScopeChanged)?;
        Ok(())
    }
}

struct NativeTerminal {owner:HeavenOwner,permit:Arc<Mutex<HeavenPermit>>,history:Vec<Packet>,after:Vec<Packet>,reads:Vec<domain::Read>}
/// Only the actual producer above constructs this opaque same-owner terminal.
pub(crate) struct NativeDailyHeavenFacts {step:Arc<crate::daily_complete::DailyStep>,admission:HeavenAdmission,
    terminal:Option<domain::Snapshot>,packets:Vec<Packet>,reads:Vec<domain::Read>,terminals:Vec<NativeTerminal>,at:i64,
    disposition:crate::daily_complete::StepDisposition,failure:Option<Cause>,not_sent:Option<(HeavenOwner,Option<HeavenPermit>)>}
impl NativeDailyHeavenFacts {
    fn capture(invocation:&Arc<Invocation>,snapshot:&domain::Snapshot,packets:&[Packet],reads:&[domain::Read],terminals:&mut Vec<NativeTerminal>,disposition:crate::daily_complete::StepDisposition)->Result<Option<Self>,Cause>{
        Self::capture_bound(invocation,snapshot,packets,reads,terminals,disposition,true)
    }
    fn capture_original(invocation:&Arc<Invocation>,snapshot:&domain::Snapshot,packets:&[Packet],reads:&[domain::Read],terminals:&mut Vec<NativeTerminal>,disposition:crate::daily_complete::StepDisposition)->Result<Option<Self>,Cause>{
        Self::capture_bound(invocation,snapshot,packets,reads,terminals,disposition,false)
    }
    fn capture_bound(invocation:&Arc<Invocation>,snapshot:&domain::Snapshot,packets:&[Packet],reads:&[domain::Read],terminals:&mut Vec<NativeTerminal>,disposition:crate::daily_complete::StepDisposition,current:bool)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};
        invocation.original().map_err(|_|Cause::ScopeChanged)?;step.read_original(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;
        if current{invocation.current().map_err(|_|Cause::ScopeChanged)?;step.read_current(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;}
        let at=i64::from(snapshot.now);step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        for terminal in terminals.iter() {terminal.owner.original().map_err(|_|Cause::ScopeChanged)?;
            if !terminal.permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}}
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:Some(snapshot.clone()),packets:packets.to_vec(),reads:reads.to_vec(),terminals:std::mem::take(terminals),at,disposition,failure:None,not_sent:None}))
    }
    fn before_write_failure(invocation:&Arc<Invocation>,state:&HeavenState,cause:Cause)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.original().map_err(|_|Cause::ScopeChanged)?;
        step.read_original(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;let at=step.started_at();step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        let not_sent=if let Some(owner)=&state.owner{
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.recover_heaven(owner).map_err(|_|Cause::ScopeChanged)?;
            if let Some(permit)=&permit{if !permit.not_sent_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}}
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;Some((owner.clone(),permit))
        }else{if state.permit.is_some(){return Err(Cause::ScopeChanged);}None};
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:None,packets:state.frames.clone(),reads:state.reads.clone(),terminals:Vec::new(),at,
            disposition:crate::daily_complete::StepDisposition::ReadFailed,failure:Some(cause),not_sent}))
    }
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="heaven"||step.nonce()!=self.admission.nonce(){return Err("Foreign original Heaven DAILY step".into());}
        step.read_original(self.admission.nonce())?;self.admission.original()?;step.check_native_time(self.at)?;
        let Some(terminal)=&self.terminal else{
            if self.disposition==crate::daily_complete::StepDisposition::AlreadySatisfied {
                if self.failure.is_some() || self.not_sent.is_some() || !self.terminals.is_empty()
                    || domain::daily_empty_at(Codec::bundled().map_err(|e|e.to_string())?,
                        &self.packets,&self.reads,self.admission.options())?.map(i64::from)!=Some(self.at) {
                    return Err("天界副本可用奖励或次数复核不一致".into());
                }
                return Ok(());
            }
            if self.failure.is_none()||!self.terminals.is_empty()||self.disposition!=crate::daily_complete::StepDisposition::ReadFailed{return Err("Invalid Heaven read failure fact".into());}
            if let Some((owner,permit))=&self.not_sent{owner.never_entered()?;
                if let Some(permit)=permit{if !permit.not_sent_original().map_err(|e|e.to_string())?{return Err("Original Heaven not_sent changed".into());}}
                else{let role=owner.admission().role();let identity=owner.admission().identity()?;let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                    if journal.recover_heaven(owner).map_err(|e|e.to_string())?.is_some(){return Err("Original Heaven no-attempt proof changed".into());}}}
            // Invalid raw bytes may be the reason this read failed. They remain
            // private failure evidence, never a terminal resource/sender proof.
            if self.failure!=Some(Cause::InvalidPacket){for packet in &self.packets{crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|e|e.to_string())?,packet).map_err(|e|e.to_string())?;}}return Ok(());
        };
        if self.failure.is_some()||self.not_sent.is_some(){return Err("Invalid Heaven terminal/failure combination".into());}
        let (actual,time)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&self.packets,&self.reads)?;
        if &actual!=terminal||i64::from(time)!=self.at{return Err("Original Heaven DAILY terminal changed".into());}
        for terminal in &self.terminals{
            terminal.owner.original()?;let permit=terminal.permit.lock().map_err(|_|"Original Heaven receipt poisoned")?;
            if !permit.terminal_original().map_err(|e|e.to_string())?{return Err("Original Heaven receipt not terminal".into());}
            let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&terminal.after,&terminal.reads)?;
            let ack=terminal.history.iter().find(|p|p.command==terminal.owner.plan().command()).ok_or("Original Heaven ACK missing")?;
            domain::delivered(Codec::bundled().map_err(|e|e.to_string())?,terminal.owner.snapshot(),&after,terminal.owner.plan(),ack,&terminal.history,
                terminal.owner.packets().last().ok_or("Original Heaven before missing")?.sequence)?;
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn pending(&self)->bool{false}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{self.disposition.clone()}
}

impl Actor {
    pub(in crate::transport) fn heaven_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.heaven.as_ref() else{return Ok(None);};
        if !matches!(command,25215|25231|25217|25208){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("before-socket-enter",&owner);
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("heaven-lease-before-lock",owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("heaven-lease-before-lock",owner.path());
        // The guard replays the journal under its writer lock. The Actor
        // checks the full live source once more, still under this same lock.
        let guard=journal.bossrealm_foreign_socket_guard(||owner.original(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        Ok(Some(guard))
    }
}
