//! One sealed original bossrealm invocation on the existing Actor/socket.
use super::*;
use crate::{bossrealm as domain,economic::{Journal,bossrealm::BossrealmPermit},
    login::service::bossrealm::BossrealmAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type BossrealmHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<BossrealmHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&BossrealmOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {admission:BossrealmAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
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
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original bossrealm caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        Ok(())
    }
}
struct OriginalBossrealm {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,policy:Option<crate::spending::Policy>,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct BossrealmOwner(Arc<OriginalBossrealm>);
impl BossrealmOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Bossrealm wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&BossrealmAdmission {&self.0.invocation.admission}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>,last_received:Option<(u64,Instant)>}
pub(in crate::transport) struct BossrealmState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,pushed_wallet:bool,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<BossrealmOwner>,permit:Option<Arc<Mutex<BossrealmPermit>>>,controls:std::collections::VecDeque<(u64,u16)>,
    control:Option<(u64,u16,Instant,Option<domain::Control>)>,pending:std::collections::BTreeMap<u16,u64>,initialized:Option<u64>,skipped:bool,settlement:Option<Packet>,battle_window:Option<BattleWindow>,progress_at:Option<Instant>,control_records:Vec<domain::Control>,attempts:Vec<u16>}
impl BossrealmState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,observed_at:Instant) {
        // Only query quiet uses the complete native receive Instant. Preserve
        // the original battle180/progress20 sampling below unchanged.
        let received_at=Instant::now();
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if let Some(query)=self.query.as_mut().filter(|query|query.written&&packet.sequence>query.floor){
                query.last_received=Some((packet.sequence,observed_at));
                #[cfg(all(test,windows))]
                quiet_packet_r5(query.command,packet.command,query.began,packet.sequence,observed_at);
            }
            if matches!(packet.command,10310|10102)||self.pushed_wallet&&packet.command==10344 {return Err(Cause::ScopeChanged);}
            if self.pushed_wallet&&packet.command==10301{
                let selected=self.invocation.admission.role();
                let value=packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                if value["rid"]!=selected.rid||value["srv_id"]!=selected.server_id||value["name"]!=selected.name{return Err(Cause::ScopeChanged);}
            }
            let related=match packet.command {10301|10302 if self.pushed_wallet=>None,10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),1199|31000|10500|10501|10502|10503|11025|11000|11211|20030|31001|31004=>Some(packet.command),_=>None};
            let related=if packet.command==31000 && self.query.as_ref().is_some_and(|q|q.command==31004 && q.written)
                && self.owner.as_ref().is_some_and(|o|o.0.wire.load(Ordering::SeqCst)==2) {None}else{related};
            if let Some(command)=related {
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505|11025|11000)&&query.replies.iter().any(|old|old.command==packet.command)
                    ||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|old|old.command==command) {return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if matches!(packet.command,10510..=10512)&&self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
            if matches!(packet.command,31001|31004) {
                if self.owner.as_ref().is_none_or(|owner|owner.plan().command()!=packet.command) {return Err(Cause::ScopeChanged);}
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
                if packet.command==31001&&packet.data.as_ref().is_some_and(|value|value["code"]==1){
                    let owner=self.owner.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.battle_window.is_some(){return Err(Cause::ScopeChanged);}
                    self.battle_window=Some(BattleWindow::accepted(owner.attempt(),packet.sequence,received_at)?);
                }
            }
            if matches!(packet.command,10957|20001|20028|20013|20027|20020|20002|20004|20006|31005) {
                let owner=self.owner.as_ref().filter(|o|o.0.wire.load(Ordering::SeqCst)==2&&o.plan().phase==domain::Phase::Fight).ok_or(Cause::ScopeChanged)?;
                let value=packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                if packet.command==10957{if self.settlement.is_some()||self.controls.len()>=256{return Err(Cause::ScopeChanged);}self.controls.push_back((packet.sequence,10958));}
                else if matches!(packet.command,20001|20028|20062) {
                    let floor=self.pending.remove(&packet.command).ok_or(Cause::ScopeChanged)?;
                    if packet.sequence<=floor||value["code"]!=1 {return Err(Cause::ScopeChanged);}
                }else{
                    if value["combat_type"]!=111||self.settlement.is_some(){return Err(Cause::ScopeChanged);}
                    if matches!(packet.command,20013|20027|20020|20002|20004){self.progress_at=Some(Instant::now());}
                    let command=match packet.command {
                        20013|20027|20020=>{if !self.pending.is_empty()||self.controls.iter().any(|(_,command)|*command!=10958)||self.control.as_ref().is_some_and(|(_,command,_,_)|*command!=10958){return Err(Cause::ScopeChanged);}self.initialized=Some(packet.sequence);Some(if packet.command==20013{20028}else{20001})},
                        20002=>{if self.initialized.is_none(){return Err(Cause::ScopeChanged);}Some(20019)},
                        20004=>{if self.initialized.is_none(){return Err(Cause::ScopeChanged);}Some(20005)},
                        31005=>{if self.initialized.is_none()||!self.pending.is_empty()||!self.controls.is_empty()||self.control.is_some(){return Err(Cause::ScopeChanged);}self.settlement=Some(packet.clone());None},_=>None};
                    if let Some(command)=command {if self.controls.len()>=256{return Err(Cause::ScopeChanged);}self.controls.push_back((packet.sequence,command));}
                }
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
        #[cfg(all(test,windows))]
        if self.failure.is_none(){if let Some(query)=self.query.as_ref().filter(|query|!query.replies.is_empty()){
            quiet_hook_r5("received",query.command,query.began,query.last_received);
        }}
    }
}
pub(in crate::transport) struct BossrealmMessage {admission:BossrealmAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<BossrealmReport,Error>>,live:Arc<AtomicBool>}
impl BossrealmMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct BossrealmReport {pub(crate) used:u32,pub(crate) fights:u32,pub(crate) claims:u32,pub(crate) gold:u32,pub(crate) red_gold:u32,pub(crate) realm:u32,pub(crate) initial:Option<Value>,pub(crate) attempted:Vec<u16>,pub(crate) daily:Option<NativeDailyBossrealmFacts>,terminals:Vec<NativeTerminal>,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,pub(crate) opening:Option<Value>}

fn opening_action(state:&domain::State,options:&domain::Options)->Result<(&'static str,Option<crate::daily_complete::StepDisposition>),String>{
    use crate::daily_complete::StepDisposition as D;
    use domain::Next;
    Ok(match domain::next(state,&domain::Rules::bundled()?,options,0)?{
        Next::Preview=>("仅查看",Some(D::Preview)),
        Next::ConfiguredNoAction if !options.writes()=>("设置未启用挑战或领奖",Some(D::ConfiguredNoAction)),
        Next::ConfiguredNoAction=>("没有可领的奖励",Some(D::AlreadySatisfied)),
        Next::CountLimit=>("免费挑战次数已用完",Some(D::AlreadySatisfied)),
        Next::NoEligibleTarget=>("当前没有符合设置的挑战目标",Some(D::AlreadySatisfied)),
        Next::Fight(_)=>("有可挑战目标",None),
        Next::Claim(_)=>("有可领取奖励",None),
    })
}
impl Session {
    pub(crate) async fn run_bossrealm(&self,admission:BossrealmAdmission,cancel:&CancellationToken)->Result<BossrealmReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Bossrealm(Box::new(BossrealmMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn bossrealm_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("actor.check.inclusive");

        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in [1197u16,1199,10300,10301,10302,10305,10500,10501,10502,10503,10504,10505,10510,10511,10512,11025,11000,11211,10957,10958,20001,20002,20004,20005,20006,20013,20019,20020,20027,20028,20030,31000,31001,31004,31005]{
            if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())||self.codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.branch.0",&Cause::InvalidPacket);return Err(Cause::InvalidPacket);}
        }

        let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.branch.1",&cause);return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.branch.2",&Cause::Cancelled);return Err(Cause::Cancelled);}
        invocation.current().map_err(|cause|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.invocation.1",&cause);Cause::ScopeChanged})?;
        if drain {
            self.drain_recruit_input().map_err(|error| {
                #[cfg(all(test,windows))]
                self.bossrealm_diagnostic_refusal_r3(
                    "check.input-drain", &format_args!("control={control} refresh={refresh} {error:?}"),
                );
                error.cause
            })?;
        }
        let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.branch.3",&Cause::ScopeChanged);return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.branch.4",&cause);return Err(cause);}
        invocation.admission.clock_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh).map_err(|cause|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.admission-clock",&cause);cause})?;
        if Instant::now()>=invocation.admission.deadline()? {#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.branch.5",&Cause::ScopeChanged);return Err(Cause::ScopeChanged);}
        invocation.current().map_err(|cause|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("check.invocation.2",&cause);Cause::ScopeChanged})
    }
    fn bossrealm_final(&mut self,owner:&BossrealmOwner,own_output:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("actor.final.inclusive");

        owner.current().map_err(|_|Cause::ScopeChanged)?;self.bossrealm_check(true,false,true)?;
        let now=owner.admission().native_now_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;if !owner.plan().clock_valid(now) {return Err(Cause::ScopeChanged);}
        let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {
            #[cfg(all(test,windows))]crate::bossrealm::cost_r3::note("current.final-original-bound",format_args!("collected_ms={} selected_ms={} cursor={} expected={:?} wire={} own_output={own_output}",owner.0.collected.elapsed().as_millis(),owner.0.selected.elapsed().as_millis(),self.sequence,owner.0.packets.last().map(|packet|packet.sequence),owner.0.wire.load(Ordering::SeqCst)));
            return Err(Cause::ScopeChanged);
        }
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn bossrealm_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        if matches!(command,31002|31003|31005){return Err(Cause::ScopeChanged.into());}
        let Some(state)=&self.bossrealm else{if matches!(command,31001|31004){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        if self.codec.schema.send.get(&command.to_string())!=Codec::bundled().map_err(|_|Failure::from(Cause::InvalidPacket))?.schema.send.get(&command.to_string()){return Err(Cause::InvalidPacket.into());}
        if let Some((_,held,end,_))=&state.control {if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?.as_slice()||Instant::now()>=*end{return Err(Cause::ScopeChanged.into());}
            let admission=state.invocation.admission.clone();self.bossrealm_check(true,false,true).map_err(Failure::from)?;
            return admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));}
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if matches!(command,31001|31004) {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.bossrealm_final(&owner,false).map_err(Failure::from)?;}
        else {self.bossrealm_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn bossrealm_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.bossrealm else{return Ok(None);};
        let control=if let Some((_,held,end,record))=&state.control{
            if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?.as_slice()||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}true
        }else{
            let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            if query.command!=command||query.body!=body||query.written||query.floor!=self.sequence{return Err(Cause::ScopeChanged.into());}matches!(command,31001|31004)
        };
        state.invocation.admission.signing_time_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }
    pub(in crate::transport) fn bossrealm_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.bossrealm else{return Ok(());};
        if let Some((trigger,held,end,record))=&state.control {if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?.as_slice()||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}
            let trigger=*trigger;self.bossrealm_check(true,false,true).map_err(Failure::from)?;
            let proof=domain::Control{trigger,command,floor,through:floor,body:body.to_vec(),wire:wire.to_vec()};
            let state=self.bossrealm.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let packet=state.frames.iter().find(|p|p.sequence==trigger).cloned().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_wire(&proof,&packet,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let control=self.bossrealm.as_mut().and_then(|s|s.control.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;control.3=Some(proof);return Ok(());}
        if matches!(command,31001|31004) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.bossrealm_final(&owner,true).map_err(Failure::from)?;
        }else {self.bossrealm_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.bossrealm.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn bossrealm_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.bossrealm else{return Ok(());};
        if let Some((_,held,end,record))=state.control.take(){
            #[cfg(all(test,windows))]
            let mut stage=crate::bossrealm::cost_r3::failure_phase_r4("control-written",command);
            if held!=command||Instant::now()>=end{return Err(Cause::ScopeChanged.into());}
            #[cfg(all(test,windows))]
            stage.phase("owner-and-proof");
            let record=record.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            let permit=state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            #[cfg(all(test,windows))]
            stage.phase("receipt-update");
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?
                .control_written(&record,||owner.original()).map_err(|_reason|{
                    #[cfg(all(test,windows))]
                    crate::bossrealm::cost_r3::note("control-written.journal",format_args!("command={command} floor={} error={_reason:?}",record.floor));
                    Failure::from(Cause::ScopeChanged)
                })?;
            #[cfg(all(test,windows))]
            stage.phase("pending-ack");
            if matches!(command,20001|20028|20062)&&state.pending.insert(command,record.floor).is_some(){return Err(Cause::ScopeChanged.into());}
            state.control_records.push(record);
            #[cfg(all(test,windows))]
            stage.success();
            #[cfg(all(test,windows))]
            if command==20005{test_point("after-battle-progress-write",&owner);}
            return Ok(());
        }
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if matches!(command,31001|31004)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn bossrealm_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let invocation=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
        if invocation.admission.daily().is_some(){
            self.bossrealm_check(false,true,false)?;
            self.wait_daily_clock(sampled,invocation.admission.deadline()?,&invocation.cancel).await?;
            return self.bossrealm_check(false,true,true);
        }
        let end=(sampled+Duration::from_secs(1)).min(self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.bossrealm_check(false,true,true)?;let invocation=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.bossrealm_check(false,true,true)
    }
    // Each snapshot awaits many queries. Keep their native socket futures out of
    // the snapshot's stack frame on the Windows main thread.
    #[inline(never)]
    fn bossrealm_query(&mut self,command:u16,values:Value)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<Vec<Packet>,Cause>>+Send+'_>>{
        Box::pin(self.bossrealm_query_bounded(command,values,None))
    }
    async fn bossrealm_query_bounded(&mut self,command:u16,values:Value,bound:Option<Instant>)->Result<Vec<Packet>,Cause> {
        if command==1199 && bound.is_none() && self.bossrealm.as_ref().is_some_and(|s|s.invocation.admission.daily().is_some()) {
            self.bossrealm_clock_turn().await?;
        }
        #[cfg(all(test,windows))]
        let mut boss_query_r3=crate::bossrealm::cost_r3::QueryWall::new(command,self.bossrealm.as_ref().map(|state|state.invocation.run),self.sequence);

        if !matches!(command,1199|10300|10500|10501|10502|10503|11025|11000|11211|20030|31000|31001|31004) {return Err(Cause::ScopeChanged);}
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(Cause::InvalidPacket);}
        if !matches!(command,31001|31004|11211)&&values!=json!({}) {return Err(Cause::ScopeChanged);}

        #[cfg(all(test,windows))]
        boss_query_r3.phase("precheck");
        self.bossrealm_check(matches!(command,31001|31004),command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let end=(began+Duration::from_secs(if matches!(command,11025|11000){10}else if command==20030{3}else{6})).min(invocation.admission.deadline()?);let end=bound.map_or(end,|bound|end.min(bound));if began>=end{return Err(Cause::Timeout);}
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None,last_received:None});
        #[cfg(all(test,windows))]
        boss_query_r3.began(self.sequence);

        let stop=self.stop.clone();

        #[cfg(all(test,windows))]
        boss_query_r3.phase("write-or-collect");
        if matches!(command,10500..=10503) {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            #[cfg(all(test,windows))]
            boss_query_r3.phase("post-bag-current");
            self.bossrealm_check(false,false,true)?;
            let query=self.bossrealm.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            let source=if command==10300 && !state.pushed_wallet {AssetRead::Server}else{AssetRead::SessionPair};
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,Box::pin(self.send_inner(command,&body,source)))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            #[cfg(all(test,windows))]
            if command==11025 {
                let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(point,_)|*point=="primary-roster-sent"){slot.take()}else{None}});
                if let Some((_,hook))=hook {hook(invocation.admission.cancel().clone());}
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};
            // Preserve the original1199 refresh-before-ready phase, separately
            // from the actual receive anchor used for quiet.
            let mut clock_precheck=true;
            let quiet=Duration::from_millis(if matches!(command,11025|11000){600}else{250});
            loop {
                let query=self.bossrealm.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                #[cfg(all(test,windows))]
                boss_query_r3.observed(self.sequence,query.replies.len(),query.written);
                let ready=expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                if command==31001 && ready && query.replies.len()==1 && invocation.admission.daily().is_some()
                    && query.replies[0].data.as_ref().is_some_and(|v|v["code"]==1) {
                    self.bossrealm_check(false,false,false)?;
                    break;
                }
                let original_last=query.last_received;
                let expired=Instant::now()>=end;
                let complete=ready&&self.buffer.is_empty()&&original_last.is_some_and(|(_,at)|Instant::now()>=at+quiet&&at+quiet<=end);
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
                    let through=self.sequence;
                    #[cfg(all(test,windows))]
                    quiet_hook_r5("candidate",command,began,original_last);
                    self.bossrealm_check(false,absent_primary,true)?;
                    #[cfg(all(test,windows))]
                    quiet_hook_r5("after-current",command,began,original_last);
                    // Retain the original final current/drain checks. Input
                    // consumed after them still belongs to this live query and
                    // must reset its full original250/600ms quiet interval.
                    self.drain_recruit_input().map_err(|error|error.cause)?;
                    let now=Instant::now();
                    if now>=invocation.admission.deadline()?{return Err(Cause::ScopeChanged);}
                    let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
                    if let Some(cause)=state.failure{return Err(cause);}
                    let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.sequence!=through||query.last_received!=original_last{
                        if now>=end{return Err(Cause::Timeout);}continue;
                    }
                    if !self.buffer.is_empty(){return Err(Cause::ScopeChanged);}
                    if absent_primary{
                        if !query.written||query.wire.is_none()||!query.replies.is_empty(){return Err(Cause::ScopeChanged);}
                    }else{
                        if now>=end{return Err(Cause::Timeout);}
                        let ready=expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                        let at=query.last_received.ok_or(Cause::ScopeChanged)?.1;
                        if !ready||now<at+quiet||at+quiet>end{continue;}
                    }
                    #[cfg(all(test,windows))]
                    quiet_closed_r5(command,began,query.last_received,now,absent_primary);
                    break;
                }

        #[cfg(all(test,windows))]
        boss_query_r3.phase("loop-current");
                self.bossrealm_check(false,command==1199&&clock_precheck,false)?;
                if ready{clock_precheck=false;}
                let query=self.bossrealm.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                let ready=expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                let due=if ready&&self.buffer.is_empty(){query.last_received.ok_or(Cause::ScopeChanged)?.1+quiet}else{end};
                let input=self.stonedun_reads.input_counter();
                #[cfg(all(test,windows))]
                boss_query_r3.phase("read-or-quiet-wait");
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due.min(end))=>{},
                    value=self.read_actor_observed_packet(&input)=>{
                        let packet=value.map_err(|e|e.cause)?;let received_at=Instant::now();
                        self.remember_received_at(packet,received_at).map_err(|e|e.cause)?;clock_precheck=!ready;
                    },
                }
            }
        }
        let state=self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !matches!(command,31001|31004) {
            let wire=query.wire.ok_or(Cause::ScopeChanged)?;
            if state.owner.as_ref().is_some_and(|o|o.0.wire.load(Ordering::SeqCst)==2){state.control_records.push(domain::Control{trigger:0,command,floor:query.floor,through:self.sequence,body:query.body.clone(),wire:wire.clone()});}
            state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire,push:None});}
        #[cfg(all(test,windows))]
        boss_query_r3.returned(self.sequence,query.replies.len(),query.written);
        Ok(query.replies)
    }
    #[inline(never)]
    fn bossrealm_snapshot(&mut self)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>>+Send+'_>>{
        Box::pin(self.bossrealm_snapshot_inner())
    }
    fn bossrealm_push_at_cursor(&self,role:&crate::login::gateway::Role)->Result<domain::push::Witness,Cause>{
        let proof=self.boss_wallet_push.witness(role,self.sequence).map_err(|_|Cause::ScopeChanged)?;
        let(identity,assets)=proof.replay(&self.codec,role,self.sequence).map_err(|_|Cause::InvalidPacket)?;
        let wallet=self.wallet.snapshot();let coins=self.coins.snapshot();
        let values=wallet.values().ok_or(Cause::ScopeChanged)?;let coin=coins.values().ok_or(Cause::ScopeChanged)?;
        if proof.nonce_text()!=format!("{:?}",self.session_nonce)||wallet.session_nonce()!=self.session_nonce
            ||coins.session_nonce()!=self.session_nonce||coins.cursor()!=self.sequence
            ||values.full_baseline().sequence()!=coin.full_baseline().sequence()
            ||assets["gold"]!=values.gold().value()||assets["red_gold"]!=values.red_gold().value()||assets["coin"]!=coin.coin().value()
            ||self.latest_assets.as_ref().and_then(|v|v.data.as_ref())!=Some(&assets)||self.latest_role.as_ref().and_then(|p|p.data.as_ref())!=Some(&identity){
            return Err(Cause::ScopeChanged);
        }
        Ok(proof)
    }
    async fn bossrealm_snapshot_inner(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        #[cfg(all(test,windows))]
        let mut boss_wall_r3=crate::bossrealm::cost_r3::Wall::new("snapshot",self.bossrealm.as_ref().map(|state|state.invocation.run),self.sequence);

        let mut collected=Instant::now();
        self.bossrealm_clock_turn().await?;
        let floor=self.sequence;let start=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        self.bossrealm_query(1199,json!({})).await?;
        let primary=self.bossrealm_query(11025,json!({})).await?;
        if primary.is_empty(){
            // The query above proved a full original10s empty window. No realm,
            // bag, role or formation was sampled before that wait. Keep the
            // proof, refresh in the same scope, then collect all material anew.
            self.bossrealm_query(1199,json!({})).await?;
            collected=Instant::now();
            self.bossrealm_query(11000,json!({})).await?;
        }
        self.bossrealm_query(1199,json!({})).await?;
        self.bossrealm_query(31000,json!({})).await?;
        for command in [10500,10501]{self.bossrealm_query(command,json!({})).await?;}
        self.bossrealm_query(1199,json!({})).await?;
        for command in [10502,10503]{self.bossrealm_query(command,json!({})).await?;}
        // Fixed, recorded native refresh windows split long readonly batches.
        // The old9s signed-read bound and original15s collection bound stay.
        self.bossrealm_query(1199,json!({})).await?;
        self.bossrealm_query(11211,json!({"type":0})).await?;
        self.bossrealm_query(20030,json!({})).await?;
        if !self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.pushed_wallet{
            self.bossrealm_query(10300,json!({})).await?;
        }
        self.bossrealm_query(1199,json!({})).await?;
        self.bossrealm_query(31000,json!({})).await?;
        self.bossrealm_query(11211,json!({"type":0})).await?;
        self.bossrealm_clock_turn().await?;
        self.bossrealm_query(1199,json!({})).await?;
        self.bossrealm_check(false,false,true).map_err(|cause|{#[cfg(all(test,windows))]crate::bossrealm::cost_r3::note("legacy.actor.14",format_args!("BOSS_SNAPSHOT_DIAGNOSTIC final_check={:?}",cause));cause})?;
        let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let mut reads=state.reads[start..].to_vec();
        if state.pushed_wallet{
            let last=reads.last_mut().filter(|r|r.command==1199&&r.through==self.sequence).ok_or(Cause::ScopeChanged)?;
            last.push=Some(self.bossrealm_push_at_cursor(state.invocation.admission.role())?);
        }

        #[cfg(all(test,windows))]
        boss_wall_r3.phase("domain.native_snapshot");
        let(snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|reason|{
            #[cfg(all(test,windows))]
            crate::bossrealm::cost_r3::note("legacy.native_snapshot",format_args!("reason={} reads={} packets={}",reason,reads.len(),packets.len()));
            let _=reason;Cause::ScopeChanged})?;

        #[cfg(all(test,windows))]
        boss_wall_r3.phase("terminal-day-or-age");
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60){
            #[cfg(all(test,windows))]
            crate::bossrealm::cost_r3::note("legacy.actor.16",format_args!("BOSS_SNAPSHOT_DIAGNOSTIC terminal_day={:?} original_day={:?} elapsed={:?}",crate::spending::server_day(i64::from(time)).ok(),state.invocation.admission.day(),collected.elapsed()));
            return Err(Cause::ScopeChanged);}
        
        #[cfg(all(test,windows))]
        boss_wall_r3.returned(self.sequence);
Ok((snapshot,packets,reads,collected))
    }

    async fn bossrealm_owned(&mut self,invocation:&Arc<Invocation>,report:&mut BossrealmReport)->Result<(),Cause>{
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if invocation.admission.options().writes()&&journal.bossrealm_pending().map_err(|_|Cause::ScopeChanged)?{report.pending=true;return Ok(());}
        let options=invocation.admission.options();let mut progress=domain::Progress::default();
        self.bossrealm_clock_turn().await?;
        let floor=self.sequence;
        self.bossrealm_query(1199,json!({})).await?;
        self.bossrealm_query(31000,json!({})).await?;
        self.bossrealm_check(false,false,true)?;
        let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=&state.frames[state.frames.partition_point(|p|p.sequence<=floor)..];
        let(current,at)=domain::readonly_snapshot(&self.codec,packets,&state.reads).map_err(|_|Cause::InvalidPacket)?;
        if crate::spending::server_day(i64::from(at)).ok()!=Some(invocation.admission.day()?){return Err(Cause::ScopeChanged);}
        let(label,disposition)=opening_action(&current,options).map_err(|_|Cause::InvalidPacket)?;
        let wallet_observed=state.pushed_wallet&&self.bossrealm_push_at_cursor(invocation.admission.role())
            .and_then(|w|w.agrees_with(&self.codec,packets).map_err(|_|Cause::InvalidPacket)).is_ok();
        report.opening=Some(json!({"state":current,"observedAt":at,"status":label,"walletPushVerified":wallet_observed}));
        if let Some(disposition)=disposition{
            report.initial=Some(json!({"state":current}));report.last=report.initial.clone();
            report.daily=NativeDailyBossrealmFacts::no_action(invocation,packets,&state.reads,at,disposition)?;
            return Ok(());
        }
        // A positive status only selects the full snapshot path. It never authorizes a write.
        let mut terminal=self.bossrealm_snapshot().await?;report.initial=Some(terminal.0.evidence());report.last=Some(terminal.0.evidence());
        let mut disposition=if options.dry{crate::daily_complete::StepDisposition::Preview}else if !options.writes(){crate::daily_complete::StepDisposition::ConfiguredNoAction}else{crate::daily_complete::StepDisposition::AlreadySatisfied};
        loop{
            let(before,packets,reads,collected)=terminal;
            let Some(plan)=before.plan(options,&progress).map_err(|reason|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.owner-next-plan",&reason);Cause::InvalidPacket})? else{
                report.daily=NativeDailyBossrealmFacts::capture(invocation,&before,&packets,&reads,&mut report.terminals,disposition)?;break;
            };
            let owner=BossrealmOwner(Arc::new(OriginalBossrealm{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,policy:None,
                plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            {let state=self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=Some(owner.clone());state.controls.clear();state.control_records.clear();state.pending.clear();state.initialized=None;state.skipped=false;state.settlement=None;state.battle_window=None;state.progress_at=None;}
            #[cfg(all(test,windows))]test_point("before-journal-create",&owner);
            invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.reserve_bossrealm(&owner,||self.bossrealm_final(&owner,false).map_err(|e|e.to_string())).map_err(|reason|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.reserve-original-permit",&reason);Cause::ScopeChanged})?;
            let permit=Arc::new(Mutex::new(permit));self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.bossrealm_final(&owner,false).map_err(|e|e.to_string())).map_err(|reason|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.handoff-original-permit",&reason);Cause::ScopeChanged})?;
            #[cfg(all(test,windows))]test_point("after-handed",&owner);
            let replies=self.bossrealm_query(owner.plan().command(),owner.plan().values()).await?;
            if replies.len()!=1{return Err(Cause::ScopeChanged);}let code=replies[0].data.as_ref().and_then(|value|value["code"].as_u64()).ok_or(Cause::InvalidPacket)?;
            if owner.plan().phase==domain::Phase::Fight&&code==1{self.bossrealm_battle().await?;}
            let after_tuple=self.bossrealm_snapshot().await?;let(after,after_packets,after_reads,after_at)=&after_tuple;
            let cursor=self.sequence;let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;let controls=state.control_records.clone();
            let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=domain::delivered(&self.codec,owner.snapshot(),after,owner.plan(),&replies[0],&history,floor,&controls,false,after_reads,owner.reads()).map_err(|reason|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.postread-domain-delivered",&reason);Cause::ScopeChanged})?;
            // A result is counted only after native COMMIT, or recovered from
            // that exact COMMIT on failure. Pure observed JSON cannot count it.
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,after_packets,after_reads,&controls,facts.clone(),||{
                self.bossrealm_check(false,false,true).map_err(|e|e.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60){
                    #[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.complete-postread-age-or-cursor",&format_args!("actual={} original={} age_us={}",self.sequence,cursor,after_at.elapsed().as_micros()));
                    return Err("Original BOSS-secret postread changed".into());}invocation.current()
            }).map_err(|reason|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.complete-original-transaction",&reason);Cause::ScopeChanged})?;
            report.retain(&facts);report.last=Some(after.evidence());report.facts.push(facts.clone());
            report.terminals.push(NativeTerminal{owner:owner.clone(),permit:permit.clone(),history,after:after_packets.clone(),reads:after_reads.clone(),controls});
            {let state=self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;state.battle_window=None;}
            #[cfg(all(test,windows))]test_point("after-confirmed-attempt",&owner);
            if facts["rejected"]==true{
                report.daily=NativeDailyBossrealmFacts::capture(invocation,after,after_packets,after_reads,&mut report.terminals,crate::daily_complete::StepDisposition::ExplicitRejection)?;
                report.stopped=Some("BOSS秘境明确拒绝，独立确认未交付后停止，未重发".into());break;
            }
            progress.fights+=facts["fights"].as_u64().ok_or(Cause::InvalidPacket)?as u32;
            progress.claims+=facts["claims"].as_u64().ok_or(Cause::InvalidPacket)?as u32;
            if owner.plan().phase==domain::Phase::Fight{progress.visited.insert(owner.plan().temple);}
            disposition=crate::daily_complete::StepDisposition::Confirmed;terminal=after_tuple;
        }Ok(())
    }

    #[inline(never)]
    pub(in crate::transport) fn bossrealm_message(&mut self,message:BossrealmMessage)->std::pin::Pin<Box<dyn std::future::Future<Output=bool>+Send+'_>>{
        Box::pin(self.bossrealm_message_inner(message))
    }
    async fn bossrealm_message_inner(&mut self,message:BossrealmMessage)->bool {
        #[cfg(all(test,windows))]
        let mut boss_wall_r3=crate::bossrealm::cost_r3::Wall::new("run",None,self.sequence);

        let BossrealmMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.festivalclaim_stage.as_ref().is_some_and(|stage|!stage.reported())||self.festivalclaim_send.is_some()||self.endless2.is_some()||self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.bossrealm.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.guildbox.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        // Keep one evidence format for the invocation, including both sides of every write.
        self.bossrealm=Some(BossrealmState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,pushed_wallet:self.latest_assets.is_some(),failure:None,query:None,reads:Vec::new(),owner:None,permit:None,controls:std::collections::VecDeque::new(),control:None,pending:std::collections::BTreeMap::new(),initialized:None,skipped:false,settlement:None,battle_window:None,progress_at:None,control_records:Vec::new(),attempts:Vec::new()});
        
        #[cfg(all(test,windows))]
        boss_wall_r3.bind_run(invocation.run);
let mut report=BossrealmReport::default();let result=Box::pin(self.bossrealm_owned(&invocation,&mut report)).await;
        let mut entered=false;
        if let Some(state)=&self.bossrealm {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_bossrealm(owner).map_err(|reason|{#[cfg(all(test,windows))]self.bossrealm_diagnostic_refusal_r3("r4.recover-original-permit",&reason);Cause::ScopeChanged})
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
            if let Ok((snapshot,packets,reads))=last{report.daily=NativeDailyBossrealmFacts::capture_original(&invocation,&snapshot,&packets,&reads,&mut report.terminals,crate::daily_complete::StepDisposition::ReadFailed).ok().flatten();}
        }
        if let Err(cause)=result{if report.daily.is_none()&&!report.pending&&report.facts.is_empty(){if let Some(state)=self.bossrealm.as_ref(){report.daily=NativeDailyBossrealmFacts::before_write_failure(&invocation,state,cause).ok().flatten();}}}
        if let Err(cause)=result {
            let query=self.bossrealm.as_ref().and_then(|s|s.query.as_ref());
            let stage=query.and_then(|q|match q.command {
                1199=>Some("核对服务器时间"), 11025|11000=>Some("读取伙伴"), 31000=>Some("读取秘境状态"),
                10500..=10503=>Some("读取背包"), 11211=>Some("读取阵容"), 20030=>Some("读取战斗状态"),
                10300=>Some(match (q.replies.iter().any(|p|p.command==10301),q.replies.iter().any(|p|p.command==10302)) {
                    (false,false)=>"读取当前角色和资产",(true,false)=>"等候当前资产回包",(false,true)=>"等候当前角色回包",
                    (true,true)=>"核对当前角色和资产"
                }), _=>None,
            });
            report.stopped=Some(match stage {Some(stage)=>format!("{stage}失败：{cause}"),None=>cause.to_string()});
        }
        report.attempted=self.bossrealm.as_ref().map(|s|s.attempts.clone()).unwrap_or_default();report.realm=self.bossrealm.as_ref().and_then(|s|s.owner.as_ref()).map(|o|o.plan().temple).or_else(||report.facts.last().and_then(|f|f["temple"].as_u64()).and_then(|t|u32::try_from(t).ok())).unwrap_or(0);
        let unfinished_query=self.bossrealm.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.bossrealm.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();

        #[cfg(all(test,windows))]
        boss_wall_r3.returned(self.sequence);
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.bossrealm=None;let _=reply.send(Ok(report));fatal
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
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='bossrealm_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM bossrealm_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target||matches!(target,"control_wire"|"control_written")&&state["controls"].as_array().and_then(|v|v.last()).is_some_and(|c|c["written"]==(target=="control_written")){let hook=COMMIT_BOSSREALM.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl BossrealmReport {fn retain(&mut self,facts:&Value){self.used+=(facts["fights"].as_u64().unwrap_or(0)+facts["claims"].as_u64().unwrap_or(0))as u32;
 self.fights+=facts["fights"].as_u64().unwrap_or(0)as u32;self.claims+=facts["claims"].as_u64().unwrap_or(0)as u32;}}

impl Actor {
    pub(in crate::transport) fn bossrealm_socket_entering(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure> {
        let Some(state)=self.bossrealm.as_ref() else{return Ok(None);};
        let mutation=matches!(command,31001|31004);
        if !mutation&&state.control.is_none(){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        test_point(if mutation{"before-socket-enter"}else{"control-socket-entering"},&owner);
        if mutation{self.bossrealm_final(&owner,true).map_err(Failure::from)?;}
        else{self.bossrealm_check(true,false,true).map_err(Failure::from)?;}
        let control=if mutation{None}else{
            let state=self.bossrealm.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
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
            self.bossrealm_final(&owner,true).map_err(Failure::from)?;
            if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            self.bossrealm.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.attempts.push(command);
        }else {
            self.bossrealm_check(true,false,true).map_err(Failure::from)?;
            let state=self.bossrealm.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let(_,held,end,record)=state.control.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if *held!=command||Instant::now()>=*end||record.as_ref()!=control.as_ref()||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
        }
        Ok(Some(guard))
    }
}

impl Actor {
    #[inline(never)]
    fn bossrealm_battle(&mut self)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<(),Cause>>+Send+'_>>{
        Box::pin(self.bossrealm_battle_inner())
    }
    async fn bossrealm_battle_inner(&mut self)->Result<(),Cause>{
        let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;let owner=state.owner.as_ref().filter(|owner|owner.plan().phase==domain::Phase::Fight).ok_or(Cause::ScopeChanged)?;
        let ack=state.frames.iter().rev().find(|packet|packet.command==31001&&packet.data.as_ref().is_some_and(|value|value["code"]==1)).ok_or(Cause::ScopeChanged)?;
        let window=state.battle_window.as_ref().ok_or(Cause::ScopeChanged)?;let began=window.accepted_at;
        let absolute=window.deadline(owner.attempt(),ack.sequence)?.min(state.invocation.admission.deadline()?);
        loop{
            let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
            // The passive reader owns partial frames. The strict drain still
            // runs before controls, queries and publication of the settlement.
            let final_input_check=state.settlement.is_some()||!state.controls.is_empty();
            self.bossrealm_check(false,false,final_input_check)?;
            let state=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?;
            if Instant::now()>=absolute{return Err(Cause::Timeout);}
            if state.settlement.is_some()&&state.pending.is_empty()&&state.controls.is_empty()&&state.control.is_none(){return Ok(());}
            let idle=state.progress_at.unwrap_or(began)+Duration::from_secs(20);let end=absolute.min(idle);
            if Instant::now()>=end{return Err(Cause::Timeout);}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh{self.bossrealm_query_bounded(1199,json!({}),Some(end)).await?;continue;}
            if let Some((trigger,command))=self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?.controls.pop_front(){
                if !matches!(command,10958|20001|20028|20019|20005){return Err(Cause::ScopeChanged);}
                self.bossrealm.as_mut().ok_or(Cause::ScopeChanged)?.control=Some((trigger,command,end.min(Instant::now()+Duration::from_secs(10)),None));
                let invocation=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();
                let body=domain::control_body(&self.codec,command).map_err(|_|Cause::InvalidPacket)?;
                tokio::select!{biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,
                }continue;
            }
            let invocation=self.bossrealm.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                packet=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    let packet=packet.map_err(|_|Cause::Timeout)?.map_err(|error|{
                        #[cfg(all(test,windows))]
                        self.bossrealm_diagnostic_refusal_r3("battle.read",&error);
                        error.cause
                    })?;
                    self.remember(packet).map_err(|error|{
                        #[cfg(all(test,windows))]
                        self.bossrealm_diagnostic_refusal_r3("battle.remember",&error);
                        error.cause
                    })?;
                },
                _=tokio::time::sleep_until(refresh.min(end))=>{},
            }
        }
    }

}

struct NativeTerminal {owner:BossrealmOwner,permit:Arc<Mutex<BossrealmPermit>>,history:Vec<Packet>,after:Vec<Packet>,reads:Vec<domain::Read>,controls:Vec<domain::Control>}
/// Only the actual producer above constructs this opaque same-owner terminal.
pub(crate) struct NativeDailyBossrealmFacts {step:Arc<crate::daily_complete::DailyStep>,admission:BossrealmAdmission,
    terminal:Option<domain::Snapshot>,packets:Vec<Packet>,reads:Vec<domain::Read>,terminals:Vec<NativeTerminal>,at:i64,
    disposition:crate::daily_complete::StepDisposition,read_only:bool,failure:Option<Cause>,not_sent:Option<(BossrealmOwner,BossrealmPermit)>,unreserved:Option<BossrealmOwner>}
impl NativeDailyBossrealmFacts {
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
    fn no_action(invocation:&Arc<Invocation>,packets:&[Packet],reads:&[domain::Read],at:u32,disposition:crate::daily_complete::StepDisposition)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.current().map_err(|_|Cause::ScopeChanged)?;
        let value=Self{step,admission:invocation.admission.clone(),terminal:None,packets:packets.to_vec(),reads:reads.to_vec(),terminals:Vec::new(),at:i64::from(at),
            disposition,read_only:true,failure:None,not_sent:None,unreserved:None};value.require_step(&value.step).map_err(|_|Cause::ScopeChanged)?;Ok(Some(value))
    }
    fn before_write_failure(invocation:&Arc<Invocation>,state:&BossrealmState,cause:Cause)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.original().map_err(|_|Cause::ScopeChanged)?;
        step.read_original(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;let at=step.started_at();step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        let mut unreserved=None;
        let not_sent=if let Some(owner)=&state.owner{
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
            match journal.recover_bossrealm(owner).map_err(|_|Cause::ScopeChanged)? {
                Some(permit)=>{if !permit.not_sent_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}Some((owner.clone(),permit))},
                None=>{if state.permit.is_some(){return Err(Cause::ScopeChanged);}owner.journal_current().map_err(|_|Cause::ScopeChanged)?;unreserved=Some(owner.clone());None},
            }
        }else{if state.permit.is_some(){return Err(Cause::ScopeChanged);}None};
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:None,packets:state.frames.clone(),reads:state.reads.clone(),terminals:Vec::new(),at,
            disposition:crate::daily_complete::StepDisposition::ReadFailed,read_only:false,failure:Some(cause),not_sent,unreserved}))
    }
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="bossrealm"||step.nonce()!=self.admission.nonce(){return Err("Foreign original Bossrealm DAILY step".into());}
        step.read_original(self.admission.nonce())?;self.admission.original()?;step.check_native_time(self.at)?;
        if self.read_only{
            if self.terminal.is_some()||!self.terminals.is_empty()||self.failure.is_some()||self.not_sent.is_some()||self.unreserved.is_some(){return Err("Invalid BOSS-secret readonly fact".into());}
            let(state,at)=domain::readonly_snapshot(Codec::bundled().map_err(|error|error.to_string())?,&self.packets,&self.reads)?;
            let expected=opening_action(&state,self.admission.options())?.1.ok_or("BOSS秘境还有可执行操作")?;
            if i64::from(at)!=self.at||self.disposition!=expected{return Err("Original BOSS-secret readonly fact changed".into());}return Ok(());
        }
        let Some(terminal)=&self.terminal else{
            if self.failure.is_none()||!self.terminals.is_empty()||self.disposition!=crate::daily_complete::StepDisposition::ReadFailed{return Err("Invalid Bossrealm read failure fact".into());}
            if let Some((owner,permit))=&self.not_sent{owner.never_entered()?;if !permit.not_sent_original().map_err(|e|e.to_string())?{return Err("Original Bossrealm not_sent changed".into());}}
            if let Some(owner)=&self.unreserved {
                if self.not_sent.is_some(){return Err("Bossrealm failed custody is inconsistent".into());}
                owner.never_entered()?;let role=owner.admission().role();let identity=owner.admission().identity()?;
                let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.recover_bossrealm(owner).map_err(|e|e.to_string())?.is_some(){return Err("Original Bossrealm pre-reserve attempt changed".into());}
            }
            for packet in &self.packets{crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|e|e.to_string())?,packet).map_err(|e|e.to_string())?;}return Ok(());
        };
        if self.failure.is_some()||self.not_sent.is_some()||self.unreserved.is_some(){return Err("Invalid Bossrealm terminal/failure combination".into());}
        if self.reads.last().and_then(|r|r.push.as_ref()).is_some_and(|w|w.nonce_text()!=format!("{:?}",self.admission.nonce())){return Err("BOSS秘境战后资产不属于原连接".into());}
        let (actual,time)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&self.packets,&self.reads)?;
        if &actual!=terminal||i64::from(time)!=self.at{return Err("Original Bossrealm DAILY terminal changed".into());}
        for terminal in &self.terminals{
            terminal.owner.original()?;let permit=terminal.permit.lock().map_err(|_|"Original Bossrealm receipt poisoned")?;
            if !permit.terminal_original().map_err(|e|e.to_string())?{return Err("Original Bossrealm receipt not terminal".into());}
            let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&terminal.after,&terminal.reads)?;
            let ack=terminal.history.iter().find(|p|p.command==terminal.owner.plan().command()).ok_or("Original Bossrealm ACK missing")?;
            domain::delivered(Codec::bundled().map_err(|e|e.to_string())?,terminal.owner.snapshot(),&after,terminal.owner.plan(),ack,&terminal.history,
                terminal.owner.packets().last().ok_or("Original Bossrealm before missing")?.sequence,&terminal.controls,self.admission.options().skip,&terminal.reads,terminal.owner.reads())?;
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn pending(&self)->bool{false}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{self.disposition.clone()}
}

// An accepted native31001 binds exactly one attempt's wait. It neither
// refreshes native authority nor changes any surrounding query deadline.
struct BattleWindow{attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant,end:Instant}
impl BattleWindow{
 fn accepted(attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant)->Result<Self,Cause>{if attempt.is_nil()||ack_sequence==0{return Err(Cause::ScopeChanged);}let end=accepted_at.checked_add(Duration::from_secs(180)).ok_or(Cause::ScopeChanged)?;Ok(Self{attempt,ack_sequence,accepted_at,end})}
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
 fn bossrealm_diagnostic_refusal_r3(&self,phase:&'static str,cause:&impl std::fmt::Debug){
  crate::bossrealm::cost_r3::metadata(phase,cause,self.sequence,self.buffer.len(),self.bossrealm.as_ref().and_then(|state|state.query.as_ref().map(|query|(query.command,query.floor,query.replies.len(),query.written,query.began.elapsed().as_micros()))),self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_micros()),json!({"hasOwner":self.bossrealm.as_ref().is_some_and(|state|state.owner.is_some()),"hasPermit":self.bossrealm.as_ref().is_some_and(|state|state.permit.is_some())}));
 }
}


#[cfg(all(test,windows))]
#[derive(Default)]
pub(crate) struct QuietTraceR5{pub(crate) packets:Vec<QuietPacketR5>,pub(crate) closed:Vec<QuietClosedR5>}
#[cfg(all(test,windows))]
pub(crate) struct QuietPacketR5{pub(crate) query:u16,pub(crate) command:u16,pub(crate) began:Instant,pub(crate) sequence:u64,pub(crate) at:Instant}
#[cfg(all(test,windows))]
pub(crate) struct QuietClosedR5{pub(crate) command:u16,pub(crate) began:Instant,pub(crate) last:Option<(u64,Instant)>,pub(crate) closed:Instant,pub(crate) absent_primary:bool}
#[cfg(all(test,windows))]
type QuietHookR5=(&'static str,u16,Box<dyn FnOnce(Instant,Option<(u64,Instant)>)>);
#[cfg(all(test,windows))]
thread_local!{
    static QUIET_TRACE_R5:std::cell::RefCell<Option<Arc<Mutex<QuietTraceR5>>>>=const{std::cell::RefCell::new(None)};
    static QUIET_HOOK_R5:std::cell::RefCell<Option<QuietHookR5>>=const{std::cell::RefCell::new(None)};
}
#[cfg(all(test,windows))]
pub(crate) struct QuietCaptureR5;
#[cfg(all(test,windows))]
impl Drop for QuietCaptureR5{fn drop(&mut self){QUIET_TRACE_R5.with(|slot|{slot.borrow_mut().take();});QUIET_HOOK_R5.with(|slot|{slot.borrow_mut().take();});}}
#[cfg(all(test,windows))]
pub(crate) fn capture_quiet_r5()->(QuietCaptureR5,Arc<Mutex<QuietTraceR5>>){
    let trace=Arc::new(Mutex::new(QuietTraceR5::default()));QUIET_TRACE_R5.with(|slot|assert!(slot.borrow_mut().replace(trace.clone()).is_none()));(QuietCaptureR5,trace)
}
#[cfg(all(test,windows))]
pub(crate) fn set_quiet_hook_r5(stage:&'static str,command:u16,hook:Box<dyn FnOnce(Instant,Option<(u64,Instant)>)>){
    assert!(["received","candidate","after-current"].contains(&stage));QUIET_HOOK_R5.with(|slot|assert!(slot.borrow_mut().replace((stage,command,hook)).is_none()));
}
#[cfg(all(test,windows))]
fn quiet_hook_r5(stage:&str,command:u16,began:Instant,last:Option<(u64,Instant)>){
    let hook=QUIET_HOOK_R5.with(|slot|{if slot.borrow().as_ref().is_some_and(|(wanted,cmd,_)|*wanted==stage&&*cmd==command){slot.borrow_mut().take()}else{None}});
    if let Some((_,_,hook))=hook{hook(began,last);}
}
#[cfg(all(test,windows))]
fn quiet_packet_r5(query:u16,command:u16,began:Instant,sequence:u64,at:Instant){
    QUIET_TRACE_R5.with(|slot|{if let Some(trace)=slot.borrow().as_ref(){let mut trace=trace.lock().unwrap();assert!(trace.packets.len()<256);trace.packets.push(QuietPacketR5{query,command,began,sequence,at});}});
}
#[cfg(all(test,windows))]
fn quiet_closed_r5(command:u16,began:Instant,last:Option<(u64,Instant)>,closed:Instant,absent_primary:bool){
    QUIET_TRACE_R5.with(|slot|{if let Some(trace)=slot.borrow().as_ref(){let mut trace=trace.lock().unwrap();assert!(trace.closed.len()<64);trace.closed.push(QuietClosedR5{command,began,last,closed,absent_primary});}});
}
