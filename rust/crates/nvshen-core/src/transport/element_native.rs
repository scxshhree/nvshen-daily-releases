//! One sealed original element invocation on the existing Actor/socket.
use super::*;
use crate::{element as domain,economic::{Journal,element::ElementPermit},
    login::service::element::ElementAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type ElementHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<ElementHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&ElementOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

#[path="element_immutable_protocol.rs"]
mod immutable_protocol;
#[cfg(all(test,windows))]
#[path="element_costs.rs"]
pub(crate) mod costs;
#[cfg(all(test,windows))]
pub(crate) fn cost235(label:&'static str)->Option<costs::Span>{costs::span(label)}

struct Invocation {admission:ElementAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody,
    #[cfg(all(test,windows))] cost:std::sync::Arc<costs::Stats>}
impl Invocation {
    fn original(&self)->Result<(),String> {
        #[cfg(all(test,windows))] let _scope=costs::Scope::enter(self.cost.clone());
        #[cfg(all(test,windows))] let _cost=cost235("invocation.original");
        self.admission.original()?;self.journal.original()?;
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))] let _scope=costs::Scope::enter(self.cost.clone());
        #[cfg(all(test,windows))] let _cost=cost235("invocation.current");
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original element caller ended".into());}
        // Both current checks also validate their original custody.
        self.admission.current()?;self.journal.current()?;
        Ok(())
    }
}
struct OriginalElement {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,policy:Option<crate::spending::Policy>,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct ElementOwner(Arc<OriginalElement>);
impl ElementOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Element wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&ElementAdmission {&self.0.invocation.admission}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct ElementState {invocation:Arc<Invocation>,protocol:immutable_protocol::Original,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<ElementOwner>,permit:Option<Arc<Mutex<ElementPermit>>>,controls:std::collections::VecDeque<(u64,u16)>,
    control:Option<(u64,u16,Instant,Option<domain::Control>)>,pending:std::collections::BTreeMap<u16,u64>,initialized:Option<u64>,skipped:bool,settlement:Option<Packet>,control_records:Vec<domain::Control>,attempts:Vec<u16>}
impl ElementState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102) {return Err(Cause::ScopeChanged);}
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),1199|25000|10500|10501|10502|10503|11025|11000|11211|20030|25001|25002|25003=>Some(packet.command),_=>None};
            if let Some(command)=related {
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505|11025|11000)&&query.replies.iter().any(|old|old.command==packet.command)
                    ||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|old|old.command==command) {return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if matches!(packet.command,10510..=10512)&&self.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
            if matches!(packet.command,25001|25002|25003) {
                if self.owner.as_ref().is_none_or(|owner|owner.plan().command()!=packet.command) {return Err(Cause::ScopeChanged);}
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            if matches!(packet.command,20001|20028|20062|20013|20027|20020|20002|20004|20006) {
                let owner=self.owner.as_ref().filter(|o|o.0.wire.load(Ordering::SeqCst)==2&&o.plan().phase==domain::Phase::Fight).ok_or(Cause::ScopeChanged)?;
                let value=packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                if matches!(packet.command,20001|20028|20062) {
                    let floor=self.pending.remove(&packet.command).ok_or(Cause::ScopeChanged)?;
                    if packet.sequence<=floor||value["code"]!=1 {return Err(Cause::ScopeChanged);}
                }else{
                    if value["combat_type"]!=25||self.settlement.is_some(){return Err(Cause::ScopeChanged);}
                    let command=match packet.command {
                        20013|20027|20020=>{if self.initialized.replace(packet.sequence).is_some()&&owner.admission().options().skip{return Err(Cause::ScopeChanged);}Some(if packet.command==20013{20028}else{20001})},
                        20002=>{if self.initialized.is_none(){return Err(Cause::ScopeChanged);}if owner.admission().options().skip {if self.skipped{None}else{self.skipped=true;Some(20062)}}else{Some(20019)}},
                        20004=>{if self.initialized.is_none(){return Err(Cause::ScopeChanged);}if owner.admission().options().skip{None}else{Some(20005)}},
                        20006=>{if self.initialized.is_none()||!self.pending.is_empty()||!self.controls.is_empty()||self.control.is_some(){return Err(Cause::ScopeChanged);}self.settlement=Some(packet.clone());None},_=>None};
                    if let Some(command)=command {if self.controls.len()>=256{return Err(Cause::ScopeChanged);}self.controls.push_back((packet.sequence,command));}
                }
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct ElementMessage {admission:ElementAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<ElementReport,Error>>,live:Arc<AtomicBool>}
impl ElementMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct ElementReport {pub(crate) used:u32,pub(crate) fights:u32,pub(crate) sweeps:u32,pub(crate) bought:u32,pub(crate) gold:u32,pub(crate) red_gold:u32,pub(crate) temple:u32,pub(crate) initial:Option<Value>,pub(crate) attempted:Vec<u16>,pub(crate) daily:Option<NativeDailyElementFacts>,terminals:Vec<NativeTerminal>,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>}
impl Session {
    pub(crate) async fn run_element(&self,admission:ElementAdmission,cancel:&CancellationToken)->Result<ElementReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Element(Box::new(ElementMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn element_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        self.element_check_inner(control,refresh,drain,true)
    }
    // Only preparation and polling for read-only queries use this path. The
    // actual send (under the account lock) and completed snapshot still
    // revalidate the original files, not just the retained invocation.
    fn element_read_poll(&mut self,refresh:bool,drain:bool)->Result<(),Cause> {
        self.element_check_inner(false,refresh,drain,false)
    }
    fn element_check_inner(&mut self,control:bool,refresh:bool,drain:bool,full:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))] let _scope=self.element.as_ref().map(|state|costs::Scope::enter(state.invocation.cost.clone()));
        #[cfg(all(test,windows))] let _cost=cost235("actor.check");
        if let Some(state)=&self.element {state.protocol.current(&self.codec)?;}
        else {immutable_protocol::validate(&self.codec)?;}

        let state=self.element.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        let mutating=control||state.control.is_some()||state.query.as_ref().is_some_and(|query|
            matches!(query.command,25001|25002|25003));
        if !full&&mutating{return Err(Cause::ScopeChanged);}
        let bracket=full&&(mutating||drain);
        if bracket {invocation.current().map_err(|_|Cause::ScopeChanged)?;}
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.element.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        if full&&!bracket {invocation.current().map_err(|_|Cause::ScopeChanged)?;}
        if !full {
            invocation.original().map_err(|_|Cause::ScopeChanged)?;
            invocation.admission.live().map_err(|_|Cause::ScopeChanged)?;
        }
        invocation.admission.clock_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh).map_err(|cause|{
                #[cfg(all(test,windows))] eprintln!("[element-check-bx] owner=admission.check_actor cause={cause:?} control={control} refresh={refresh} native_age_ms={:?} query={:?}",self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_millis()),self.element.as_ref().and_then(|state|state.query.as_ref().map(|query|query.command)));
                cause
            })?;
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        if bracket {invocation.current().map_err(|_|Cause::ScopeChanged)?;}
        Ok(())
    }
    fn element_final(&mut self,owner:&ElementOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|_|Cause::ScopeChanged)?;self.element_check(true,false,true)?;
        let now=owner.admission().native_now_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;if !owner.plan().clock_valid(now) {return Err(Cause::ScopeChanged);}
        let state=self.element.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {
            #[cfg(all(test,windows))] eprintln!("[element-final-r2] collected_ms={} selected_ms={} cursor={} expected_cursor={:?} buffer_bytes={} wire={} own_output={own_output}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis(),self.sequence,owner.0.packets.last().map(|packet|packet.sequence),self.buffer.len(),owner.0.wire.load(Ordering::SeqCst));
            return Err(Cause::ScopeChanged);
        }
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn element_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.element else{if matches!(command,25001|25002|25003){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        if self.codec.schema.send.get(&command.to_string())!=Codec::bundled().map_err(|_|Failure::from(Cause::InvalidPacket))?.schema.send.get(&command.to_string()){return Err(Cause::InvalidPacket.into());}
        if let Some((_,held,end,_))=&state.control {if *held!=command||!body.is_empty()||Instant::now()>=*end{return Err(Cause::ScopeChanged.into());}
            let admission=state.invocation.admission.clone();self.element_check(true,false,true).map_err(Failure::from)?;
            return admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));}
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if matches!(command,25001|25002|25003) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            self.element_final(&owner,false).map_err(Failure::from)?;
            admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
        } else {
            self.element_read_poll(command==1199,false).map_err(Failure::from)?;
            admission.read_send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
        }
    }
    pub(in crate::transport) fn element_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.element else{return Ok(None);};
        let control=if let Some((_,held,end,record))=&state.control{
            if *held!=command||!body.is_empty()||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}true
        }else{let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written{return Err(Cause::ScopeChanged.into());}matches!(command,25001|25002|25003)};
        state.invocation.admission.signing_time_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }
    pub(in crate::transport) fn element_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.element else{return Ok(());};
        if let Some((trigger,held,end,record))=&state.control {if *held!=command||!body.is_empty()||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}
            let trigger=*trigger;self.element_check(true,false,true).map_err(Failure::from)?;
            let proof=domain::Control{trigger,command,floor,through:floor,body:body.to_vec(),wire:wire.to_vec()};
            let state=self.element.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let packet=state.frames.iter().find(|packet|packet.sequence==trigger).cloned().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_wire(&proof,&packet,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let control=self.element.as_mut().and_then(|s|s.control.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            control.3=Some(proof);return Ok(());}
        if matches!(command,25001|25002|25003) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.element_final(&owner,true).map_err(Failure::from)?;
        }else {self.element_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.element.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn element_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.element else{return Ok(());};
        if let Some((_,held,end,record))=state.control.take(){if held!=command||Instant::now()>=end{return Err(Cause::ScopeChanged.into());}let record=record.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            let permit=state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            let mut permit=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?;
            permit.control_written(&record,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            permit.control_current(&record,true,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            if matches!(command,20001|20028|20062)&&state.pending.insert(command,record.floor).is_some(){return Err(Cause::ScopeChanged.into());}state.control_records.push(record);return Ok(());}
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if matches!(command,25001|25002|25003)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn element_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let invocation=self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
        if invocation.admission.daily().is_some() && self.element.as_ref().is_some_and(|s|s.reads.is_empty()) {
            self.element_read_poll(true,false)?;
            self.wait_daily_clock(sampled,invocation.admission.deadline()?,&invocation.cancel).await?;
            return self.element_read_poll(true,true);
        }
        let end=(sampled+Duration::from_secs(1)).min(self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.element_read_poll(true,true)?;let invocation=self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.element_read_poll(true,true)
    }
    async fn element_snapshot_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause>{
        self.element_query_bounded(command,values,None,true).await
    }
    async fn element_query_bounded(&mut self,command:u16,values:Value,bound:Option<Instant>,snapshot_read:bool)->Result<Vec<Packet>,Cause> {
        if !matches!(command,1199|10300|10500|10501|10502|10503|11025|11000|11211|20030|25000|25001|25002|25003) {return Err(Cause::ScopeChanged);}
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(Cause::InvalidPacket);}
        if !matches!(command,25001|25002|25003|11211)&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        let mutating=matches!(command,25001|25002|25003);
        if snapshot_read&&mutating{return Err(Cause::ScopeChanged);}
        if mutating {self.element_check(true,false,true)?;}
        else {self.element_read_poll(command==1199,true)?;}
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.element.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let end=(began+Duration::from_secs(if matches!(command,11025|11000){10}else if command==20030{3}else{6})).min(invocation.admission.deadline()?);let end=bound.map_or(end,|bound|end.min(bound));if began>=end{return Err(Cause::Timeout);}
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None});
        let stop=self.stop.clone();
        if matches!(command,10500..=10503) {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            if snapshot_read {self.element_read_poll(false,true)?;}else{self.element_check(false,false,true)?;}
            let query=self.element.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            #[cfg(all(test,windows))]
            if command==11025 {
                let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(point,_)|*point=="primary-roster-sent"){slot.take()}else{None}});
                if let Some((_,hook))=hook {hook(invocation.admission.cancel().clone());}
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            let quiet=Duration::from_millis(if matches!(command,11025|11000){600}else{250});
            loop {
                let query=self.element.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                let ready=expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                let expired=Instant::now()>=end;
                let complete=ready&&self.buffer.is_empty()&&last.is_some_and(|at:Instant|Instant::now()>=at+quiet&&at+quiet<=end);
                if expired||complete {
                    let absent_primary=expired&&command==11025&&query.written&&query.wire.is_some()
                        &&query.replies.is_empty()&&self.buffer.is_empty();
                    if !complete&&!absent_primary {return Err(Cause::Timeout);}
                    // A complete primary timeout is a read outcome. Retain the
                    // original raw request and end its window before fallback.
                    // refresh=true admits only the original 1199 read precheck;
                    // it does not create a new clock or extend the scope.
                    if snapshot_read {self.element_read_poll(absent_primary,true)?;}
                    else {self.element_check(false,absent_primary,true)?;}
                    break;
                }
                if mutating {self.element_check(false,false,false)?;}
                else {self.element_read_poll(command==1199&&!ready,false)?;}
                let due=if ready&&self.buffer.is_empty(){last.ok_or(Cause::ScopeChanged)?+quiet}else{end};
                let input=self.stonedun_reads.input_counter();
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due.min(end))=>{},
                    value=self.read_actor_observed_packet(&input)=>{
                        let packet=value.map_err(|e|e.cause)?;
                        let received=Instant::now();
                        self.remember_received_at(packet,received).map_err(|e|e.cause)?;
                        last=Some(received);
                    },
                }
            }
        }
        let state=self.element.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !matches!(command,25001|25002|25003) {
            let wire=query.wire.ok_or(Cause::ScopeChanged)?;
            if state.owner.as_ref().is_some_and(|o|o.0.wire.load(Ordering::SeqCst)==2){state.control_records.push(domain::Control{trigger:0,command,floor:query.floor,through:self.sequence,body:query.body.clone(),wire:wire.clone()});}
            state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire,preceding:Vec::new()});}
        Ok(query.replies)
    }
    // A checkpoint is an actual original-Actor 1199 request. Removing it from
    // the top-level business list only groups its full wire/cursor proof under
    // its next original read; all native packets and control records remain.
    async fn element_snapshot_clock(&mut self)->Result<domain::ReadPart,Cause>{
        // This is a real new1199 packet with the existing full quiet/cursor and
        // continuation checks. Waiting for a synthetic one-second turn here
        // consumed material freshness without changing this read's authority.
        self.element_snapshot_query(1199,json!({})).await?;
        #[cfg(all(test,windows))]{
            let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(point,_)|*point=="snapshot-clock-read"){slot.take()}else{None}});
            if let Some((_,hook))=hook{hook(self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.cancel().clone());}
        }
        self.element.as_mut().ok_or(Cause::ScopeChanged)?.reads.pop().ok_or(Cause::ScopeChanged)?
            .into_part().map_err(|_|Cause::ScopeChanged)
    }
    async fn element_snapshot_with(&mut self,command:u16,values:Value,preceding:Vec<domain::ReadPart>)->Result<Vec<Packet>,Cause>{
        let replies=self.element_snapshot_query(command,values).await?;
        let read=self.element.as_mut().ok_or(Cause::ScopeChanged)?.reads.last_mut().ok_or(Cause::ScopeChanged)?;
        if read.command!=command||!read.preceding.is_empty(){return Err(Cause::ScopeChanged);}
        read.preceding=preceding;Ok(replies)
    }
    async fn element_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause> {
        let collected=Instant::now();self.element_clock_turn().await?;
        let floor=self.sequence;let start=self.element.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        self.element_snapshot_query(1199,json!({})).await?;self.element_snapshot_query(25000,json!({})).await?;
        for command in [10500,10501,10502,10503]{self.element_snapshot_query(command,json!({})).await?;}
        let clock=self.element_snapshot_clock().await?;
        let primary=self.element_snapshot_with(11025,json!({}),vec![clock]).await?;
        let mut fresh_collected=None;
        if primary.is_empty() {
            // An absent primary is read-only preparation, not an authorizing
            // fifteen-second snapshot. Retain it and every preceding packet.
            // Obtain a NEW full fresh set of all earlier business observations;
            // durable replay requires exact equality with their prepared values.
            // This is the same original Session/clock lineage, not a new scope.
            let fresh=Instant::now();self.element_snapshot_query(1199,json!({})).await?;
            let beginning=self.element.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
            self.element_snapshot_query(25000,json!({})).await?;
            for command in [10500,10501,10502,10503]{self.element_snapshot_query(command,json!({})).await?;}
            let state=self.element.as_mut().ok_or(Cause::ScopeChanged)?;
            let preceding=state.reads.drain(beginning..).map(|read|read.into_part().map_err(|_|Cause::ScopeChanged)).collect::<Result<Vec<_>,_>>()?;
            self.element_snapshot_with(11000,json!({}),preceding).await?;
            fresh_collected=Some(fresh);
        }
        for temple in 1..=5{
            if temple==1{let clock=self.element_snapshot_clock().await?;self.element_snapshot_with(11211,json!({"type":temple+11}),vec![clock]).await?;}
            else{self.element_snapshot_query(11211,json!({"type":temple+11})).await?;}
        }
        self.element_snapshot_query(20030,json!({})).await?;
        let clock=self.element_snapshot_clock().await?;
        // Original Python rereads complete25000 after roster/formation I/O.
        // This is a real final observation, and replay demands exact equality.
        self.element_snapshot_query(25000,json!({})).await?;
        let final_state=self.element.as_mut().ok_or(Cause::ScopeChanged)?.reads.pop().ok_or(Cause::ScopeChanged)?
            .into_part().map_err(|_|Cause::ScopeChanged)?;
        self.element_snapshot_with(10300,json!({}),vec![clock,final_state]).await?;
        self.element_clock_turn().await?;self.element_snapshot_query(1199,json!({})).await?;
        self.element_check(false,false,true)?;
        let state=self.element.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let (snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|reason|{
            #[cfg(all(test,windows))] eprintln!("[element-check-bx] owner=domain.native_snapshot reason={reason} elapsed_ms={} reads={}",collected.elapsed().as_millis(),reads.len());
            #[cfg(not(all(test,windows)))] let _=reason;
            Cause::ScopeChanged
        })?;
        let authoritative=fresh_collected.unwrap_or(collected);
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||authoritative.elapsed()>=crate::run_scope::live_window(15, 60) {
            #[cfg(all(test,windows))] eprintln!("[element-check-bx] owner=snapshot.day-or-age elapsed_ms={} preparation_elapsed_ms={} reads={}",authoritative.elapsed().as_millis(),collected.elapsed().as_millis(),reads.len());
            return Err(Cause::ScopeChanged);
        }
        Ok((snapshot,packets,reads,authoritative))
    }
    async fn element_owned(&mut self,invocation:&Arc<Invocation>,report:&mut ElementReport)->Result<(),Cause> {
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if invocation.admission.options().writes()&&journal.element_pending().map_err(|_|Cause::ScopeChanged)? {report.pending=true;return Ok(());}
        let options=invocation.admission.options();let mut progress=domain::Progress::default();
        if options.writes() && invocation.admission.daily().is_some() {
            // Warm exploration history before the timed snapshot. The final
            // transaction still checks current records before every write.
            for pending in [Journal::labyrinth_pending, Journal::interstellar_pending] {
                if pending(&journal).map_err(|_|Cause::ScopeChanged)? {
                    return Err(Cause::ScopeChanged);
                }
            }
        }
        let mut terminal=self.element_snapshot().await?;report.initial=Some(terminal.0.evidence());report.last=Some(terminal.0.evidence());
        let mut terminal_state=crate::daily_complete::StepDisposition::AlreadySatisfied;
        if options.dry{terminal_state=crate::daily_complete::StepDisposition::Preview;}
        else if !options.writes(){terminal_state=crate::daily_complete::StepDisposition::ConfiguredNoAction;}
        loop {
            let (before,packets,reads,collected)=terminal;
            let Some(plan)=before.plan(options,&progress).map_err(|_|Cause::InvalidPacket)? else{
                report.daily=NativeDailyElementFacts::capture(invocation,&before,&packets,&reads,&mut report.terminals,terminal_state)?;break;};
            let policy=if plan.cost>0{Some(invocation.admission.policy().map_err(|_|Cause::ScopeChanged)?)}else{None};
            if let Some(policy)=&policy{let balance=before.balance(&plan).map_err(|_|Cause::ScopeChanged)?;
                if policy.day_limit<u64::from(plan.cost)||policy.categories[plan.category()]<u64::from(plan.cost)
                    ||u64::from(balance)<policy.reserve.checked_add(u64::from(plan.cost)).ok_or(Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}}
            let owner=ElementOwner(Arc::new(OriginalElement{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,policy,
                plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            {let state=self.element.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=Some(owner.clone());state.controls.clear();state.control_records.clear();state.pending.clear();state.initialized=None;state.skipped=false;state.settlement=None;}
            #[cfg(all(test,windows))]test_point("before-journal-create",&owner);
            invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.reserve_element(&owner,||self.element_final(&owner,false).map_err(|e|e.to_string())).map_err(|reason| { eprintln!("[element-reserve] {reason} collected_ms={} selected_ms={}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis()); Cause::ScopeChanged })?;
            let permit=Arc::new(Mutex::new(permit));self.element.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.element_final(&owner,false).map_err(|e|e.to_string())).map_err(|reason| { eprintln!("[element-handed] {reason} collected_ms={} selected_ms={}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis()); Cause::ScopeChanged })?;
            #[cfg(all(test,windows))]test_point("after-handed",&owner);
            let replies=self.element_query_bounded(owner.plan().command(),owner.plan().values(),None,false).await?;
            if replies.len()!=1{return Err(Cause::ScopeChanged);}let code=replies[0].data.as_ref().and_then(|v|v["code"].as_u64()).ok_or(Cause::InvalidPacket)?;
            if owner.plan().phase==domain::Phase::Fight&&code==1{self.element_battle().await?;}
            let after_tuple=self.element_snapshot().await?;let (after,after_packets,after_reads,after_at)=&after_tuple;
            let cursor=self.sequence;let state=self.element.as_ref().ok_or(Cause::ScopeChanged)?;let controls=state.control_records.clone();
            let floor=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence;let history=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=domain::delivered(&self.codec,owner.snapshot(),after,owner.plan(),&replies[0],&history,floor,&controls,options.skip,after_reads,owner.reads()).map_err(|_|Cause::ScopeChanged)?;
            report.retain(&facts);report.last=Some(after.evidence());report.facts.push(facts.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,after_packets,after_reads,&controls,facts.clone(),||{
                self.element_check(false,false,true).map_err(|e|e.to_string())?;if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60){return Err("Original element postread changed".into());}invocation.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            report.terminals.push(NativeTerminal{owner:owner.clone(),permit:permit.clone(),history,after:after_packets.clone(),reads:after_reads.clone(),controls});
            {let state=self.element.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;}
            if facts["rejected"]==true||facts["actualLoss"]==true{
                let disposition=if facts["rejected"]==true{crate::daily_complete::StepDisposition::ExplicitRejection}else{crate::daily_complete::StepDisposition::ReadFailed};
                report.daily=NativeDailyElementFacts::capture(invocation,after,after_packets,after_reads,&mut report.terminals,disposition)?;report.stopped=Some(if facts["actualLoss"]==true{"陣營秘境实际战败，已保留前缀，未重打"}else{"陣營秘境明确拒绝，未重发"}.into());break;
            }
            progress.fights+=facts["fights"].as_u64().ok_or(Cause::InvalidPacket)? as u32;
            progress.sweeps+=facts["sweeps"].as_u64().ok_or(Cause::InvalidPacket)? as u32;
            progress.bought+=facts["bought"].as_u64().ok_or(Cause::InvalidPacket)? as u32;
            if owner.plan().phase!=domain::Phase::Buy{progress.visited.insert(owner.plan().temple);}
            terminal_state=crate::daily_complete::StepDisposition::Confirmed;terminal=after_tuple;
        }
        Ok(())
    }
    pub(in crate::transport) async fn element_message(&mut self,message:ElementMessage)->bool {
        let ElementMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.bossrealm.is_some()||self.endless2.is_some()||self.stonedun_battle.is_active()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some()||self.stargod_send.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,
                #[cfg(all(test,windows))] cost:std::sync::Arc::new(costs::Stats::default())}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.element=Some(ElementState {invocation:invocation.clone(),protocol:immutable_protocol::Original::capture(self.codec.clone()),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None,controls:std::collections::VecDeque::new(),control:None,pending:std::collections::BTreeMap::new(),initialized:None,skipped:false,settlement:None,control_records:Vec::new(),attempts:Vec::new()});
        let mut report=ElementReport::default();let result=Box::pin(self.element_owned(&invocation,&mut report)).await;
        #[cfg(all(test,windows))]
        if let Err(cause)=&result {eprintln!("[element-stage-bw] cause={cause:?} initial={} has_owner={} has_permit={} query={:?} failure={:?} reads={:?}",report.initial.is_some(),self.element.as_ref().is_some_and(|s|s.owner.is_some()),self.element.as_ref().is_some_and(|s|s.permit.is_some()),self.element.as_ref().and_then(|s|s.query.as_ref().map(|q|q.command)),self.element.as_ref().and_then(|s|s.failure),self.element.as_ref().map(|s|s.reads.iter().map(|r|(r.command,r.floor,r.through)).collect::<Vec<_>>()));}
        let mut entered=false;
        if let Some(state)=&self.element {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_element(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            if facts["partial"]==true {report.pending=true;}if !report.facts.iter().any(|known|known==&facts) {report.retain(&facts);report.facts.push(facts);}report.last=Some(last);
                            if let Ok(Some((history,after,reads,controls)))=original.confirmed_parts_original(){
                                if !report.terminals.iter().any(|terminal|terminal.owner.attempt()==owner.attempt()){
                                    report.terminals.push(NativeTerminal{owner:owner.clone(),permit:Arc::new(Mutex::new(original)),history,after,reads,controls});
                                }
                            }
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
            let last=report.terminals.last().ok_or(Cause::ScopeChanged).and_then(|terminal|{
                domain::native_snapshot(&self.codec,invocation.admission.role(),&terminal.after,&terminal.reads).map(|(snapshot,_)|(snapshot,terminal.after.clone(),terminal.reads.clone())).map_err(|_|Cause::ScopeChanged)
            });
            if let Ok((snapshot,packets,reads))=last{report.daily=NativeDailyElementFacts::capture_original(&invocation,&snapshot,&packets,&reads,&mut report.terminals,crate::daily_complete::StepDisposition::ReadFailed).ok().flatten();}
        }
        if let Err(cause)=result{if report.daily.is_none()&&!report.pending&&report.facts.is_empty(){if let Some(state)=self.element.as_ref(){report.daily=NativeDailyElementFacts::before_write_failure(&invocation,state,cause).ok().flatten();}}}
        if let Err(cause)=result {let state=self.element.as_ref();
            let stage=state.and_then(|s|s.query.as_ref()).map(|q|format!("请求 {}",q.command))
                .or_else(||state.and_then(|s|s.reads.last().map(|r|format!("读取 {} 后（{} 次查询）",r.command,s.reads.len()))))
                .unwrap_or_else(||"准备".into());
            report.stopped=Some(format!("{stage}：{cause}"));}
        report.attempted=self.element.as_ref().map(|s|s.attempts.clone()).unwrap_or_default();report.temple=self.element.as_ref().and_then(|s|s.owner.as_ref()).map(|o|o.plan().temple).or_else(||report.facts.last().and_then(|f|f["temple"].as_u64()).and_then(|t|u32::try_from(t).ok())).unwrap_or(0);
        #[cfg(all(test,windows))]invocation.cost.report();
        let unfinished_query=self.element.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=!self.buffer.is_empty()||(entered&&self.element.as_ref().is_some_and(|state|state.failure.is_some()));
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.element=None;let _=reply.send(Ok(report));fatal
    }
}

#[cfg(all(test,windows))]
thread_local! {static COMMIT_ELEMENT:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    COMMIT_ELEMENT.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_ELEMENT.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='element_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM element_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target||matches!(target,"control_wire"|"control_written")&&state["controls"].as_array().and_then(|values|values.last()).is_some_and(|proof|proof["written"]==(target=="control_written")) {
        let hook=COMMIT_ELEMENT.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();
    }
}

impl ElementReport {fn retain(&mut self,facts:&Value){self.used+=(facts["fights"].as_u64().unwrap_or(0)+facts["sweeps"].as_u64().unwrap_or(0))as u32;self.fights+=facts["fights"].as_u64().unwrap_or(0)as u32;
 self.sweeps+=facts["sweeps"].as_u64().unwrap_or(0)as u32;self.bought+=facts["bought"].as_u64().unwrap_or(0)as u32;self.gold+=facts["goldSpent"].as_u64().unwrap_or(0)as u32;}}

impl Actor {pub(in crate::transport) fn element_socket_entering(&mut self,command:u16)->Result<(),Failure> {
 if !matches!(command,25001|25002|25003) {
    if self.element.as_ref().is_some_and(|state|state.control.is_some()) {
        #[cfg(all(test,windows))] {
            let owner=self.element.as_ref().and_then(|state|state.owner.clone()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            test_point("control-socket-entering",&owner);
        }
        self.element_check(true,false,true).map_err(Failure::from)?;
        let state=self.element.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let (_,held,end,record)=state.control.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let record=record.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let owner=state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if *held!=command||Instant::now()>=*end||record.floor!=self.sequence||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
        let permit=state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_current(record,false,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
    }
    return Ok(());
 }
 let Some(state)=&self.element else{return Ok(());};let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
 #[cfg(all(test,windows))]test_point("before-socket-enter",&owner);
 self.element_final(&owner,true).map_err(Failure::from)?;
 if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}self.element.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.attempts.push(command);Ok(())}}

impl Actor {
    async fn element_battle(&mut self)->Result<(),Cause>{
        let end=(Instant::now()+Duration::from_secs(20)).min(self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        loop {
            // Waiting for a combat response is a receive operation. A pending
            // or fragmented reply is not a changed pre-send snapshot. Each
            // actual control still performs its own drain before sending.
            self.element_check(false,false,false)?;
            if Instant::now()>=end{return Err(Cause::Timeout);}
            let state=self.element.as_ref().ok_or(Cause::ScopeChanged)?;
            if state.settlement.is_some()&&state.pending.is_empty()&&state.controls.is_empty()&&state.control.is_none(){return Ok(());}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh && state.pending.is_empty() && state.controls.is_empty() && self.buffer.is_empty(){
                self.element_query_bounded(1199,json!({}),Some(end),false).await?;continue;
            }
            if let Some((trigger,command))=self.element.as_mut().ok_or(Cause::ScopeChanged)?.controls.pop_front(){
                self.element.as_mut().ok_or(Cause::ScopeChanged)?.control=Some((trigger,command,end,None));
                let invocation=self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();
                tokio::select!{biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    sent=tokio::time::timeout_at(end,self.send(command,&[]))=>sent.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
                }continue;
            }
            let invocation=self.element.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(refresh.min(end)), if refresh>Instant::now()=>{},
                p=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    self.remember(p.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;
                },
            }
        }
    }
}

struct NativeTerminal {owner:ElementOwner,permit:Arc<Mutex<ElementPermit>>,history:Vec<Packet>,after:Vec<Packet>,reads:Vec<domain::Read>,controls:Vec<domain::Control>}
/// Only the actual producer above constructs this opaque same-owner terminal.
pub(crate) struct NativeDailyElementFacts {step:Arc<crate::daily_complete::DailyStep>,admission:ElementAdmission,
    terminal:Option<domain::Snapshot>,packets:Vec<Packet>,reads:Vec<domain::Read>,terminals:Vec<NativeTerminal>,at:i64,
    disposition:crate::daily_complete::StepDisposition,failure:Option<Cause>,not_sent:Option<(ElementOwner,ElementPermit)>,unreserved:Option<ElementOwner>}
impl NativeDailyElementFacts {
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
        let at=i64::from(snapshot.time);step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        for terminal in terminals.iter() {terminal.owner.original().map_err(|_|Cause::ScopeChanged)?;
            if !terminal.permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}}
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:Some(snapshot.clone()),packets:packets.to_vec(),reads:reads.to_vec(),terminals:std::mem::take(terminals),at,disposition,failure:None,not_sent:None,unreserved:None}))
    }
    fn before_write_failure(invocation:&Arc<Invocation>,state:&ElementState,cause:Cause)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.original().map_err(|_|Cause::ScopeChanged)?;
        step.read_original(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;let at=step.started_at();step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        let mut unreserved=None;
        let not_sent=if let Some(owner)=&state.owner{
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
            match journal.recover_element(owner).map_err(|_|Cause::ScopeChanged)? {
                Some(permit)=>{if !permit.not_sent_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}Some((owner.clone(),permit))},
                None=>{if state.permit.is_some(){return Err(Cause::ScopeChanged);}owner.journal_current().map_err(|_|Cause::ScopeChanged)?;unreserved=Some(owner.clone());None},
            }
        }else{if state.permit.is_some(){return Err(Cause::ScopeChanged);}None};
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:None,packets:state.frames.clone(),reads:state.reads.clone(),terminals:Vec::new(),at,
            disposition:crate::daily_complete::StepDisposition::ReadFailed,failure:Some(cause),not_sent,unreserved}))
    }
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="element"||step.nonce()!=self.admission.nonce(){return Err("Foreign original Element DAILY step".into());}
        step.read_original(self.admission.nonce())?;self.admission.original()?;step.check_native_time(self.at)?;
        let Some(terminal)=&self.terminal else{
            if self.failure.is_none()||!self.terminals.is_empty()||self.disposition!=crate::daily_complete::StepDisposition::ReadFailed{return Err("Invalid Element read failure fact".into());}
            if let Some((owner,permit))=&self.not_sent{owner.never_entered()?;if !permit.not_sent_original().map_err(|e|e.to_string())?{return Err("Original Element not_sent changed".into());}}
            if let Some(owner)=&self.unreserved {
                if self.not_sent.is_some(){return Err("Element failed custody is inconsistent".into());}
                owner.never_entered()?;let role=owner.admission().role();let identity=owner.admission().identity()?;
                let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.recover_element(owner).map_err(|e|e.to_string())?.is_some(){return Err("Original Element pre-reserve attempt changed".into());}
            }
            for packet in &self.packets{crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|e|e.to_string())?,packet).map_err(|e|e.to_string())?;}return Ok(());
        };
        if self.failure.is_some()||self.not_sent.is_some()||self.unreserved.is_some(){return Err("Invalid Element terminal/failure combination".into());}
        let (actual,time)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&self.packets,&self.reads)?;
        if &actual!=terminal||i64::from(time)!=self.at{return Err("Original Element DAILY terminal changed".into());}
        for terminal in &self.terminals{
            terminal.owner.original()?;let permit=terminal.permit.lock().map_err(|_|"Original Element receipt poisoned")?;
            if !permit.terminal_original().map_err(|e|e.to_string())?{return Err("Original Element receipt not terminal".into());}
            let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&terminal.after,&terminal.reads)?;
            let ack=terminal.history.iter().find(|p|p.command==terminal.owner.plan().command()).ok_or("Original Element ACK missing")?;
            domain::delivered(Codec::bundled().map_err(|e|e.to_string())?,terminal.owner.snapshot(),&after,terminal.owner.plan(),ack,&terminal.history,
                terminal.owner.packets().last().ok_or("Original Element before missing")?.sequence,&terminal.controls,self.admission.options().skip,&terminal.reads,terminal.owner.reads())?;
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn pending(&self)->bool{false}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{self.disposition.clone()}
}

impl Actor {
    pub(in crate::transport) fn element_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.element.as_ref() else{return Ok(None);};
        if !matches!(command,25001|25002|25003)&&state.control.as_ref().is_none_or(|(_,held,_,_)|*held!=command){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let control=state.control.as_ref().and_then(|(_,_,_,record)|record.clone());
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point(if state.control.is_some(){"element-control-lease-before-lock"}else{"element-lease-before-lock"},owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point(if state.control.is_some(){"element-control-lease-before-lock"}else{"element-lease-before-lock"},owner.path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body,control.as_ref())).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        if matches!(command,25001|25002|25003){self.element_final(&owner,true).map_err(Failure::from)?;}else{self.element_check(true,false,true).map_err(Failure::from)?;let state=self.element.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let(_,held,end,record)=state.control.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;if *held!=command||Instant::now()>=*end||record.as_ref().is_none_or(|record|record.floor!=self.sequence){return Err(Cause::ScopeChanged.into());}}
        Ok(Some(guard))
    }
}
