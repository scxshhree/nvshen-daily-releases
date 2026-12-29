//! One sealed original guildsecret invocation on the existing Actor/socket.
use super::*;
use crate::{guildsecret as domain,economic::{Journal,guildsecret::GuildsecretPermit},
    login::service::guildsecret::GuildsecretAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type GuildsecretHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static PARTIAL:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};static HOOK:std::cell::RefCell<Option<GuildsecretHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&GuildsecretOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

#[cfg(all(test,windows))]pub(crate) fn partial_next(){PARTIAL.with(|value|assert!(!value.replace(true)));}
#[cfg(all(test,windows))]pub(in crate::transport) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{if matches!(command,26801|26802|26804|26805)&&PARTIAL.with(|value|value.replace(false)){Some(bytes.len()-1)}else{None}}

struct Invocation {admission:GuildsecretAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody}
impl Invocation {
    fn original(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("invocation.original.inclusive");

        self.admission.original()?;self.journal.original()?;
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("invocation.current.inclusive");

        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original guildsecret caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        Ok(())
    }
}
struct OriginalGuildsecret {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,policy:Option<crate::spending::Policy>,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct GuildsecretOwner(Arc<OriginalGuildsecret>);
impl GuildsecretOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()?;if self.plan().phase==domain::Phase::Open{self.snapshot().require_open_unchanged()?;}Ok(())}
    pub(crate) fn current(&self)->Result<(),String> {self.original()?;self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Guildsecret wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&GuildsecretAdmission {&self.0.invocation.admission}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>,last_received:Option<(u64,Instant)>}
pub(in crate::transport) struct GuildsecretState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<GuildsecretOwner>,permit:Option<Arc<Mutex<GuildsecretPermit>>>,controls:std::collections::VecDeque<(u64,u16)>,
    control:Option<(u64,u16,Instant,Option<domain::Control>)>,pending:std::collections::BTreeMap<u16,u64>,initialized:Option<u64>,skipped:bool,settlement:Option<Packet>,battle_window:Option<BattleWindow>,progress_at:Option<Instant>,control_records:Vec<domain::Control>,attempts:Vec<u16>}
impl GuildsecretState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,observed_at:Instant) {
        let received_at=observed_at;
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if let Some(query)=self.query.as_mut().filter(|query|query.written&&packet.sequence>query.floor){query.last_received=Some((packet.sequence,observed_at));}
            if matches!(packet.command,10310|10102) {return Err(Cause::ScopeChanged);}
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),1199|26800|26810|13518|13519|10500|10501|10502|10503|11025|11000|11211|20030|26801|26802|26804|26805=>Some(packet.command),_=>None};
            if let Some(command)=related {
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505|11025|11000)&&query.replies.iter().any(|old|old.command==packet.command)
                    ||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|old|old.command==command) {return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if matches!(packet.command,10510..=10512)&&self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
            if matches!(packet.command,26801|26802|26804|26805) {
                if self.owner.as_ref().is_none_or(|owner|owner.plan().command()!=packet.command) {return Err(Cause::ScopeChanged);}
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
                if packet.command==26802&&packet.data.as_ref().is_some_and(|value|value["flag"]==1){
                    if packet.data.as_ref().is_none_or(|value|value["combat_type"]!=34){return Err(Cause::ScopeChanged);}
                    let owner=self.owner.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.battle_window.is_some(){return Err(Cause::ScopeChanged);}
                    self.battle_window=Some(BattleWindow::accepted(owner.attempt(),packet.sequence,received_at)?);
                }
            }
            if packet.command==26809{
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&owner.plan().phase==domain::Phase::Fight).ok_or(Cause::ScopeChanged)?;
                if self.settlement.is_some()||!self.pending.is_empty()||!self.controls.is_empty()||self.control.is_some()
                    ||!self.frames.iter().any(|packet|packet.command==26802&&packet.data.as_ref().is_some_and(|data|data["flag"]==1&&data["combat_type"]==34))||owner.plan().command()!=26802{return Err(Cause::ScopeChanged);}
                self.settlement=Some(packet.clone());return Ok(());
            }
            if matches!(packet.command,10957|20001|20028|20013|20027|20020|20002|20004|20006) {
                let owner=self.owner.as_ref().filter(|o|o.0.wire.load(Ordering::SeqCst)==2&&o.plan().phase==domain::Phase::Fight).ok_or(Cause::ScopeChanged)?;
                let value=packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                if packet.command==10957{if self.settlement.is_some()||self.controls.len()>=256{return Err(Cause::ScopeChanged);}self.controls.push_back((packet.sequence,10958));}
                else if matches!(packet.command,20001|20028|20062) {
                    let floor=self.pending.remove(&packet.command).ok_or(Cause::ScopeChanged)?;
                    if packet.sequence<=floor||value["code"]!=1 {return Err(Cause::ScopeChanged);}
                }else{
                    if value["combat_type"]!=34||self.settlement.is_some(){return Err(Cause::ScopeChanged);}
                    if matches!(packet.command,20013|20027|20020|20002|20004){self.progress_at=Some(observed_at);}
                    let command=match packet.command {
                        20013|20027|20020=>{if !self.pending.is_empty()||self.controls.iter().any(|(_,command)|*command!=10958)||self.control.as_ref().is_some_and(|(_,command,_,_)|*command!=10958){return Err(Cause::ScopeChanged);}self.initialized=Some(packet.sequence);Some(if packet.command==20013{20028}else{20001})},
                        20002=>{if self.initialized.is_none(){return Err(Cause::ScopeChanged);}Some(20019)},
                        20004=>{if self.initialized.is_none(){return Err(Cause::ScopeChanged);}Some(20005)},
                        _=>None};
                    if let Some(command)=command {if self.controls.len()>=256{return Err(Cause::ScopeChanged);}self.controls.push_back((packet.sequence,command));}
                }
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct GuildsecretMessage {admission:GuildsecretAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<GuildsecretReport,Error>>,live:Arc<AtomicBool>}
impl GuildsecretMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct GuildsecretReport {pub(crate) used:u32,pub(crate) fights:u32,pub(crate) claims:u32,pub(crate) sweeps:u32,pub(crate) opens:u32,pub(crate) gold:u32,pub(crate) red_gold:u32,pub(crate) boss:u32,pub(crate) initial:Option<Value>,pub(crate) attempted:Vec<u16>,pub(crate) daily:Option<NativeDailyGuildsecretFacts>,terminals:Vec<NativeTerminal>,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>}
impl Session {
    pub(crate) async fn run_guildsecret(&self,admission:GuildsecretAdmission,cancel:&CancellationToken)->Result<GuildsecretReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Guildsecret(Box::new(GuildsecretMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn guildsecret_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("actor.check.inclusive");

        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in [1197u16,1199,10300,10301,10302,10305,10500,10501,10502,10503,10504,10505,10510,10511,10512,11025,11000,11211,10957,10958,20001,20002,20004,20005,20006,20013,20019,20020,20027,20028,20030,26800,26801,26802,26803,26804,26805,26809,26810,13518,13519]{
            if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())||self.codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.branch.0",&Cause::InvalidPacket);return Err(Cause::InvalidPacket);}
        }

        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.branch.1",&cause);return Err(cause);}
        if let Some(owner)=&state.owner{let role=self.latest_role.as_ref().and_then(|packet|packet.data.as_ref()).ok_or(Cause::ScopeChanged)?;
            if role["gid"]!=owner.snapshot().guild["gid"]||role["gsrv_id"]!=owner.snapshot().guild["gsrv_id"]{return Err(Cause::ScopeChanged);}}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.branch.2",&Cause::Cancelled);return Err(Cause::Cancelled);}
        invocation.current().map_err(|cause|{#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.invocation.1",&cause);Cause::ScopeChanged})?;
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.branch.3",&Cause::ScopeChanged);return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.branch.4",&cause);return Err(cause);}
        invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh).map_err(|cause|{#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.admission-clock",&cause);cause})?;
        if Instant::now()>=invocation.admission.deadline()? {#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.branch.5",&Cause::ScopeChanged);return Err(Cause::ScopeChanged);}
        invocation.current().map_err(|cause|{#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("check.invocation.2",&cause);Cause::ScopeChanged})
    }
    fn guildsecret_final(&mut self,owner:&GuildsecretOwner,own_output:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("actor.final.inclusive");

        owner.current().map_err(|_|Cause::ScopeChanged)?;self.guildsecret_check(true,false,true)?;
        let now=owner.admission().native_now(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;if !owner.plan().clock_valid(now) {return Err(Cause::ScopeChanged);}
        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=Duration::from_secs(15)||owner.0.selected.elapsed()>=Duration::from_secs(10)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged);}
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn guildsecret_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        if matches!(command,26803|26806|26807|26808|26809){return Err(Cause::ScopeChanged.into());}
        let Some(state)=&self.guildsecret else{if matches!(command,26801|26802|26804|26805){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        if self.codec.schema.send.get(&command.to_string())!=Codec::bundled().map_err(|_|Failure::from(Cause::InvalidPacket))?.schema.send.get(&command.to_string()){return Err(Cause::InvalidPacket.into());}
        if let Some((_,held,end,_))=&state.control {if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?.as_slice()||Instant::now()>=*end{return Err(Cause::ScopeChanged.into());}
            let admission=state.invocation.admission.clone();self.guildsecret_check(true,false,true).map_err(Failure::from)?;
            return admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));}
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if matches!(command,26801|26802|26804|26805) {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.guildsecret_final(&owner,false).map_err(Failure::from)?;}
        else {self.guildsecret_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn guildsecret_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.guildsecret else{return Ok(());};
        if let Some((trigger,held,end,record))=&state.control {if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?.as_slice()||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}
            let trigger=*trigger;self.guildsecret_check(true,false,true).map_err(Failure::from)?;
            let proof=domain::Control{trigger,command,floor,through:floor,body:body.to_vec(),wire:wire.to_vec()};
            let state=self.guildsecret.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let packet=state.frames.iter().find(|p|p.sequence==trigger).cloned().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_wire(&proof,&packet,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let control=self.guildsecret.as_mut().and_then(|s|s.control.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;control.3=Some(proof);return Ok(());}
        if matches!(command,26801|26802|26804|26805) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.guildsecret_final(&owner,true).map_err(Failure::from)?;
        }else {self.guildsecret_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.guildsecret.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn guildsecret_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.guildsecret else{return Ok(());};
        if let Some((_,held,end,record))=state.control.take(){if held!=command||Instant::now()>=end{return Err(Cause::ScopeChanged.into());}let record=record.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();let permit=state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_written(&record,||owner.original()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            if matches!(command,20001|20028|20062)&&state.pending.insert(command,record.floor).is_some(){return Err(Cause::ScopeChanged.into());}state.control_records.push(record);return Ok(());}
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if matches!(command,26801|26802|26804|26805)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn guildsecret_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.guildsecret_check(false,true,true)?;let invocation=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.guildsecret_check(false,true,true)
    }
    async fn guildsecret_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause>{self.guildsecret_query_bounded(command,values,None).await}
    async fn guildsecret_query_bounded(&mut self,command:u16,values:Value,bound:Option<Instant>)->Result<Vec<Packet>,Cause> {
        #[cfg(all(test,windows))]
        let mut boss_query_r3=crate::bossrealm::cost_r3::QueryWall::new(command,self.guildsecret.as_ref().map(|state|state.invocation.run),self.sequence);

        if !matches!(command,1199|10300|10500|10501|10502|10503|11025|11000|11211|20030|26800|26810|13518|13519|26801|26802|26804|26805) {return Err(Cause::ScopeChanged);}
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(Cause::InvalidPacket);}
        if !matches!(command,26801|26802|26804|26805|11211)&&values!=json!({}) {return Err(Cause::ScopeChanged);}

        #[cfg(all(test,windows))]
        boss_query_r3.phase("precheck");
        self.guildsecret_check(matches!(command,26801|26802|26804|26805),command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let end=(began+Duration::from_secs(if matches!(command,11025|11000){10}else{6})).min(invocation.admission.deadline()?);if began>=end{return Err(Cause::Timeout);}
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None,last_received:None});
        let send_end=self.guildsecret_query_limit(end,bound)?;if began>=send_end{return Err(Cause::Timeout);}
        #[cfg(all(test,windows))]
        boss_query_r3.began(self.sequence);

        let stop=self.stop.clone();

        #[cfg(all(test,windows))]
        boss_query_r3.phase("write-or-collect");
        if matches!(command,10500..=10503) {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(send_end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            #[cfg(all(test,windows))]
            boss_query_r3.phase("post-bag-current");
            self.guildsecret_check(false,false,true)?;
            let query=self.guildsecret.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(send_end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            #[cfg(all(test,windows))]
            if command==11025 {
                let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(point,_)|*point=="primary-roster-sent"){slot.take()}else{None}});
                if let Some((_,hook))=hook {hook(invocation.admission.cancel().clone());}
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut clock_precheck=true;
            let quiet=Duration::from_millis(if matches!(command,11025|11000){600}else{250});
            loop {
                let query=self.guildsecret.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                #[cfg(all(test,windows))]
                boss_query_r3.observed(self.sequence,query.replies.len(),query.written);
                let ready=expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                let receive_end=self.guildsecret_query_limit(end,bound)?;
                let original_last=query.last_received;let expired=Instant::now()>=receive_end;
                let complete=ready&&self.buffer.is_empty()&&original_last.is_some_and(|(_,at)|Instant::now()>=at+quiet&&at+quiet<=receive_end);
                if expired||complete {
                    let absent_primary=expired&&command==11025&&query.written&&query.wire.is_some()
                        &&query.replies.is_empty()&&self.buffer.is_empty();
                    if !complete&&!absent_primary {return Err(Cause::Timeout);}
                    // A complete primary timeout is a read outcome. Retain the
                    // original raw request and end its window before fallback.
                    // refresh=true admits only the original 1199 read precheck;
                    // it does not create a new clock or extend the scope.

        #[cfg(all(test,windows))]
        boss_query_r3.phase("complete-current");
                    let through=self.sequence;self.guildsecret_check(false,absent_primary,true)?;
                    self.drain_recruit_input().map_err(|error|error.cause)?;
                    let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;if let Some(cause)=state.failure{return Err(cause);}
                    let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.sequence!=through||query.last_received!=original_last{if Instant::now()>=end{return Err(Cause::Timeout);}continue;}
                    if !self.buffer.is_empty()||!absent_primary&&Instant::now()>=self.guildsecret_query_limit(end,bound)?{return Err(Cause::Timeout);}break;
                }

        #[cfg(all(test,windows))]
        boss_query_r3.phase("loop-current");
                self.guildsecret_check(false,command==1199&&clock_precheck,false)?;if ready{clock_precheck=false;}
                let due=if ready&&self.buffer.is_empty(){original_last.ok_or(Cause::ScopeChanged)?.1+quiet}else{end};
                let input=self.stonedun_reads.input_counter();
                #[cfg(all(test,windows))]
                boss_query_r3.phase("read-or-quiet-wait");
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due.min(receive_end))=>{},
                    value=self.read_actor_observed_packet(&input)=>{
                        let packet=value.map_err(|error|error.cause)?;let received_at=Instant::now();self.remember_received_at(packet,received_at).map_err(|error|error.cause)?;clock_precheck=!ready;
                    },
                }
            }
        }
        let state=self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !matches!(command,26801|26802|26804|26805) {
            let wire=query.wire.ok_or(Cause::ScopeChanged)?;
            if state.owner.as_ref().is_some_and(|o|o.0.wire.load(Ordering::SeqCst)==2){state.control_records.push(domain::Control{trigger:0,command,floor:query.floor,through:self.sequence,body:query.body.clone(),wire:wire.clone()});}
            state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire});}
        #[cfg(all(test,windows))]
        boss_query_r3.returned(self.sequence,query.replies.len(),query.written);
        Ok(query.replies)
    }
    async fn guildsecret_snapshot(&mut self,pool:Option<Vec<u32>>,more_actions:bool)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{self.guildsecret_snapshot_prefix(None,pool,more_actions).await}
    async fn guildsecret_snapshot_prefix(&mut self,prefix:Option<(u64,usize)>,claim_pool:Option<Vec<u32>>,more_actions:bool)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        let(floor,start)=if let Some(original)=prefix{original}else{
            self.guildsecret_clock_turn().await?;let floor=self.sequence;let start=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
            self.guildsecret_query(1199,json!({})).await?;self.guildsecret_query(26800,json!({})).await?;(floor,start)
        };
        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        let packet=state.frames.iter().find(|packet|packet.sequence>floor&&packet.command==26800).ok_or(Cause::ScopeChanged)?;
        let original=domain::State::parse(&self.codec,packet,domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?;
        for command in[13518,13519,26810]{self.guildsecret_query(command,json!({})).await?;}
        let admission=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.clone();let options=admission.options();
        let now=admission.native_now(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;
        let rules=domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?;
        let status=original.phase(rules,u32::try_from(now).map_err(|_|Cause::ScopeChanged)?).map_err(|_|Cause::InvalidPacket)?;
        let claims_first=options.claim&&original.awards(rules).map_err(|_|Cause::InvalidPacket)?.iter().any(|award|claim_pool.as_ref().is_none_or(|pool|pool.contains(&award.number)));
        let team=!claims_first&&more_actions&&status==domain::Status::Active&&options.challenge&&(!options.sweep||original.dps==0)&&original.count>0&&(original.hp>0||options.pursue);
        if team{
            self.guildsecret_query(11211,json!({"type":27})).await?;
            let primary=self.guildsecret_query(11025,json!({})).await?;
            if primary.is_empty(){self.guildsecret_query(1199,json!({})).await?;self.guildsecret_query(11000,json!({})).await?;}
        }
        self.guildsecret_query(20030,json!({})).await?;
        for command in[10500,10501,10502,10503]{self.guildsecret_query(command,json!({})).await?;}
        self.guildsecret_query(10300,json!({})).await?;
        self.guildsecret_clock_turn().await?;self.guildsecret_query(1199,json!({})).await?;
        self.guildsecret_query(26800,json!({})).await?;self.guildsecret_query(26810,json!({})).await?;
        self.guildsecret_check(false,false,true)?;
        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let(snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|_|Cause::InvalidPacket)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?){return Err(Cause::ScopeChanged);}
        // This completion Instant is captured now, never an invented earlier
        // sample. Individual6/10s queries, original clock9/10 and live checks
        // remain authoritative; Python has no whole-snapshot15-second timer.
        Ok((snapshot,packets,reads,Instant::now()))
    }

    async fn guildsecret_owned(&mut self,invocation:&Arc<Invocation>,report:&mut GuildsecretReport)->Result<(),Cause>{
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if invocation.admission.options().writes()&&journal.guildsecret_pending().map_err(|_|Cause::ScopeChanged)?{report.pending=true;return Ok(());}
        let options=invocation.admission.options();let mut progress=domain::Progress::default();
        self.guildsecret_clock_turn().await?;let initial_floor=self.sequence;let initial_start=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        self.guildsecret_query(1199,json!({})).await?;self.guildsecret_query(26800,json!({})).await?;
        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        let(current,at)=domain::readonly_snapshot(&self.codec,&state.frames,&state.reads).map_err(|_|Cause::ScopeChanged)?;
        progress.claim_pool=current.awards(domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?.iter().map(|award|award.number).collect();
        if let Some(disposition)=domain::readonly_disposition(&current,at,options).map_err(|_|Cause::InvalidPacket)?{
            report.initial=Some(json!({"state":current}));report.last=report.initial.clone();report.daily=NativeDailyGuildsecretFacts::no_action(invocation,state,at,disposition)?;return Ok(());
        }
        let mut terminal=self.guildsecret_snapshot_prefix(Some((initial_floor,initial_start)),Some(progress.claim_pool.clone()),progress.fights+progress.sweeps<options.maximum).await?;report.initial=Some(terminal.0.evidence());report.last=Some(terminal.0.evidence());
        let mut disposition=crate::daily_complete::StepDisposition::AlreadySatisfied;
        loop{
            // Confirm the preceding action before fetching a team for a future
            // action. Original claims/opening do not depend on a valid team.
            let rules=domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?;
            let available=terminal.0.state.awards(rules).map_err(|_|Cause::InvalidPacket)?;
            let claims_first=options.claim&&available.iter().any(|award|progress.claim_pool.contains(&award.number));
            let needs_team=!claims_first&&terminal.0.state.phase(rules,terminal.0.time).map_err(|_|Cause::InvalidPacket)?==domain::Status::Active
                &&options.challenge&&progress.fights+progress.sweeps<options.maximum&&terminal.0.state.count>0&&(terminal.0.state.hp>0||options.pursue)&&(!options.sweep||terminal.0.state.dps==0);
            if needs_team&&terminal.0.formation.is_none(){terminal=self.guildsecret_snapshot(Some(progress.claim_pool.clone()),true).await?;}
            let(before,packets,reads,collected)=terminal;
            let Some(plan)=before.plan(options,&progress).map_err(|_|Cause::ScopeChanged)?else{
                report.daily=NativeDailyGuildsecretFacts::capture(invocation,&before,&packets,&reads,&mut report.terminals,disposition)?;break;
            };
            let owner=GuildsecretOwner(Arc::new(OriginalGuildsecret{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,policy:None,plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            {let state=self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=Some(owner.clone());state.controls.clear();state.control_records.clear();state.pending.clear();state.initialized=None;state.settlement=None;state.battle_window=None;state.progress_at=None;}
            #[cfg(all(test,windows))]test_point("before-journal-create",&owner);
            {let pair=invocation.admission.cross().lock().map_err(|_|Cause::ScopeChanged)?;invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;pair.adopt_economic_after_original_create(&invocation.journal).map_err(|_|Cause::ScopeChanged)?;}owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=match journal.reserve_guildsecret(&owner,||self.guildsecret_final(&owner,false).map_err(|error|error.to_string())){
                Ok(permit)=>permit,Err(crate::economic::Error::Pending)=>{report.pending=true;return Err(Cause::ScopeChanged);},Err(_)=>return Err(Cause::ScopeChanged),
            };
            let permit=Arc::new(Mutex::new(permit));self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.guildsecret_final(&owner,false).map_err(|error|error.to_string())).map_err(|_|Cause::ScopeChanged)?;
            #[cfg(all(test,windows))]test_point("after-handed",&owner);
            let replies=self.guildsecret_query(owner.plan().command(),owner.plan().values()).await?;
            if replies.len()!=1{return Err(Cause::ScopeChanged);}let ack=&replies[0];let flag=ack.data.as_ref().and_then(|data|data["flag"].as_u64()).ok_or(Cause::InvalidPacket)?;if flag>1{return Err(Cause::InvalidPacket);}
            if owner.plan().phase==domain::Phase::Fight&&flag==1{self.guildsecret_battle().await?;}
            let next_pool=if flag==0{Some(progress.claim_pool.clone())}else{match owner.plan().phase{
                domain::Phase::Claim=>Some(progress.claim_pool.iter().copied().filter(|number|*number!=owner.plan().number).collect()),
                domain::Phase::Open=>Some(Vec::new()),domain::Phase::Fight|domain::Phase::Sweep=>None,
            }};
            let after_tuple=self.guildsecret_snapshot(next_pool,false).await?;let(after,after_packets,after_reads,after_at)=&after_tuple;
            let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;let controls=state.control_records.clone();
            let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=domain::delivered(&self.codec,owner.snapshot(),after,owner.plan(),ack,&history,floor,&controls,false,after_reads,owner.reads()).map_err(|_|Cause::ScopeChanged)?;
            let cursor=self.sequence;
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,after_packets,after_reads,&controls,facts.clone(),||{
                self.guildsecret_check(false,false,true).map_err(|error|error.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=Duration::from_secs(15){return Err("原公會秘境终端窗口变化".into());}owner.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            report.retain(&facts);report.last=Some(after.evidence());report.facts.push(facts.clone());
            report.terminals.push(NativeTerminal{owner:owner.clone(),permit:permit.clone(),history,after:after_packets.clone(),reads:after_reads.clone(),controls});
            if flag==0{report.stopped=Some("公會秘境请求被明确拒绝，独立状态已核实，未重发".into());
                report.daily=NativeDailyGuildsecretFacts::capture(invocation,after,after_packets,after_reads,&mut report.terminals,crate::daily_complete::StepDisposition::ExplicitRejection)?;break;}
            progress.fights=progress.fights.checked_add(facts["fights"].as_u64().ok_or(Cause::ScopeChanged)?as u32).ok_or(Cause::ScopeChanged)?;
            progress.claims=progress.claims.checked_add(facts["claims"].as_u64().ok_or(Cause::ScopeChanged)?as u32).ok_or(Cause::ScopeChanged)?;
            progress.sweeps=progress.sweeps.checked_add(facts["sweeps"].as_u64().ok_or(Cause::ScopeChanged)?as u32).ok_or(Cause::ScopeChanged)?;
            progress.opens=progress.opens.checked_add(facts["opens"].as_u64().ok_or(Cause::ScopeChanged)?as u32).ok_or(Cause::ScopeChanged)?;
            match owner.plan().phase{
                domain::Phase::Claim=>progress.claim_pool.retain(|number|*number!=owner.plan().number),
                domain::Phase::Open=>progress.claim_pool.clear(),
                domain::Phase::Fight|domain::Phase::Sweep=>progress.claim_pool=after.state_start.awards(domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?.iter().map(|award|award.number).collect(),
            }
            disposition=crate::daily_complete::StepDisposition::Confirmed;
            {let state=self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;}terminal=after_tuple;
        }Ok(())
    }

    pub(in crate::transport) async fn guildsecret_message(&mut self,message:GuildsecretMessage)->bool {
        #[cfg(all(test,windows))]
        let mut boss_wall_r3=crate::bossrealm::cost_r3::Wall::new("run",None,self.sequence);

        let GuildsecretMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.festivalclaim_stage.as_ref().is_some_and(|stage|!stage.reported())||self.festivalclaim_send.is_some()||self.endless2.is_some()||self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.guildsecret.is_some()||self.bossrealm.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.guildbox.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.guildsecret=Some(GuildsecretState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None,controls:std::collections::VecDeque::new(),control:None,pending:std::collections::BTreeMap::new(),initialized:None,skipped:false,settlement:None,battle_window:None,progress_at:None,control_records:Vec::new(),attempts:Vec::new()});
        
        #[cfg(all(test,windows))]
        boss_wall_r3.bind_run(invocation.run);
let mut report=GuildsecretReport::default();let result=Box::pin(self.guildsecret_owned(&invocation,&mut report)).await;
        let mut entered=false;
        if let Some(state)=&self.guildsecret {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_guildsecret(owner).map_err(|reason|{#[cfg(all(test,windows))]self.guildsecret_diagnostic_refusal_r3("r4.recover-original-permit",&reason);Cause::ScopeChanged})
                })();
                #[cfg(all(test,windows))]
                if let Ok(Some(original))=&observed{crate::bossrealm::cost_r3::note("r4.recovered-original-state",format_args!("state={}",original.diagnostic_state_r4()));}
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
            if let Ok((snapshot,packets,reads))=last{report.daily=NativeDailyGuildsecretFacts::capture_original(&invocation,&snapshot,&packets,&reads,&mut report.terminals,crate::daily_complete::StepDisposition::ReadFailed).ok().flatten();}
        }
        if let Err(cause)=result{if report.daily.is_none()&&!report.pending&&report.facts.is_empty(){if let Some(state)=self.guildsecret.as_ref(){report.daily=NativeDailyGuildsecretFacts::before_write_failure(&invocation,state,cause).ok().flatten();}}}
        if let Err(cause)=result {report.stopped=Some(cause.to_string());}
        report.attempted=self.guildsecret.as_ref().map(|s|s.attempts.clone()).unwrap_or_default();report.boss=self.guildsecret.as_ref().and_then(|s|s.owner.as_ref()).map(|o|o.plan().boss).or_else(||report.facts.last().and_then(|f|f["boss_id"].as_u64()).and_then(|t|u32::try_from(t).ok())).unwrap_or(0);
        let unfinished_query=self.guildsecret.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.guildsecret.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();

        #[cfg(all(test,windows))]
        boss_wall_r3.returned(self.sequence);
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.guildsecret=None;let _=reply.send(Ok(report));fatal
    }
}

#[cfg(all(test,windows))]
thread_local! {static COMMIT_BOSSREALM:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    COMMIT_BOSSREALM.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_BOSSREALM.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildsecret_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM guildsecret_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target||matches!(target,"control_wire"|"control_written")&&state["controls"].as_array().and_then(|v|v.last()).is_some_and(|c|c["written"]==(target=="control_written")){let hook=COMMIT_BOSSREALM.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl GuildsecretReport{fn retain(&mut self,facts:&Value){
 self.fights+=facts["fights"].as_u64().unwrap_or(0)as u32;self.claims+=facts["claims"].as_u64().unwrap_or(0)as u32;
 self.sweeps+=facts["sweeps"].as_u64().unwrap_or(0)as u32;self.opens+=facts["opens"].as_u64().unwrap_or(0)as u32;
 self.used=self.fights+self.claims+self.sweeps+self.opens;
}}

impl Actor {
    pub(in crate::transport) fn guildsecret_socket_entering(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::guildsecret::GuildsecretSocketGuard>,Failure> {
        let Some(state)=self.guildsecret.as_ref() else{return Ok(None);};
        let mutation=matches!(command,26801|26802|26804|26805);
        if !mutation&&state.control.is_none(){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        test_point(if mutation{"before-socket-enter"}else{"control-socket-entering"},&owner);
        if mutation{self.guildsecret_final(&owner,true).map_err(Failure::from)?;}
        else{self.guildsecret_check(true,false,true).map_err(Failure::from)?;}
        let control=if mutation{None}else{
            let state=self.guildsecret.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let(_,held,end,record)=state.control.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if *held!=command||Instant::now()>=*end||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
            Some(record.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?)
        };
        let guard=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?
            .socket_guard(command,self.sequence,body,control.as_ref(),||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        test_point(if mutation{"after-socket-database"}else{"after-control-socket-database"},&owner);
        // Lock acquisition can consume the original selection/control window.
        // Re-drain the same Actor under the held database lock before writing.
        if mutation {
            self.guildsecret_final(&owner,true).map_err(Failure::from)?;
            if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            self.guildsecret.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.attempts.push(command);
        }else {
            self.guildsecret_check(true,false,true).map_err(Failure::from)?;
            let state=self.guildsecret.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let(_,held,end,record)=state.control.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if *held!=command||Instant::now()>=*end||record.as_ref()!=control.as_ref()||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
        }
        Ok(Some(guard))
    }
}

impl Actor {
    async fn guildsecret_battle(&mut self)->Result<(),Cause>{
        let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;let owner=state.owner.as_ref().filter(|owner|owner.plan().phase==domain::Phase::Fight).ok_or(Cause::ScopeChanged)?;
        let ack=state.frames.iter().rev().find(|packet|packet.command==26802&&packet.data.as_ref().is_some_and(|value|value["flag"]==1)).ok_or(Cause::ScopeChanged)?;
        let window=state.battle_window.as_ref().ok_or(Cause::ScopeChanged)?;let began=window.accepted_at;
        let absolute=window.deadline(owner.attempt(),ack.sequence)?.min(state.invocation.admission.deadline()?);
        loop{
            self.guildsecret_check(false,false,true)?;
            let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
            if Instant::now()>=absolute{return Err(Cause::Timeout);}
            if state.settlement.is_some()&&state.pending.is_empty()&&state.controls.is_empty()&&state.control.is_none(){return Ok(());}
            let idle=state.progress_at.unwrap_or(began)+Duration::from_secs(20);let end=absolute.min(idle);
            if Instant::now()>=end{return Err(Cause::Timeout);}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh{self.guildsecret_query_bounded(1199,json!({}),Some(absolute)).await?;continue;}
            if let Some((trigger,command))=self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?.controls.pop_front(){
                if !matches!(command,10958|20001|20028|20019|20005){return Err(Cause::ScopeChanged);}
                self.guildsecret.as_mut().ok_or(Cause::ScopeChanged)?.control=Some((trigger,command,end.min(Instant::now()+Duration::from_secs(10)),None));
                let invocation=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();
                let body=domain::control_body(&self.codec,command).map_err(|_|Cause::InvalidPacket)?;
                tokio::select!{biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,
                }continue;
            }
            let invocation=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(refresh.min(end))=>{},
                packet=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    self.remember(packet.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?).map_err(|error|error.cause)?;
                },
            }
        }
    }

}

struct NativeTerminal {owner:GuildsecretOwner,permit:Arc<Mutex<GuildsecretPermit>>,history:Vec<Packet>,after:Vec<Packet>,reads:Vec<domain::Read>,controls:Vec<domain::Control>}
/// Only the actual producer above constructs this opaque same-owner terminal.
pub(crate) struct NativeDailyGuildsecretFacts {step:Arc<crate::daily_complete::DailyStep>,admission:GuildsecretAdmission,
    terminal:Option<domain::Snapshot>,packets:Vec<Packet>,reads:Vec<domain::Read>,terminals:Vec<NativeTerminal>,at:i64,
    disposition:crate::daily_complete::StepDisposition,read_only:bool,failure:Option<Cause>,not_sent:Option<(GuildsecretOwner,GuildsecretPermit)>,unreserved:Option<GuildsecretOwner>}
impl NativeDailyGuildsecretFacts {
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
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:Some(snapshot.clone()),packets:packets.to_vec(),reads:reads.to_vec(),terminals:std::mem::take(terminals),at,disposition,read_only:false,failure:None,not_sent:None,unreserved:None}))
    }
    fn no_action(invocation:&Arc<Invocation>,state:&GuildsecretState,at:u32,disposition:crate::daily_complete::StepDisposition)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.current().map_err(|_|Cause::ScopeChanged)?;
        let value=Self{step,admission:invocation.admission.clone(),terminal:None,packets:state.frames.clone(),reads:state.reads.clone(),terminals:Vec::new(),at:i64::from(at),
            disposition,read_only:true,failure:None,not_sent:None,unreserved:None};value.require_step(&value.step).map_err(|_|Cause::ScopeChanged)?;Ok(Some(value))
    }
    fn before_write_failure(invocation:&Arc<Invocation>,state:&GuildsecretState,cause:Cause)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.original().map_err(|_|Cause::ScopeChanged)?;
        step.read_original(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;let at=step.started_at();step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        let mut unreserved=None;
        let not_sent=if let Some(owner)=&state.owner{
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
            match journal.recover_guildsecret(owner).map_err(|_|Cause::ScopeChanged)? {
                Some(permit)=>{if !permit.not_sent_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}Some((owner.clone(),permit))},
                None=>{if state.permit.is_some(){return Err(Cause::ScopeChanged);}owner.journal_current().map_err(|_|Cause::ScopeChanged)?;unreserved=Some(owner.clone());None},
            }
        }else{if state.permit.is_some(){return Err(Cause::ScopeChanged);}None};
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:None,packets:state.frames.clone(),reads:state.reads.clone(),terminals:Vec::new(),at,
            disposition:crate::daily_complete::StepDisposition::ReadFailed,read_only:false,failure:Some(cause),not_sent,unreserved}))
    }
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="guildsecret"||step.nonce()!=self.admission.nonce(){return Err("Foreign original Guildsecret DAILY step".into());}
        step.read_original(self.admission.nonce())?;self.admission.original()?;step.check_native_time(self.at)?;
        if self.read_only{
            if self.terminal.is_some()||!self.terminals.is_empty()||self.failure.is_some()||self.not_sent.is_some()||self.unreserved.is_some(){return Err("Invalid guildsecret readonly fact".into());}
            let(state,at)=domain::readonly_snapshot(Codec::bundled().map_err(|error|error.to_string())?,&self.packets,&self.reads)?;
            let expected=domain::readonly_disposition(&state,at,self.admission.options())?.ok_or("Writable guildsecret flow cannot mint readonly completion")?;
            if i64::from(at)!=self.at||self.disposition!=expected{return Err("Original guildsecret readonly fact changed".into());}return Ok(());
        }
        let Some(terminal)=&self.terminal else{
            if self.failure.is_none()||!self.terminals.is_empty()||self.disposition!=crate::daily_complete::StepDisposition::ReadFailed{return Err("Invalid Guildsecret read failure fact".into());}
            if let Some((owner,permit))=&self.not_sent{owner.never_entered()?;if !permit.not_sent_original().map_err(|e|e.to_string())?{return Err("Original Guildsecret not_sent changed".into());}}
            if let Some(owner)=&self.unreserved {
                if self.not_sent.is_some(){return Err("Guildsecret failed custody is inconsistent".into());}
                owner.never_entered()?;let role=owner.admission().role();let identity=owner.admission().identity()?;
                let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.recover_guildsecret(owner).map_err(|e|e.to_string())?.is_some(){return Err("Original Guildsecret pre-reserve attempt changed".into());}
            }
            for packet in &self.packets{crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|e|e.to_string())?,packet).map_err(|e|e.to_string())?;}return Ok(());
        };
        if self.failure.is_some()||self.not_sent.is_some()||self.unreserved.is_some(){return Err("Invalid Guildsecret terminal/failure combination".into());}
        let (actual,time)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&self.packets,&self.reads)?;
        if &actual!=terminal||i64::from(time)!=self.at{return Err("Original Guildsecret DAILY terminal changed".into());}
        for terminal in &self.terminals{
            terminal.owner.original()?;let permit=terminal.permit.lock().map_err(|_|"Original Guildsecret receipt poisoned")?;
            if !permit.terminal_original().map_err(|e|e.to_string())?{return Err("Original Guildsecret receipt not terminal".into());}
            let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&terminal.after,&terminal.reads)?;
            let ack=terminal.history.iter().find(|p|p.command==terminal.owner.plan().command()).ok_or("Original Guildsecret ACK missing")?;
            domain::delivered(Codec::bundled().map_err(|e|e.to_string())?,terminal.owner.snapshot(),&after,terminal.owner.plan(),ack,&terminal.history,
                terminal.owner.packets().last().ok_or("Original Guildsecret before missing")?.sequence,&terminal.controls,self.admission.options().skip,&terminal.reads,terminal.owner.reads())?;
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn pending(&self)->bool{false}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{self.disposition.clone()}
}

// An accepted native26802 binds exactly one attempt's wait. It neither
// refreshes native authority nor changes any surrounding query deadline.
struct BattleWindow{attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant,end:Instant}
impl BattleWindow{
 fn accepted(attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant)->Result<Self,Cause>{if attempt.is_nil()||ack_sequence==0{return Err(Cause::ScopeChanged);}let end=accepted_at.checked_add(Duration::from_secs(90)).ok_or(Cause::ScopeChanged)?;Ok(Self{attempt,ack_sequence,accepted_at,end})}
 fn deadline(&self,attempt:uuid::Uuid,ack_sequence:u64)->Result<Instant,Cause>{if self.attempt!=attempt||self.ack_sequence!=ack_sequence{return Err(Cause::ScopeChanged);}Ok(self.end)}
}

#[cfg(all(test,windows))]
thread_local! {static REVERSE_HOOK:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce(&std::path::Path)>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_reverse_test_hook(point:&'static str,hook:Box<dyn FnOnce(&std::path::Path)>){REVERSE_HOOK.with(|slot|assert!(slot.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]
pub(crate) fn reverse_test_point(point:&'static str,path:&std::path::Path){let hook=REVERSE_HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(expected,_)|*expected==point){slot.take()}else{None}});if let Some((_,hook))=hook{hook(path);}}

#[cfg(all(test,windows))]
impl Actor{
 fn guildsecret_diagnostic_refusal_r3(&self,phase:&'static str,cause:&impl std::fmt::Debug){
  crate::bossrealm::cost_r3::metadata(phase,cause,self.sequence,self.buffer.len(),self.guildsecret.as_ref().and_then(|state|state.query.as_ref().map(|query|(query.command,query.floor,query.replies.len(),query.written,query.began.elapsed().as_micros()))),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros()),json!({"hasOwner":self.guildsecret.as_ref().is_some_and(|state|state.owner.is_some()),"hasPermit":self.guildsecret.as_ref().is_some_and(|state|state.permit.is_some())}));
 }
}

impl Actor{
    pub(in crate::transport) fn guildsecret_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.guildsecret else{return Ok(None);};
        let control=if let Some((_,held,_,_))=&state.control{
            if *held!=command{return Err(Cause::ScopeChanged.into());}true
        }else{
            let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            if query.command!=command||query.body!=body||query.written||query.floor!=self.sequence{return Err(Cause::ScopeChanged.into());}
            matches!(command,26801|26802|26804|26805)
        };
        state.invocation.admission.signing_time(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }
    fn guildsecret_query_limit(&self,end:Instant,battle:Option<Instant>)->Result<Instant,Cause>{
        let Some(battle)=battle else{return Ok(end);};let state=self.guildsecret.as_ref().ok_or(Cause::ScopeChanged)?;
        let window=state.battle_window.as_ref().ok_or(Cause::ScopeChanged)?;
        Ok(end.min(battle).min(state.progress_at.unwrap_or(window.accepted_at)+Duration::from_secs(20)))
    }
}
