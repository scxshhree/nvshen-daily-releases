//! One original queued arena invocation. A result DTO never constructs these owners.
use super::*;
use crate::{arena235_domain as domain,economic::{Journal,arena235::Permit235},
    legacy_admission::arena235::Guard235,login::service::arena235::Admission235,
    settings::recruit::JournalCustody};
use std::{collections::VecDeque,path::Path,sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}}};
use serde_json::{json,Value};

#[path="arena_completion_native.rs"]
mod completion;
pub(crate) use completion::ControlOwner;
#[cfg(all(test,windows))]
#[path="arena_cost_diagnostics.rs"]
mod cost_diagnostics;
#[cfg(all(test,windows))]
#[path="arena_cw_diagnostics.rs"]
pub(in crate::transport) mod cw_diagnostics;
#[cfg(all(test,windows))]
pub(crate) use cost_diagnostics::span as cost235_test;
#[cfg(all(test,windows))]
pub(crate) use cost_diagnostics::{begin as begin_cost235_test,report as report_cost235_test};
#[path="arena_read_assembly.rs"]
mod read_assembly;
use read_assembly::{ReadAssembly235,READS235,ASSEMBLY235};
const CAP:usize=4096;
const BYTES:usize=16*1024*1024;
const QUIET235:Duration=Duration::from_millis(250);
struct Invocation235 {admission:Admission235,cancel:CancellationToken,reply_live:Arc<AtomicBool>,recheck_only:bool,
    run:uuid::Uuid,journal:JournalCustody,legacy:Option<Guard235>,asset_source:AssetRead}
impl Invocation235 {
    fn original(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("invocation.original");
        self.admission.original()?;self.journal.original()?;
        if let Some(legacy)=&self.legacy {legacy.original(&self.admission.identity()?)?;}Ok(())
    }
    fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("invocation.current");
        #[cfg(all(test,windows))] let deep_deadline_r1_inv_original=crate::transport::arena235::cost235_test("invocation.current.original");
        self.original()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_inv_original);
        if self.cancel.is_cancelled()||!self.reply_live.load(Ordering::SeqCst) {return Err("Original arena call cancelled".into());}
        #[cfg(all(test,windows))] let deep_deadline_r1_inv_admission=crate::transport::arena235::cost235_test("invocation.current.admission");
        self.admission.current()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_inv_admission);
        #[cfg(all(test,windows))] let deep_deadline_r1_inv_journal=crate::transport::arena235::cost235_test("invocation.current.journal-custody");
        self.journal.current()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_inv_journal);
        #[cfg(all(test,windows))] let deep_deadline_r1_inv_legacy=crate::transport::arena235::cost235_test("invocation.current.legacy-optional");
        if let Some(legacy)=&self.legacy {legacy.current(&self.admission.identity()?)?;}Ok(())
    }
}
struct OriginalAttempt235 {invocation:Arc<Invocation235>,attempt:uuid::Uuid,before:domain::Before,
    packets:Vec<Packet>,reads:Vec<Value>,plan:domain::Plan,collected_at:Instant,selected_at:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct AttemptOwner235(Arc<OriginalAttempt235>);
impl AttemptOwner235 {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
    fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;
        if self.0.wire.load(Ordering::SeqCst)!=0 {return Err("Original arena wire may have entered".into());}Ok(())
    }
    pub(crate) fn role(&self)->&crate::login::gateway::Role {self.0.invocation.admission.role()}
    pub(crate) fn account(&self)->&str {self.0.invocation.admission.account()}
    pub(crate) fn channel(&self)->&str {self.0.invocation.admission.channel()}
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn day(&self)->Result<i64,String> {self.0.invocation.admission.day().map_err(|e|e.to_string())}
    pub(crate) fn identity(&self)->Result<String,String> {self.0.invocation.admission.identity()}
    pub(crate) fn path(&self)->&Path {self.0.invocation.journal.path()}
    pub(crate) fn source(&self)->Result<Value,String> {self.0.invocation.admission.evidence()}
    pub(crate) fn options(&self)->&Value {self.0.invocation.admission.options()}
    pub(crate) fn before_packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn before_reads(&self)->&[Value] {&self.0.reads}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
}
struct Query235 {command:u16,body:Vec<u8>,floor:u64,began:Instant,expected:Vec<u16>,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>,
    last_received:Option<(u64,Instant)>}
pub(in crate::transport) struct State235 {
    invocation:Arc<Invocation235>,frames:Vec<Packet>,bytes:usize,cursor:u64,
    query:Option<Query235>,attempt:Option<AttemptOwner235>,permit:Option<Arc<Mutex<Permit235>>>,
    read_assembly:Option<ReadAssembly235>,
    controls:VecDeque<(u16,Vec<u8>)>,control:Option<(u16,Vec<u8>)>,failure:Option<Cause>,
    reads:Vec<Value>,
    control_owner:Option<ControlOwner>,control_permit:Option<Arc<Mutex<crate::economic::arena235::completion::ControlPermit>>>,
    acknowledged:bool,
    control_end:Option<Instant>,
    battle_initialized:bool,
    battle_window:Option<BattleWindow90>,progress_at:Option<Instant>,
}
impl State235 {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,observed_at:Instant) {
        // Keep the original battle90/progress20 clock unchanged. Only query
        // quiet uses the complete Packet's earlier native receive instant.
        let received_at=Instant::now();
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=CAP {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;
            self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|size|*size<=BYTES).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if packet.command==10310 {return Err(Cause::Disconnected);}
            if let Some(assembly)=&self.read_assembly {assembly.packet(self.query.as_ref(),packet)?;}
            if let Some(query)=&mut self.query {
                if packet.sequence<=query.floor || observed_at<query.began
                    || query.last_received.is_some_and(|(sequence,at)|packet.sequence<=sequence||observed_at<at)
                {return Err(Cause::ScopeChanged);}
                // All complete packets reset quiet, including unexpected native
                // frames consumed by a synchronous drain during final checks.
                query.last_received=Some((packet.sequence,observed_at));
                #[cfg(all(test,windows))]
                quiet_packet_seen90(query.command,packet.command,query.began,packet.sequence,observed_at);
                if query.expected.contains(&packet.command) {
                    if !query.written||packet.sequence<=query.floor {return Err(Cause::ScopeChanged);}
                    if packet.command==20201 {
                        let kind=packet.data.as_ref().and_then(|value|value["type"].as_u64()).ok_or(Cause::InvalidPacket)?;
                        if kind>1||kind==0&&query.replies.iter().any(|row|row.command==20201) {return Err(Cause::InvalidPacket);}
                        if kind==1 {return Ok(());}
                    } else if query.replies.iter().any(|row|row.command==packet.command)&&packet.command!=10504 {return Err(Cause::ScopeChanged);}
                    query.replies.push(packet.clone());
                }
            }
            if let Some(owner)=&self.control_owner {
                if packet.command==owner.kind().command() {
                    if owner.wire_state()!=2 {return Err(Cause::ScopeChanged);}
                    self.control_permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?
                        .ack(packet).map_err(|_|Cause::ScopeChanged)?;
                }
            }
            if self.attempt.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2) {
                let combat=packet.data.as_ref().and_then(|value|value["combat_type"].as_u64());
                let control=match packet.command {20027|20020=>Some(20001),20013=>Some(20028),20002=>Some(20019),20004=>Some(20005),_=>None};
                if let Some(control)=control {
                    if combat!=Some(2)||self.controls.len()>=256 {return Err(Cause::ScopeChanged);}
                    if matches!(packet.command,20027|20020|20013) {
                        let owner=self.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
                        let values=owner.plan().values();
                        let objects=packet.data.as_ref().and_then(|data|data["objects"].as_array()).ok_or(Cause::InvalidPacket)?;
                        let has=|rid:u32,server:&str|objects.iter().any(|object|
                            object["owner_id"].as_u64()==Some(u64::from(rid))&&object["owner_srv_id"].as_str()==Some(server));
                        let target=values["rid"].as_u64().and_then(|value|u32::try_from(value).ok()).ok_or(Cause::InvalidPacket)?;
                        let server=values["srv_id"].as_str().ok_or(Cause::InvalidPacket)?;
                        if !has(owner.role().rid,&owner.role().server_id)||!has(target,server) {return Err(Cause::ScopeChanged);}
                        self.battle_initialized=true;
                    }else if !self.battle_initialized {return Err(Cause::ScopeChanged);}
                    if let Some(window)=&self.battle_window {
                        if received_at>=window.end||self.progress_at.is_some_and(|last|received_at>=last+Duration::from_secs(20)) {return Err(Cause::Timeout);}
                        self.progress_at=Some(received_at);
                    }
                    self.controls.push_back((control,Vec::new()));
                }
                if packet.command==20210 {
                    let window=self.battle_window.as_ref().ok_or(Cause::ScopeChanged)?;
                    let last=self.progress_at.ok_or(Cause::ScopeChanged)?;
                    if received_at>=window.end||received_at>=last+Duration::from_secs(20) {return Err(Cause::Timeout);}
                }
                if packet.command==10957 {
                    if self.controls.len()>=256 {return Err(Cause::ScopeChanged);}
                    self.controls.push_back((10958,codec.encode(10958,&json!({"combat_msg":"[fight_type:2]"})).map_err(|_|Cause::InvalidPacket)?));
                }
                if packet.command==20203 {
                    if self.acknowledged {return Err(Cause::InvalidPacket);}
                    self.acknowledged=true;
                    self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?
                        .ack(packet).map_err(|_|Cause::ScopeChanged)?;
                    if packet.data.as_ref().is_some_and(|value|value["code"]==1) {
                        let owner=self.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
                        if self.battle_window.is_some() {return Err(Cause::ScopeChanged);}
                        self.battle_window=Some(BattleWindow90::accepted(owner.attempt(),packet.sequence,received_at)?);
                        self.progress_at=Some(received_at);
                    }
                }
            } else if matches!(packet.command,20000|20002|20004|20006|20013|20020|20027|20203|20210) {
                return Err(Cause::ScopeChanged);
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
#[derive(Default)]
pub(crate) struct Report235 {pub(crate) settled:u32,pub(crate) wins:u32,pub(crate) pending:bool,
    pub(crate) facts:Vec<Value>,pub(crate) stopped:Option<String>,pub(crate) observation_uncertain:bool,
    pub(crate) goal_reached:bool,pub(crate) daily_complete:bool,pub(crate) recorded_at315:Option<i64>,
    pub(crate) bought:u32,pub(crate) refreshed:u32,pub(crate) tickets_used:u32,
    pub(crate) idle_reason:Option<&'static str>}
pub(in crate::transport) struct Message235 {admission:Admission235,cancel:CancellationToken,recheck_only:bool,
    reply:oneshot::Sender<Result<Report235,Error>>,reply_live:Arc<AtomicBool>}
impl Message235 {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct ReplyLife235(Arc<AtomicBool>);
impl Drop for ReplyLife235 {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
impl Session {
    pub(crate) async fn run_arena235(&self,admission:Admission235,cancel:&CancellationToken)->Result<Report235,Error> {
        self.arena_message(admission,cancel,false).await
    }
    pub(crate) async fn recheck_daily_arena(&self,admission:Admission235,cancel:&CancellationToken)->Result<(),String>{
        let report=self.arena_message(admission,cancel,true).await.map_err(|e|e.to_string())?;
        if let Some(reason)=report.stopped{return Err(reason);}
        if report.pending{return Err("原竞技场挑战还没有匹配到战报".into());}
        Ok(())
    }
    async fn arena_message(&self,admission:Admission235,cancel:&CancellationToken,recheck_only:bool)->Result<Report235,Error> {
        if cancel.is_cancelled()||admission.cancel().is_cancelled()||self.stop.is_cancelled() {return Err(Error::before(Cause::Cancelled));}
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if self.scope_nonce()!=admission.nonce() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _life=ReplyLife235(live.clone());let (reply,receive)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Arena235(Box::new(Message235 {admission,cancel:cancel.clone(),recheck_only,reply,reply_live:live})))=>
                sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,if recheck_only {Effect::ReadOnly}else{Effect::Mutation})))
    }
}
#[path="arena235_actor.rs"]
mod actor;
#[cfg(all(test,windows))]
pub(crate) fn test_point235(point:&'static str) {
    super::recruit_native_read::action::arena235_test_point(point);
}

#[cfg(all(test,windows))]
thread_local!{static LATE_PENDING_HOOK:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_late_pending_hook(point:&'static str,hook:Box<dyn FnOnce()>){LATE_PENDING_HOOK.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some((point,hook));});}
#[cfg(all(test,windows))]
pub(crate) fn late_pending_point(point:&'static str){let hook=LATE_PENDING_HOOK.with(|slot|{if slot.borrow().as_ref().is_some_and(|(expected,_)|*expected==point){slot.borrow_mut().take()}else{None}});if let Some((_,hook))=hook{hook();}}

// Minted only by the original State after the real20203 ACK COMMIT succeeds.
// The window belongs to one immutable attempt and that exact accepted packet.
struct BattleWindow90{attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant,end:Instant}
impl BattleWindow90{
 fn accepted(attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant)->Result<Self,Cause>{
  if attempt.is_nil()||ack_sequence==0{return Err(Cause::ScopeChanged);}
  let end=accepted_at.checked_add(Duration::from_secs(90)).ok_or(Cause::ScopeChanged)?;
  Ok(Self{attempt,ack_sequence,accepted_at,end})
 }
 fn deadline(&self,attempt:uuid::Uuid,ack_sequence:u64)->Result<Instant,Cause>{
  if self.attempt!=attempt||self.ack_sequence!=ack_sequence||self.end.checked_duration_since(self.accepted_at)!=Some(Duration::from_secs(90)){return Err(Cause::ScopeChanged);}
  Ok(self.end)
 }
}
#[cfg(all(test,windows))]
thread_local!{static TIMING_HOOK90:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce(&CancellationToken)>)>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_timing_hook90(point:&'static str,hook:Box<dyn FnOnce(&CancellationToken)>){TIMING_HOOK90.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some((point,hook));});}
#[cfg(all(test,windows))]
fn timing_point90(point:&str,cancel:&CancellationToken){let hook=TIMING_HOOK90.with(|slot|{if slot.borrow().as_ref().is_some_and(|(expected,_)|*expected==point){slot.borrow_mut().take()}else{None}});if let Some((_,hook))=hook{hook(cancel);}}

#[cfg(all(test,windows))]
#[derive(Clone,Debug)]
pub(crate) struct QuietPacket90 {pub(crate) query:u16,pub(crate) command:u16,pub(crate) began:Instant,pub(crate) sequence:u64,pub(crate) at:Instant}
#[cfg(all(test,windows))]
#[derive(Clone,Debug)]
pub(crate) struct QuietClosed90 {pub(crate) command:u16,pub(crate) began:Instant,pub(crate) last:(u64,Instant),pub(crate) closed:Instant,pub(crate) fast:bool}
#[cfg(all(test,windows))]
#[derive(Default)]
pub(crate) struct QuietTrace90 {pub(crate) packets:Vec<QuietPacket90>,pub(crate) closed:Vec<QuietClosed90>}
#[cfg(all(test,windows))]
type QuietHook90=Option<(&'static str,u16,Box<dyn FnOnce(Instant,Instant)>)>;
#[cfg(all(test,windows))]
thread_local!{
    static QUIET_TRACE90:std::cell::RefCell<Option<Arc<Mutex<QuietTrace90>>>>=const{std::cell::RefCell::new(None)};
    static QUIET_HOOK90:std::cell::RefCell<QuietHook90>=const{std::cell::RefCell::new(None)};
}
#[cfg(all(test,windows))]
pub(crate) struct QuietCapture90;
#[cfg(all(test,windows))]
impl Drop for QuietCapture90 {fn drop(&mut self){QUIET_TRACE90.with(|slot|{slot.borrow_mut().take();});QUIET_HOOK90.with(|slot|{slot.borrow_mut().take();});}}
#[cfg(all(test,windows))]
pub(crate) fn capture_quiet90()->(QuietCapture90,Arc<Mutex<QuietTrace90>>){
    let trace=Arc::new(Mutex::new(QuietTrace90::default()));QUIET_TRACE90.with(|slot|assert!(slot.borrow_mut().replace(trace.clone()).is_none()));(QuietCapture90,trace)
}
#[cfg(all(test,windows))]
pub(crate) fn set_quiet_hook90(stage:&'static str,command:u16,hook:Box<dyn FnOnce(Instant,Instant)>){
    assert!(["received","candidate"].contains(&stage));QUIET_HOOK90.with(|slot|assert!(slot.borrow_mut().replace((stage,command,hook)).is_none()));
}
#[cfg(all(test,windows))]
fn quiet_hook90(stage:&str,command:u16,began:Instant,last:Instant){
    let hook=QUIET_HOOK90.with(|slot|{if slot.borrow().as_ref().is_some_and(|(wanted,cmd,_)|*wanted==stage&&*cmd==command){slot.borrow_mut().take()}else{None}});
    if let Some((_,_,hook))=hook{hook(began,last);}
}
#[cfg(all(test,windows))]
fn quiet_packet_seen90(query:u16,command:u16,began:Instant,sequence:u64,at:Instant){
    QUIET_TRACE90.with(|slot|{if let Some(trace)=slot.borrow().as_ref(){trace.lock().unwrap().packets.push(QuietPacket90{query,command,began,sequence,at});}});
}
#[cfg(all(test,windows))]
fn quiet_received90(command:u16,began:Instant,last:Instant){quiet_hook90("received",command,began,last);}
#[cfg(all(test,windows))]
fn quiet_candidate90(command:u16,began:Instant,last:Instant){quiet_hook90("candidate",command,began,last);}
#[cfg(all(test,windows))]
fn quiet_completed90(command:u16,began:Instant,last:(u64,Instant),closed:Instant,fast:bool){
    QUIET_TRACE90.with(|slot|{if let Some(trace)=slot.borrow().as_ref(){trace.lock().unwrap().closed.push(QuietClosed90{command,began,last,closed,fast});}});
}
