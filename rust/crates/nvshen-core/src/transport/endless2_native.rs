//! One sealed original endless2 invocation on the existing Actor/socket.
use super::*;
use crate::{endless2 as domain,economic::{Journal,endless2::EndlessPermit},
    login::service::endless2::EndlessAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};
#[cfg(all(test,windows))]
#[path="endless2_ct_costs.rs"]
mod ct_costs;

#[cfg(all(test,windows))]
type EndlessHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<EndlessHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&EndlessOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {recheck:bool,asset_source:AssetRead,admission:EndlessAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody}
impl Invocation {
    fn original(&self)->Result<(),String> {
        self.admission.original()?;self.journal.original()?;
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _ct_runtime_cost=ct_costs::span("invocation.current");
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original endless2 caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        Ok(())
    }
}
struct OriginalEndless {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,policy:Option<crate::spending::Policy>,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8,entered:AtomicBool}
#[derive(Clone)]
pub(crate) struct EndlessOwner(Arc<OriginalEndless>);
impl EndlessOwner {
    fn resume_has_unbased_settlement(&self)->bool{
        self.plan().phase==domain::Mode::Resume&&self.packets().iter().any(|packet|packet.command==20006
            &&packet.data.as_ref().and_then(|v|v["item_rewards"].as_array()).is_none_or(|rows|!rows.is_empty()))
    }
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1||self.0.entered.load(Ordering::SeqCst) {return Err("Endless wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&EndlessAdmission {&self.0.invocation.admission}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {seconds:u64,command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct EndlessState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<EndlessOwner>,permit:Option<Arc<Mutex<EndlessPermit>>>,active_control:Option<ActiveControl>}
impl EndlessState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet){
        let result=(||{self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=16384{return Err(Cause::ScopeChanged);}self.cursor=packet.sequence;
            self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            domain::native(codec,packet).map_err(|_|Cause::InvalidPacket)?;self.frames.push(packet.clone());
            if matches!(packet.command,10102|10310|23904|23906|23908|23909){return Err(Cause::ScopeChanged);}
            let reconnect_battle=self.invocation.recheck && matches!(packet.command,20000|20002|20004|20006|20013|20020|20027)
                && packet.data.as_ref().is_some_and(|v|v["combat_type"]==11)
                && self.query.as_ref().is_some_and(|q|q.command==20060 && q.written && packet.sequence>q.floor);
            if !reconnect_battle && matches!(packet.command,20000|20002|20004|20006|20013|20020|20027|23911|20001|20028|20022|10957)&&self.owner.is_none()&&(self.invocation.admission.options().mode!=domain::Mode::Resume||self.invocation.admission.options().dry){return Err(Cause::ScopeChanged);}
            let related=match packet.command{10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),1199|10400|20060|23900|11211|11025|11000|10500|10501|10502|10503|23901|23910=>Some(packet.command),_=>None};
            let related=if matches!(packet.command,23900|23910)&&self.query.as_ref().is_none_or(|q|q.command!=packet.command)&&(self.owner.is_some()||self.invocation.admission.options().mode==domain::Mode::Resume){None}else{related};
            // A reconnect can push the active buff offer alongside combat status.
            // Retain it in frames, never use it as the status reply.
            let related=if self.invocation.recheck && packet.command==23910 &&
                self.query.as_ref().is_some_and(|q|q.command==20060 && q.written && packet.sequence>q.floor) {
                domain::first_buff(packet.data.as_ref().ok_or(Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?;
                None
            } else {related};
            if let Some(command)=related{let query=self.query.as_mut().filter(|q|q.command==command&&q.written&&packet.sequence>q.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505|11025|11000)&&query.replies.iter().any(|p|p.command==packet.command)||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|p|p.command==command){return Err(Cause::ScopeChanged);}query.replies.push(packet.clone());}
            if packet.command==23901{let owner=self.owner.as_ref().ok_or(Cause::ScopeChanged)?;if owner.plan().phase==domain::Mode::Resume||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged);}self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;}
            Ok(())})();if let Err(cause)=result{self.failure.get_or_insert(cause);}
    }

}
pub(in crate::transport) struct EndlessMessage {recheck:Option<String>,admission:EndlessAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<EndlessReport,Error>>,live:Arc<AtomicBool>}
impl EndlessMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct EndlessReport {pub(crate) used:u32,pub(crate) participations:u32,pub(crate) settlements:u32,pub(crate) gold:u32,pub(crate) red_gold:u32,pub(crate) daily:Option<NativeDailyEndlessFacts>,terminals:Vec<NativeTerminal>,confirmed_attempts:std::collections::BTreeSet<uuid::Uuid>,pub(crate) pending:bool,
    pub(crate) rotation_closed:bool,pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>}
impl Session {
    pub(crate) async fn run_endless2(&self,admission:EndlessAdmission,cancel:&CancellationToken)->Result<EndlessReport,Error> {
        self.endless_message(admission,cancel,None).await
    }
    pub(crate) async fn recheck_daily_endless(&self,admission:EndlessAdmission,cancel:&CancellationToken,attempt:String)->Result<(),String>{
        let report=self.endless_message(admission,cancel,Some(attempt)).await.map_err(|e|e.to_string())?;
        if let Some(why)=report.stopped{return Err(why);}
        if report.pending || report.participations!=1 && !report.facts.iter().any(|v|v["status"]=="checked_uncredited"){return Err("无尽日常尚未确认参与".into());}
        Ok(())
    }
    async fn endless_message(&self,admission:EndlessAdmission,cancel:&CancellationToken,recheck:Option<String>)->Result<EndlessReport,Error>{
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Endless(Box::new(EndlessMessage {admission,cancel:cancel.clone(),reply,live,recheck})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn endless2_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        self.endless2_check_stage(control,refresh,drain,&mut "开始")
    }
    fn endless2_check_stage(&mut self,control:bool,refresh:bool,drain:bool,stage:&mut &'static str)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _ct_runtime_cost=ct_costs::span("actor.check");
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in [1197u16,1199,10300,10301,10302,10305,10400,10500,10501,10502,10503,10504,10505,10510,10511,10512,11000,11025,11211,10957,10958,20000,20001,20002,20004,20005,20006,20013,20019,20020,20022,20027,20028,20060,23900,23901,23902,23910,23911]{
            if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())||self.codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){return Err(Cause::InvalidPacket);}
        }

        let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        *stage="调用身份"; invocation.current().map_err(|_|Cause::ScopeChanged)?;
        *stage="读取推送"; if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;
        *stage="接收游标"; if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        *stage="活动时钟"; invocation.admission.clock_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        *stage="调用期限"; if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        *stage="调用身份"; invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    fn endless2_final(&mut self,owner:&EndlessOwner,own_output:bool)->Result<(),Cause> {
        self.endless2_final_stage(owner, own_output, &mut "开始")
    }
    fn endless2_final_stage(&mut self,owner:&EndlessOwner,own_output:bool,stage:&mut &'static str)->Result<(),Cause> {
        *stage="角色与账本";
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        *stage="连接及活动复核";
        self.endless2_check_stage(true,false,true,stage)?;
        *stage="服务器时间";
        let now=owner.admission().native_now_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;if !owner.plan().clock_valid(now) {return Err(Cause::ScopeChanged);}
        *stage="快照一致性";
        let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged);}
        *stage="请求内容及期限";
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(query.seconds) {return Err(Cause::ScopeChanged);}}
        *stage="最终角色复核";
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn endless2_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure>{
        let Some(state)=&self.endless2 else{if matches!(command,23901|23911){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        let admission=state.invocation.admission.clone();if state.active_control.is_some(){self.endless2_control_final(command,body).map_err(Failure::from)?;return admission.send_permit().map(Some).map_err(|_|Cause::ScopeChanged.into());}
        if command==23911{return Err(Cause::ScopeChanged.into());}let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written{return Err(Cause::ScopeChanged.into());}
        if command==23901{let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.endless2_final(&owner,false).map_err(Failure::from)?;}else{self.endless2_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Cause::ScopeChanged.into())
    }

    pub(in crate::transport) fn endless2_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.endless2 else{return Ok(None);};
        let control=if let Some(control)=&state.active_control{
            if control.request.command()!=command||control.body!=body||control.selected_cursor!=self.sequence||control.stage.load(Ordering::SeqCst)!=0{return Err(Cause::ScopeChanged.into());}true
        }else{
            let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            if query.command!=command||query.body!=body||query.written||query.floor!=self.sequence{return Err(Cause::ScopeChanged.into());}command==23901
        };
        state.invocation.admission.signing_time_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }

    pub(in crate::transport) fn endless2_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure>{
        let Some(state)=&self.endless2 else{if matches!(command,23901|23911){return Err(Cause::ScopeChanged.into());}return Ok(());};
        if state.active_control.is_some(){self.endless2_control_final(command,body).map_err(Failure::from)?;let state=self.endless2.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let control=state.active_control.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if control.stage.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}let trigger=state.frames.iter().find(|p|p.sequence==control.request.trigger()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;let clock=state.frames.iter().rev().find(|p|p.command==1199).ok_or_else(||Failure::from(Cause::ScopeChanged))?;let proof=domain::ControlWire{trigger:trigger.sequence,trigger_command:trigger.command,trigger_body:trigger.body.to_vec(),trigger_data:trigger.data.clone().ok_or_else(||Failure::from(Cause::InvalidPacket))?,clock_sequence:clock.sequence,clock_body:clock.body.to_vec(),clock_data:clock.data.clone().ok_or_else(||Failure::from(Cause::InvalidPacket))?,command,values:control.request.values(),floor,body:body.to_vec(),wire:wire.to_vec(),written:false,read:control.read.clone()};
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_wire(proof,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;return Ok(());}
        if command==23901{let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;self.endless2_final(&owner,true).map_err(Failure::from)?;
        }else{self.endless2_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.endless2.as_mut().and_then(|s|s.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;if query.floor!=floor||query.body!=body||query.wire.is_some(){return Err(Cause::ScopeChanged.into());}query.wire=Some(wire.to_vec());Ok(())
    }

    pub(in crate::transport) fn endless2_written(&mut self,command:u16)->Result<(),Failure>{
        let Some(state)=&mut self.endless2 else{if matches!(command,23901|23911){return Err(Cause::ScopeChanged.into());}return Ok(());};
        if let Some(control)=&state.active_control{if command!=control.request.command()||control.stage.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}let owner=state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_written(control.request.trigger(),command,||owner.original()).map_err(|_|Failure::from(Cause::ScopeChanged))?;return Ok(());}
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;if query.command!=command||query.written{return Err(Cause::ScopeChanged.into());}query.written=true;
        if command==23901&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}Ok(())
    }

    async fn endless2_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let invocation=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
        let deadline=invocation.admission.deadline()?;
        if invocation.recheck || invocation.admission.daily().is_some(){
            // While only waiting for the next read there is no write boundary.
            // A server push may still be in flight; drain complete frames once
            // just before the query, using the bounded partial-frame reader.
            self.endless2_check(false,true,false)?;
            self.wait_daily_clock(sampled,deadline,&invocation.cancel).await?;
            return self.endless2_check(false,true,true);
        }
        let end=(sampled+Duration::from_secs(1)).min(deadline);
        while Instant::now()<end {
            self.endless2_check(false,true,true)?;let invocation=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.endless2_check(false,true,true)
    }
    async fn endless2_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        #[cfg(all(test,windows))]
        let _ct_runtime_cost=ct_costs::span("query");
        if !matches!(command,1199|10300|10400|10500|10501|10502|10503|23900|11211|11025|11000|20060|23910|23901) {return Err(Cause::ScopeChanged);}
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(Cause::InvalidPacket);}
        if !matches!(command,11211|20060|23901)&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        self.endless2_check(command==23901,command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.endless2.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let seconds=match command{11211=>9,23900|11000=>7,23901|11025|23910=>8,20060 if invocation.admission.options().mode!=domain::Mode::Daily=>8,_=>6};let end=(began+Duration::from_secs(seconds)).min(invocation.admission.deadline()?);
        state.query=Some(Query {seconds,command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None});
        let stop=self.stop.clone();
        // Bind the source once. A solicited initial wallet cannot serve as its
        // own postread. On a new login use the newly pushed role and wallet.
        let assets=invocation.asset_source;
        if matches!(command,10500..=10503) {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            self.endless2_check(false,false,true)?;
            let query=self.endless2.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,Box::pin(self.send_inner(command,&body,assets)))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.endless2_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.endless2.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
                if ready {let at=*last.get_or_insert(Instant::now());if Instant::now()>=at+Duration::from_millis(250) {break;}}
                let due=last.map_or(end,|at|at+Duration::from_millis(250)).min(end);let input=self.stonedun_reads.input_counter();
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due),if ready=>{},
                    value=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                        self.remember(value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;
                        // A single challenge acknowledgement cannot have continuation frames.
                        // Keep checking for duplicates without extending the drain on unrelated pushes.
                        if ready && command != 23901 { last=Some(Instant::now()); }
                    },
                }
            }
            self.endless2_check(false,false,true)?;
        }
        let state=self.endless2.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if command!=23901 {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }
    async fn endless2_snapshot(&mut self,before:bool)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        self.endless2_clock_turn().await?;let collected=Instant::now();let floor=self.sequence;let start=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        let options=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.options().clone();self.endless2_query(1199,json!({})).await?;
        let mut satisfied=false;let mut active=false;
        let checking=self.endless2.as_ref().is_some_and(|s|s.invocation.recheck);
        if checking || options.mode==domain::Mode::Daily{let daily=self.endless2_query(10400,json!({})).await?;if daily.len()!=1{return Err(Cause::ScopeChanged);}satisfied=domain::daily_finish(daily[0].data.as_ref().ok_or(Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?>0;}
        if !options.dry && (checking && !satisfied || before && !satisfied || !before && options.mode!=domain::Mode::Daily){
            let status=self.endless2_query(20060,json!({"combat_type":11})).await?;if status.len()!=1{return Err(Cause::ScopeChanged);}active=domain::combat_status(status[0].data.as_ref().ok_or(Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?==1;
        }
        if before&&!satisfied&&!active&&options.mode==domain::Mode::Daily{options.check_selection().map_err(|_|Cause::InvalidPacket)?;}
        if !before||!satisfied&&!active&&options.mode!=domain::Mode::Resume{
            let state=self.endless2_query(23900,json!({})).await?;if state.len()!=1{return Err(Cause::ScopeChanged);}let select=domain::selected(state[0].data.as_ref().ok_or(Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?;
            if before{if let Some(select)=select{let formation=self.endless2_query(11211,json!({"type":33+select})).await?;if formation.len()!=1{return Err(Cause::ScopeChanged);}let role=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.role();
                let team=domain::saved_team(formation[0].data.as_ref().ok_or(Cause::InvalidPacket)?,role.rid,&role.server_id,select).map_err(|_|Cause::InvalidPacket)?;
                if team.is_empty(){let partners=self.endless2_query(11025,json!({})).await?;if partners.len()!=1{return Err(Cause::ScopeChanged);}if partners[0].data.as_ref().and_then(|v|v["partners"].as_array()).is_none_or(|v|v.is_empty()){self.endless2_query(11000,json!({})).await?;}}
            }}
        }
        // Refresh within the same bounded collection; never extend its15s
        // origin or the invocation's original deadline/day/nonce.
        self.endless2_clock_turn().await?;self.endless2_query(1199,json!({})).await?;
        for command in [10500,10501]{self.endless2_query(command,json!({})).await?;}
        self.endless2_clock_turn().await?;self.endless2_query(1199,json!({})).await?;
        for command in [10502,10503,10300]{self.endless2_query(command,json!({})).await?;}
        self.endless2_clock_turn().await?;self.endless2_query(1199,json!({})).await?;self.endless2_check(false,false,true)?;
        let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;let packets=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let(snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|_reason|{
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CU_NATIVE phase=snapshot-native before={before}; reason={_reason}; collected_ms={}; reads={:?}; packets={:?}",collected.elapsed().as_millis(),reads.iter().map(|r|(r.command,r.floor,r.through)).collect::<Vec<_>>(),packets.iter().map(|p|(p.command,p.sequence)).collect::<Vec<_>>());
            Cause::ScopeChanged
        })?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60){
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CU_NATIVE phase=snapshot-day-or-age before={before}; collected_ms={}; time={time}; read_count={}",collected.elapsed().as_millis(),reads.len());
            return Err(Cause::ScopeChanged);
        }Ok((snapshot,packets,reads,collected))
    }

    async fn endless2_recheck(&mut self,invocation:&Arc<Invocation>,attempt:&str,report:&mut EndlessReport)->Result<(),Cause>{
        let role=invocation.admission.role();
        let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let day=invocation.admission.day()?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        let (snapshot,packets,reads,started)=self.endless2_snapshot(false).await?;
        if let Some(status)=snapshot.status.as_ref() {
            if domain::daily_finish(snapshot.daily.as_ref().ok_or(Cause::InvalidPacket)?).map_err(|_|Cause::InvalidPacket)?==0 {
                let active=domain::combat_status(status).map_err(|_|Cause::InvalidPacket)?==1;
                if active {
                    report.stopped=Some("无尽试炼仍在战斗，日常尚未记入，未重复挑战".into());
                    return Err(Cause::ScopeChanged);
                }
            }
        }
        let cursor=self.sequence;
        let credited=journal.recheck_daily_endless(day,attempt,&packets,&reads,||{
            self.endless2_check(false,false,true).map_err(|e|e.to_string())?;
            if cursor!=self.sequence || started.elapsed()>=crate::run_scope::live_window(15,60){return Err("无尽复核数据已变化".into());}
            invocation.current()
        }).map_err(|why|{report.stopped=Some(why);Cause::ScopeChanged})?;
        report.participations=u32::from(credited);
        if !credited {report.facts.push(json!({"status":"checked_uncredited","participations":0,"grantsReplay":false}));}
        Ok(())
    }
    async fn endless2_owned(&mut self,invocation:&Arc<Invocation>,report:&mut EndlessReport)->Result<(),Cause>{
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;let options=invocation.admission.options();
        if options.writes()&&journal.endless2_pending().map_err(|_|Cause::ScopeChanged)?{report.pending=true;return Ok(());}if options.dry&&options.mode==domain::Mode::Resume{report.last=Some(json!({"previewResume":true,"queries":0,"mutations":0}));return Ok(());}
        if options.writes() && options.mode==domain::Mode::Daily && !invocation.recheck {
            // Warm validated records before taking a snapshot. Reservation and send still recheck under lock.
            let _ = journal.preflight_daily_endless(invocation.admission.day()?);
        }
        let(before,packets,reads,collected)=self.endless2_snapshot(true).await?;report.last=Some(before.evidence());
        if options.dry{before.preview(options).map_err(|_|Cause::InvalidPacket)?;report.daily=NativeDailyEndlessFacts::capture(invocation,&before,&packets,&reads,&mut report.terminals,crate::daily_complete::StepDisposition::Preview)?;return Ok(());}
        let Some(plan)=before.plan(options,&domain::Progress::default()).map_err(|_|Cause::ScopeChanged)?else{
            use crate::daily_complete::StepDisposition;
            let satisfied=options.mode==domain::Mode::Daily
                && before.daily.as_ref().is_some_and(|v|domain::daily_finish(v).is_ok_and(|f|f>0));
            let disposition=if satisfied{StepDisposition::AlreadySatisfied}else{StepDisposition::Deferred};
            report.daily=NativeDailyEndlessFacts::capture(invocation,&before,&packets,&reads,&mut report.terminals,disposition)?;
            if !satisfied{
                report.rotation_closed=before.state.as_ref().is_some_and(|state|state["select_type"]==0);
                report.stopped=Some(if report.rotation_closed{"当前无尽轮换未开放，未挑战或更改类型"}
                    else{"无尽轮换状态未确认，未挑战或更改类型"}.into());
            }
            return Ok(());
        };
        let owner=EndlessOwner(Arc::new(OriginalEndless{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,policy:None,plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0),entered:AtomicBool::new(false)}));self.endless2.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
        #[cfg(all(test,windows))]test_point("before-journal-create",&owner);
        invocation.journal.ensure_present().map_err(|_|{report.stopped=Some("无尽试炼：账本检查失败".into());Cause::ScopeChanged})?;owner.current().map_err(|_|{report.stopped=Some("无尽试炼：角色复核失败".into());Cause::ScopeChanged})?;let mut detail = None;
        let permit = journal.reserve_endless2(&owner, || {
            let mut stage = "开始";
            self.endless2_final_stage(&owner, false, &mut stage).map_err(|e| {
                detail = Some(format!("发送前复核失败[{stage}]：{e}，采集后 {}ms，选定后 {}ms，序号变化={}，缓冲字节={}",
                    owner.0.collected.elapsed().as_millis(), owner.0.selected.elapsed().as_millis(),
                    owner.0.packets.last().is_none_or(|p| p.sequence != self.sequence), self.buffer.len()));
                e.to_string()
            })
        }).map_err(|e| {
            report.stopped = Some(format!("无尽试炼：挑战登记失败：{}", detail.unwrap_or_else(|| e.to_string())));
            Cause::ScopeChanged
        })?;
        let permit=Arc::new(Mutex::new(permit));self.endless2.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());permit.lock().map_err(|_|{report.stopped=Some("无尽试炼：预约锁定失败".into());Cause::ScopeChanged})?.handed(||self.endless2_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|{report.stopped=Some("无尽试炼：挑战移交失败".into());Cause::ScopeChanged})?;
        #[cfg(all(test,windows))]test_point("after-handed",&owner);
        let mut ack=None;if owner.plan().phase!=domain::Mode::Resume{let replies=self.endless2_query(23901,owner.plan().values()).await?;if replies.len()!=1{return Err(Cause::ScopeChanged);}ack=Some(replies[0].clone());}
        let rejected=ack.as_ref().is_some_and(|p|p.data.as_ref().is_some_and(|v|v["code"]!=1));if !rejected{if owner.plan().phase==domain::Mode::Daily{self.endless2_first_buff(&owner).await?;}else{self.endless2_battle(&owner).await?;}}
        #[cfg(all(test,windows))]
        eprintln!("ENDLESS_CU_NATIVE phase=before-terminal-snapshot mode={:?}; cursor={}; native_age_ms={:?}",owner.plan().phase,self.sequence,self.native_clock.as_ref().map(|clock|clock.sampled_at_for_test().elapsed().as_millis()));
        let after_tuple=self.endless2_snapshot(false).await?;let(after,after_packets,after_reads,after_at)=&after_tuple;let cursor=self.sequence;let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;
        let history=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();let during=state.reads.iter().filter(|r|r.floor>=floor&&r.floor<after_reads.first().map_or(u64::MAX,|r|r.floor)).cloned().collect::<Vec<_>>();let controls=permit.lock().map_err(|_|Cause::ScopeChanged)?.controls().map_err(|_|Cause::ScopeChanged)?;
        let facts=domain::delivered(&self.codec,owner.snapshot(),after,owner.plan(),ack.as_ref(),&history,floor,&controls,owner.packets(),owner.reads()).map_err(|_reason|{
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CU_NATIVE phase=terminal-delivered reason={_reason}; mode={:?}; history={:?}; controls={:?}; during={:?}; after_reads={:?}",owner.plan().phase,
                history.iter().map(|p|(p.command,p.sequence)).collect::<Vec<_>>(),controls.iter().map(|c|(c.command,c.trigger,c.floor,c.written)).collect::<Vec<_>>(),
                during.iter().map(|r|(r.command,r.floor,r.through)).collect::<Vec<_>>(),after_reads.iter().map(|r|(r.command,r.floor,r.through)).collect::<Vec<_>>());
            Cause::ScopeChanged
        })?;
        permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,after_packets,after_reads,&during,facts.clone(),||{self.endless2_check(false,false,true).map_err(|e|e.to_string())?;if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60){
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CU_NATIVE phase=complete-callback-cursor-or-age expected_cursor={cursor}; actual_cursor={}; after_age_ms={}",self.sequence,after_at.elapsed().as_millis());
            return Err("Original endless2 postread changed".into());}invocation.current()}).map_err(|_reason|{
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CU_NATIVE phase=terminal-complete-transaction reason={_reason:?}; mode={:?}; after_age_ms={}; cursor={}",owner.plan().phase,after_at.elapsed().as_millis(),self.sequence);
            Cause::ScopeChanged
        })?;
        report.retain_for(&owner,&facts);report.last=Some(after.evidence());report.terminals.push(NativeTerminal{owner:owner.clone(),permit:permit.clone(),history,after:after_packets.clone(),reads:after_reads.clone()});
        {let state=self.endless2.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;}
        report.daily=NativeDailyEndlessFacts::capture(invocation,after,after_packets,after_reads,&mut report.terminals,if rejected{crate::daily_complete::StepDisposition::ExplicitRejection}else{crate::daily_complete::StepDisposition::Confirmed})?;if rejected{report.stopped=Some("無盡試煉挑战明确拒绝，未重发或更改阵营".into());}Ok(())
    }

    pub(in crate::transport) async fn endless2_message(&mut self,message:EndlessMessage)->bool {
        #[cfg(all(test,windows))]
        ct_costs::begin();
        let EndlessMessage {admission,cancel,reply,live,recheck}=message;
        let initialized=(|| {
            if self.festivalclaim_stage.as_ref().is_some_and(|stage|!stage.reported())||self.festivalclaim_send.is_some()||self.pass_native_active()||self.bossrealm.is_some()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.element.is_some()||self.pyramid.is_some()||self.heaven.is_some()||self.guildbox.is_some()||self.endless2.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            let asset_source=if self.latest_role.is_some() && self.latest_assets.as_ref().is_some_and(|s|s.data.is_some()) {
                AssetRead::SessionPair
            } else { AssetRead::Server };
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,recheck:recheck.is_some(),asset_source}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.endless2=Some(EndlessState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None,active_control:None});
        let mut report=EndlessReport::default();let result=if let Some(attempt)=recheck {
            Box::pin(self.endless2_recheck(&invocation,&attempt,&mut report)).await
        }else{Box::pin(self.endless2_owned(&invocation,&mut report)).await};
        let mut entered=false;
        if let Some(state)=&self.endless2 {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1||owner.0.entered.load(Ordering::SeqCst);
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_endless2(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            if facts["partial"]==true {report.pending=true;}report.retain_for(owner,&facts);report.last=Some(last);
                            if let Ok(Some((history,after,reads)))=original.confirmed_parts_original(){if !report.terminals.iter().any(|terminal|terminal.owner.attempt()==owner.attempt()){
                                report.terminals.push(NativeTerminal{owner:owner.clone(),permit:Arc::new(Mutex::new(original)),history,after,reads});}}

                        },
                        Ok(None) if !entered&&!owner.resume_has_unbased_settlement()=>{if original.not_sent().is_err() {report.pending=true;}},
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
            if let Ok((snapshot,packets,reads))=last{report.daily=NativeDailyEndlessFacts::capture_original(&invocation,&snapshot,&packets,&reads,&mut report.terminals,crate::daily_complete::StepDisposition::ReadFailed).ok().flatten();}
        }
        if let Err(cause)=result{if report.daily.is_none()&&!report.pending&&report.facts.is_empty(){if let Some(state)=self.endless2.as_ref(){report.daily=NativeDailyEndlessFacts::before_write_failure(&invocation,state,cause).ok().flatten();}}}
        if let Err(cause)=result {
            #[cfg(all(test,windows))]
            {
                let state=self.endless2.as_ref();
                eprintln!("ENDLESS_CT_REFUSAL cause={cause:?}; used={}; participations={}; settlements={}; pending={}; query={:?}; control={:?}; frames={:?}; buffer={}; native_age_ms={:?}; mode={:?}; wait={}",
                    report.used,report.participations,report.settlements,report.pending,
                    state.and_then(|s|s.query.as_ref()).map(|q|(q.command,q.began.elapsed().as_millis(),q.floor,q.replies.iter().map(|p|(p.command,p.sequence)).collect::<Vec<_>>())),
                    state.and_then(|s|s.active_control.as_ref()).map(|c|(c.request.command(),c.request.trigger(),c.selected.elapsed().as_millis(),c.selected_cursor,c.stage.load(Ordering::SeqCst))),
                    state.map(|s|s.frames.iter().rev().take(16).map(|p|(p.command,p.sequence)).collect::<Vec<_>>()),self.buffer.len(),
                    self.native_clock.as_ref().map(|clock|clock.sampled_at_for_test().elapsed().as_millis()),invocation.admission.options().mode,invocation.admission.options().wait);
                ct_costs::report();
            }
            let state=self.endless2.as_ref();
            let stage=state.and_then(|s|s.query.as_ref()).map(|q|format!("请求 {}",q.command))
                .or_else(||state.and_then(|s|s.reads.last()).map(|r|format!("读取 {} 后",r.command)))
                .unwrap_or_else(||"准备".into());
            let progress=state.and_then(|s|s.frames.iter().rev().find(|p|p.command==10400))
                .and_then(|p|domain::daily_finish(p.data.as_ref()?).ok());
            let read_count=state.map_or(0,|s|s.reads.len());
            let failed=state.is_some_and(|s|s.failure.is_some());
            let last=state.and_then(|s|s.frames.last()).map(|p|p.command);
            report.stopped.get_or_insert_with(||format!("{stage}：{cause}（已读 {read_count}，90018={progress:?}，末帧={last:?}，帧异常={failed}）"));
        }
        let unfinished_query=self.endless2.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=!self.buffer.is_empty()||(entered&&self.endless2.as_ref().is_some_and(|state|state.failure.is_some()));
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.endless2=None;let _=reply.send(Ok(report));fatal
    }
}

#[cfg(all(test,windows))]
thread_local! {static COMMIT_ENDLESS2:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    eprintln!("ENDLESS_CU_COMMIT armed={phase}");
    COMMIT_ENDLESS2.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_ENDLESS2.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='endless2_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM endless2_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target||matches!(target,"control_wire"|"control_written")&&state["controls"].as_array().and_then(|v|v.last()).is_some_and(|c|c["written"]==(target=="control_written")){eprintln!("ENDLESS_CU_COMMIT fired={target}; original_state={}; control_count={}",state["state"],state["controls"].as_array().map_or(0,Vec::len));let hook=COMMIT_ENDLESS2.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl EndlessReport{    fn retain_for(&mut self,owner:&EndlessOwner,facts:&Value){if !self.confirmed_attempts.insert(owner.attempt()){return;}self.used+=facts["done"].as_u64().unwrap_or(0)as u32;self.participations+=facts["participations"].as_u64().unwrap_or(0)as u32;self.settlements+=facts["settlements"].as_u64().unwrap_or(0)as u32;self.facts.push(facts.clone());}
}

impl Actor {    pub(in crate::transport) fn endless2_socket_entering(&mut self,command:u16)->Result<Option<crate::economic::endless2::EndlessSocketGuard>,Failure>{
        let Some(state)=&self.endless2 else{if matches!(command,23901|23911){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        let control_active=state.active_control.is_some();
        if !control_active&&command!=23901{return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let body=if let Some(control)=&state.active_control{control.body.clone()}else{self.codec.encode(command,&owner.plan().values()).map_err(|_|Failure::from(Cause::InvalidPacket))?};
        if control_active{
            #[cfg(all(test,windows))]test_point("control-socket-entering",&owner);
            let held=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.socket_guard(command,self.sequence,&body,||self.endless2_control_final(command,&body).map_err(|e|e.to_string())).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let control=self.endless2.as_ref().and_then(|s|s.active_control.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if control.stage.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            owner.0.entered.store(true,Ordering::SeqCst);return Ok(Some(held));
        }
        #[cfg(all(test,windows))]test_point("socket-entering",&owner);
        let held=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.socket_guard(command,self.sequence,&body,||self.endless2_final(&owner,true).map_err(|e|e.to_string())).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        if owner.plan().phase==domain::Mode::Resume||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
        owner.0.entered.store(true,Ordering::SeqCst);Ok(Some(held))
    }
}

struct NativeTerminal {owner:EndlessOwner,permit:Arc<Mutex<EndlessPermit>>,history:Vec<Packet>,after:Vec<Packet>,reads:Vec<domain::Read>}
/// Only the actual producer above constructs this opaque same-owner terminal.
pub(crate) struct NativeDailyEndlessFacts {step:Arc<crate::daily_complete::DailyStep>,admission:EndlessAdmission,
    terminal:Option<domain::Snapshot>,packets:Vec<Packet>,reads:Vec<domain::Read>,terminals:Vec<NativeTerminal>,at:i64,
    disposition:crate::daily_complete::StepDisposition,failure:Option<Cause>,not_sent:Option<(EndlessOwner,Option<EndlessPermit>)>}
impl NativeDailyEndlessFacts {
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
    fn before_write_failure(invocation:&Arc<Invocation>,state:&EndlessState,cause:Cause)->Result<Option<Self>,Cause>{
        let Some(step)=invocation.admission.daily().cloned()else{return Ok(None);};invocation.original().map_err(|_|Cause::ScopeChanged)?;
        step.read_original(invocation.admission.nonce()).map_err(|_|Cause::ScopeChanged)?;let at=step.started_at();step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;
        let not_sent=if let Some(owner)=&state.owner{
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.recover_endless2(owner).map_err(|_|Cause::ScopeChanged)?;
            if let Some(permit)=&permit{if !permit.not_sent_original().map_err(|_|Cause::ScopeChanged)?{return Err(Cause::ScopeChanged);}}
            owner.never_entered().map_err(|_|Cause::ScopeChanged)?;Some((owner.clone(),permit))
        }else{if state.permit.is_some(){return Err(Cause::ScopeChanged);}None};
        Ok(Some(Self{step,admission:invocation.admission.clone(),terminal:None,packets:state.frames.clone(),reads:state.reads.clone(),terminals:Vec::new(),at,
            disposition:crate::daily_complete::StepDisposition::ReadFailed,failure:Some(cause),not_sent}))
    }
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="endless2"||step.nonce()!=self.admission.nonce(){return Err("Foreign original Endless DAILY step".into());}
        step.read_original(self.admission.nonce())?;self.admission.original()?;step.check_native_time(self.at)?;
        let Some(terminal)=&self.terminal else{
            if self.failure.is_none()||!self.terminals.is_empty()||self.disposition!=crate::daily_complete::StepDisposition::ReadFailed{return Err("Invalid Endless read failure fact".into());}
            if let Some((owner,permit))=&self.not_sent{owner.never_entered()?;
                if let Some(permit)=permit{if !permit.not_sent_original().map_err(|e|e.to_string())?{return Err("Original Endless not_sent changed".into());}}
                else{let role=owner.admission().role();let identity=owner.admission().identity()?;let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                    if journal.recover_endless2(owner).map_err(|e|e.to_string())?.is_some(){return Err("Original Endless no-attempt proof changed".into());}}}
            // Invalid raw bytes may be the reason this read failed. They remain
            // private failure evidence, never a terminal resource/sender proof.
            if self.failure!=Some(Cause::InvalidPacket){for packet in &self.packets{crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|e|e.to_string())?,packet).map_err(|e|e.to_string())?;}}return Ok(());
        };
        if self.failure.is_some()||self.not_sent.is_some(){return Err("Invalid Endless terminal/failure combination".into());}
        let (actual,time)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&self.packets,&self.reads)?;
        if &actual!=terminal||i64::from(time)!=self.at{return Err("Original Endless DAILY terminal changed".into());}
        for terminal in &self.terminals{
            terminal.owner.original()?;let permit=terminal.permit.lock().map_err(|_|"Original Endless receipt poisoned")?;
            if !permit.terminal_original().map_err(|e|e.to_string())?{return Err("Original Endless receipt not terminal".into());}
            let (after,_)=domain::native_snapshot(Codec::bundled().map_err(|e|e.to_string())?,self.admission.role(),&terminal.after,&terminal.reads)?;
            domain::delivered(Codec::bundled().map_err(|e|e.to_string())?,terminal.owner.snapshot(),&after,terminal.owner.plan(),terminal.history.iter().find(|p|p.command==23901),&terminal.history,
                terminal.owner.packets().last().ok_or("Original Endless before missing")?.sequence,&permit.controls().map_err(|e|e.to_string())?,terminal.owner.packets(),terminal.owner.reads())?;
        }Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn pending(&self)->bool{false}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{self.disposition.clone()}
}

struct ActiveControl{request:domain::ControlRequest,body:Vec<u8>,selected:Instant,selected_cursor:u64,stage:AtomicU8,read:Option<domain::Read>}
impl Actor{
    fn endless2_control_final(&mut self,command:u16,body:&[u8])->Result<(),Cause>{self.endless2_check(true,false,true)?;let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;let owner=state.owner.as_ref().ok_or(Cause::ScopeChanged)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
        let control=state.active_control.as_ref().ok_or(Cause::ScopeChanged)?;if state.query.is_some()||control.selected_cursor!=self.sequence||control.request.command()!=command||control.body!=body||control.body!=self.codec.encode(command,&control.request.values()).map_err(|_|Cause::InvalidPacket)?||control.selected.elapsed()>=crate::run_scope::live_window(10, 45)||!self.buffer.is_empty()||control.stage.load(Ordering::SeqCst)>1||!state.frames.iter().any(|p|p.sequence==control.request.trigger()){return Err(Cause::ScopeChanged);}
        if owner.plan().phase!=domain::Mode::Resume&&owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged);}owner.current().map_err(|_|Cause::ScopeChanged)
    }
    async fn endless2_control(&mut self,request:domain::ControlRequest,read:Option<domain::Read>)->Result<(),Cause>{
        #[cfg(all(test,windows))]
        let _ct_runtime_cost=ct_costs::span("control");
        self.endless2_check(true,false,true)?;let body=self.codec.encode(request.command(),&request.values()).map_err(|_|Cause::InvalidPacket)?;let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;let owner=state.owner.as_ref().ok_or(Cause::ScopeChanged)?;
        let mut replay=domain::BattleReplay::new(owner.plan(),read.as_ref().map(|_|request.trigger()));replay.prime(&self.codec,state.frames.iter().find(|p|p.command==23901),owner.snapshot()).map_err(|_|Cause::InvalidPacket)?;let floor=if owner.plan().phase==domain::Mode::Resume{owner.reads().iter().find(|r|r.command==20060).ok_or(Cause::ScopeChanged)?.floor}else{owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence};for packet in state.frames.iter().filter(|p|p.sequence>floor){replay.observe(&self.codec,packet).map_err(|_reason|{
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CT_REPLAY point=control-selection request={} trigger={} frame={} sequence={} reason={_reason}",request.command(),request.trigger(),packet.command,packet.sequence);
            Cause::InvalidPacket
        })?;}
        if replay.settlement.is_some()||replay.requests.iter().filter(|r|*r==&request).count()!=1||matches!(request.command(),23911|20001|20028|20022)&&state.frames.iter().any(|p|p.command==request.command()&&p.sequence>request.trigger())||state.permit.as_ref().ok_or(Cause::ScopeChanged)?.lock().map_err(|_|Cause::ScopeChanged)?.controls().map_err(|_|Cause::ScopeChanged)?.iter().any(|c|c.trigger==request.trigger()&&c.command==request.command()){
            #[cfg(all(test,windows))]
            eprintln!("ENDLESS_CT_CONTROL point=selection-refused command={} trigger={} settlement={} offered={} prior_ack_after_trigger={} frames={}",request.command(),request.trigger(),replay.settlement.is_some(),replay.requests.iter().filter(|r|*r==&request).count(),state.frames.iter().any(|p|p.command==request.command()&&p.sequence>request.trigger()),state.frames.len());
            return Err(Cause::ScopeChanged);
        }
        let state=self.endless2.as_mut().ok_or(Cause::ScopeChanged)?;if state.query.is_some()||state.active_control.is_some(){return Err(Cause::ScopeChanged);}let invocation=state.invocation.clone();let command=request.command();state.active_control=Some(ActiveControl{request,body:body.clone(),selected:Instant::now(),selected_cursor:self.sequence,stage:AtomicU8::new(0),read});
        let end=(Instant::now()+Duration::from_secs(if command==23911{9}else{6})).min(invocation.admission.deadline()?);let stop=self.stop.clone();
        tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,}
        let state=self.endless2.as_mut().ok_or(Cause::ScopeChanged)?;if state.active_control.as_ref().is_none_or(|c|c.stage.load(Ordering::SeqCst)!=2){return Err(Cause::ScopeChanged);}state.active_control=None;self.endless2_check(false,false,true)
    }
    async fn endless2_battle(&mut self,owner:&EndlessOwner)->Result<(),Cause>{
        #[cfg(all(test,windows))]
        let _ct_runtime_cost=ct_costs::span("battle");
        let invocation=owner.0.invocation.clone();let mut replay=domain::BattleReplay::new(owner.plan(),None);let mut cursor=if owner.plan().phase==domain::Mode::Resume{owner.reads().iter().find(|r|r.command==20060).ok_or(Cause::ScopeChanged)?.floor}else{owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence};
        let primary=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.frames.iter().find(|p|p.command==23901).cloned();replay.prime(&self.codec,primary.as_ref(),owner.snapshot()).map_err(|_|Cause::InvalidPacket)?;
        let began=Instant::now();let end=(began+Duration::from_secs(u64::from(invocation.admission.options().wait))).min(invocation.admission.deadline()?);let mut progress=began;let mut markers=std::collections::BTreeSet::new();
        loop{self.endless2_check(false,false,true)?;if Instant::now()>=end||progress.elapsed()>=Duration::from_secs(20){return Err(Cause::Timeout);}let packets=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.frames.iter().filter(|p|p.sequence>cursor).cloned().collect::<Vec<_>>();
            for packet in packets{let offers=replay.observe(&self.codec,&packet).map_err(|_reason|{
                #[cfg(all(test,windows))]
                eprintln!("ENDLESS_CT_REPLAY point=battle frame={} sequence={} reason={_reason}",packet.command,packet.sequence);
                Cause::InvalidPacket
            })?;cursor=packet.sequence;
                if matches!(packet.command,20000|20002|20004|20006|20013|20020|20027|23911){progress=Instant::now();}else if packet.command==23902{let value=domain::native(&self.codec,&packet).map_err(|_|Cause::InvalidPacket)?;if markers.insert(domain::n(value,"round").map_err(|_|Cause::InvalidPacket)?){progress=Instant::now();}}
                for request in offers{self.endless2_control(request,None).await?;}if replay.settlement.is_some(){replay.terminal().map_err(|_|Cause::ScopeChanged)?;return Ok(());}
            }
            if self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at().elapsed()>=Duration::from_secs(1){self.endless2_query(1199,json!({})).await?;continue;}
            let due=end.min(progress+Duration::from_secs(20)).min(Instant::now()+Duration::from_millis(500));let input=self.stonedun_reads.input_counter();let stop=self.stop.clone();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due)=>{},value=self.read_actor_observed_packet(&input)=>{self.remember(value.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
    }
    async fn endless2_first_buff(&mut self,owner:&EndlessOwner)->Result<(),Cause>{
        // The challenge and its durable receipt can consume the previous clock window.
        // Refresh before the offer so the offer and selection stay contiguous.
        self.endless2_clock_turn().await?;
        self.endless2_query(1199,json!({})).await?;
        let replies=self.endless2_query(23910,json!({})).await?;if replies.len()!=1{return Err(Cause::ScopeChanged);}let reply=&replies[0];let value=domain::native(&self.codec,reply).map_err(|_|Cause::InvalidPacket)?;if domain::first_buff(value).map_err(|_|Cause::InvalidPacket)?.is_none(){return Ok(());}
        let state=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?;let read=state.reads.last().filter(|r|r.command==23910).cloned().ok_or(Cause::ScopeChanged)?;let mut replay=domain::BattleReplay::new(owner.plan(),Some(reply.sequence));let mut request=None;
        replay.prime(&self.codec,state.frames.iter().find(|p|p.command==23901),owner.snapshot()).map_err(|_|Cause::InvalidPacket)?;
        for packet in state.frames.iter().filter(|p|p.sequence>owner.packets().last().map_or(u64::MAX,|p|p.sequence)){for offered in replay.observe(&self.codec,packet).map_err(|_|Cause::InvalidPacket)?{if request.replace(offered).is_some(){return Err(Cause::ScopeChanged);}}}
        let invocation=owner.0.invocation.clone();let end=(Instant::now()+Duration::from_secs(9)).min(invocation.admission.deadline()?);let floor=self.sequence;self.endless2_control(request.ok_or(Cause::ScopeChanged)?,Some(read)).await?;let stop=self.stop.clone();let mut ready=None;
        loop{self.endless2_check(false,false,false)?;if Instant::now()>=end{return Err(Cause::Timeout);}let matches=self.endless2.as_ref().ok_or(Cause::ScopeChanged)?.frames.iter().filter(|p|p.command==23911&&p.sequence>floor).collect::<Vec<_>>();if matches.len()>1{return Err(Cause::ScopeChanged);}if let Some(reply)=matches.first(){if domain::n(domain::native(&self.codec,reply).map_err(|_|Cause::InvalidPacket)?,"code").map_err(|_|Cause::InvalidPacket)?!=1{return Err(Cause::ScopeChanged);}let at=*ready.get_or_insert(Instant::now());if at.elapsed()>=Duration::from_millis(250){return self.endless2_check(false,false,true);}}
            let due=ready.map_or(end,|at|at+Duration::from_millis(250)).min(end);let input=self.stonedun_reads.input_counter();tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due),if ready.is_some()=>{},value=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{self.remember(value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
    }
}

#[cfg(all(test,windows))]type ReverseHook=(&'static str,Box<dyn FnOnce(&std::path::Path)>);
#[cfg(all(test,windows))]thread_local!{static REVERSE_HOOK:std::cell::RefCell<Option<ReverseHook>>=const{std::cell::RefCell::new(None)};static REVERSE_LEASES:std::cell::Cell<u32>=const{std::cell::Cell::new(0)};}
#[cfg(all(test,windows))]pub(crate) fn set_reverse_test_hook(point:&'static str,hook:Box<dyn FnOnce(&std::path::Path)>){REVERSE_HOOK.with(|s|assert!(s.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]pub(crate) fn reverse_test_point(point:&'static str,path:&std::path::Path){let hook=REVERSE_HOOK.with(|s|{let mut s=s.borrow_mut();if s.as_ref().is_some_and(|(p,_)|*p==point){s.take()}else{None}});if let Some((_,hook))=hook{hook(path);}}
#[cfg(all(test,windows))]pub(crate) fn count_reverse_lease(){REVERSE_LEASES.with(|n|n.set(n.get()+1));}
#[cfg(all(test,windows))]pub(crate) fn take_reverse_lease_count()->u32{REVERSE_LEASES.with(|n|n.replace(0))}
