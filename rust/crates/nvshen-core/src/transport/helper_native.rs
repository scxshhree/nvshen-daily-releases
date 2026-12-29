//! One sealed original helper invocation on the existing Actor/socket.
use super::*;
use crate::{helper as domain,economic::{Journal,helper::HelperPermit},
    login::service::helper::HelperAdmission,settings::recruit::DeferredJournalCustody,
    legacy_admission::helper::HelperGuard};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type HelperHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<HelperHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
thread_local! {static PARTIAL_10980:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};}
#[cfg(all(test,windows))]
pub(crate) fn set_partial_10980_write() {PARTIAL_10980.with(|flag|assert!(!flag.replace(true)));}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&HelperOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

// Error-only native-test observation; the original Result is returned unchanged.
macro_rules! helper_observed {
    ($point:literal,$rid:expr,$result:expr) => {{
        let result=$result;
        #[cfg(all(test,windows))]
        if let Err(error)=&result {eprintln!("[helper-first-refusal] point={} rid={:?} error={:?}",$point,$rid,error);}
        result
    }};
    ($point:literal,$rid:expr,$command:expr,$cursor:expr,$result:expr) => {{
        let result=$result;
        #[cfg(all(test,windows))]
        if let Err(error)=&result {eprintln!("[helper-first-refusal] point={} rid={:?} command={} cursor={} error={:?}",$point,$rid,$command,$cursor,error);}
        result
    }};
}

struct Invocation {admission:HelperAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody,legacy:Option<HelperGuard>}
impl Invocation {
    fn original(&self)->Result<(),String> {
        helper_observed!("invocation-admission-original",self.admission.role().rid,self.admission.original())?;helper_observed!("invocation-journal-original",self.admission.role().rid,self.journal.original())?;
        if let Some(legacy)=&self.legacy {helper_observed!("invocation-legacy-original",self.admission.role().rid,legacy.original(&helper_observed!("invocation-identity",self.admission.role().rid,self.admission.identity())?))?;}Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return helper_observed!("invocation-caller-ended",self.admission.role().rid,Err("Original helper caller ended".into()));}
        helper_observed!("invocation-admission-current",self.admission.role().rid,self.admission.current())?;helper_observed!("invocation-journal-current",self.admission.role().rid,self.journal.current())?;
        if let Some(legacy)=&self.legacy {helper_observed!("invocation-legacy-current",self.admission.role().rid,legacy.current(&helper_observed!("invocation-identity",self.admission.role().rid,self.admission.identity())?))?;}Ok(())
    }
}
struct OriginalUse {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,policy:Option<crate::spending::Policy>,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct HelperOwner(Arc<OriginalUse>);
impl HelperOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)!=0 {return Err("Helper wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&HelperAdmission {&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
    pub(crate) fn guildsecret_free_lease(&self)->Result<crate::receipts::helper_boundary::FreeLease,String>{self.current()?;self.admission().free_lease(&self.0.invocation.journal)}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct HelperState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<HelperOwner>,permit:Option<Arc<Mutex<HelperPermit>>>}
impl HelperState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            helper_observed!("remember-original",self.invocation.admission.role().rid,packet.command,packet.sequence,self.invocation.original()).map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return helper_observed!("remember-cursor-or-limit",self.invocation.admission.role().rid,packet.command,packet.sequence,Err(Cause::ScopeChanged));}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            helper_observed!("remember-complete-packet",self.invocation.admission.role().rid,packet.command,packet.sequence,crate::economic_resources::complete_native_packet(codec,packet)).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102) {return helper_observed!("remember-role-notification",self.invocation.admission.role().rid,packet.command,packet.sequence,Err(Cause::ScopeChanged));}
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),
                command if domain::READ_COMMANDS.contains(&command)||command==10980=>Some(command),_=>None};
            if let Some(command)=related {
                let query=helper_observed!("remember-query-missing",self.invocation.admission.role().rid,packet.command,packet.sequence,self.query.as_mut().ok_or(Cause::ScopeChanged))?;
                if query.command==command&&query.written&&packet.sequence>query.floor {
                    if packet.command!=10504&&query.replies.iter().any(|old|old.command==packet.command)
                        ||packet.command==10504&&!query.replies.iter().any(|old|old.command==10500) {return helper_observed!("remember-duplicate-or-supplement",self.invocation.admission.role().rid,packet.command,packet.sequence,Err(Cause::ScopeChanged));}
                    query.replies.push(packet.clone());
                }else if query.command!=10980||command==10980 {return helper_observed!("remember-query-command",self.invocation.admission.role().rid,packet.command,packet.sequence,Err(Cause::ScopeChanged));}
            }
            if packet.command==10980 {
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return helper_observed!("remember-ack-wire",self.invocation.admission.role().rid,packet.command,packet.sequence,Err(Cause::ScopeChanged));}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[helper-first-refusal] point=remember-original-ack rid={} command={} cursor={} error={:?}",self.invocation.admission.role().rid,packet.command,packet.sequence,&error);error}).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();
        if let Err(cause)=helper_observed!("remember-first-stored-error",self.invocation.admission.role().rid,packet.command,packet.sequence,result) {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct HelperMessage {admission:HelperAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<HelperReport,Error>>,live:Arc<AtomicBool>}
impl HelperMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct HelperReport {pub(crate) used:u32,pub(crate) pending:bool,pub(crate) stopped:Option<String>,
    pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,pub(crate) failed:Vec<String>,pub(crate) preview:bool,pub(crate) disabled:bool}

impl Session {
    pub(crate) async fn run_helper(&self,admission:HelperAdmission,cancel:&CancellationToken)->Result<HelperReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Helper(Box::new(HelperMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    #[cfg(all(test,windows))]
    pub(in crate::transport) fn helper_partial_prefix(&self,command:u16,bytes:&[u8])->Option<usize> {
        if command!=10980||self.helper.is_none()||!PARTIAL_10980.with(|flag|flag.replace(false)){return None;}
        let size=u32::from_be_bytes(bytes[..4].try_into().unwrap())as usize;
        let offset=if u16::from_be_bytes(bytes[4..6].try_into().unwrap())==1197 {size+4}else{0};
        assert_eq!(u16::from_be_bytes(bytes[offset+4..offset+6].try_into().unwrap()),10980);
        let prefix=offset+7;assert!(prefix<bytes.len());Some(prefix)
    }
    fn helper_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.helper.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return helper_observed!("check-stored-failure",state.invocation.admission.role().rid,Err(cause));}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return helper_observed!("check-cancelled",invocation.admission.role().rid,Err(Cause::Cancelled));}
        helper_observed!("check-invocation-current",invocation.admission.role().rid,invocation.current()).map_err(|_|Cause::ScopeChanged)?;
        if drain {helper_observed!("check-drain",invocation.admission.role().rid,self.drain_recruit_input().map_err(|e|e.cause))?;}
        let state=self.helper.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return helper_observed!("check-cursor-or-buffer",invocation.admission.role().rid,Err(Cause::ScopeChanged));}
        if let Some(cause)=state.failure {return helper_observed!("check-stored-failure",state.invocation.admission.role().rid,Err(cause));}
        helper_observed!("check-actor",invocation.admission.role().rid,invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh))?;
        if Instant::now()>=invocation.admission.deadline()? {return helper_observed!("check-deadline",invocation.admission.role().rid,Err(Cause::ScopeChanged));}
        helper_observed!("check-final-current",invocation.admission.role().rid,invocation.current()).map_err(|_|Cause::ScopeChanged)
    }
    fn helper_final(&mut self,owner:&HelperOwner,own_output:bool)->Result<(),Cause> {
        helper_observed!("owner-current",owner.admission().role().rid,owner.current()).map_err(|_|Cause::ScopeChanged)?;self.helper_check(true,false,true)?;
        let state=self.helper.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return helper_observed!("final-owner-sequence-window",owner.admission().role().rid,Err(Cause::ScopeChanged));}
        if let Some(query)=&state.query {if query.command!=10980||query.floor!=self.sequence
            ||query.body!=self.codec.encode(10980,&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return helper_observed!("final-query-window",owner.admission().role().rid,Err(Cause::ScopeChanged));}}
        helper_observed!("final-owner-current",owner.admission().role().rid,owner.current()).map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn helper_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.helper else{return Ok(None);};
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if command==10980 {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.helper_final(&owner,false).map_err(Failure::from)?;}
        else {self.helper_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn helper_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.helper else{return Ok(());};
        if command==10980 {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[helper-first-refusal] point=sending-original-wire rid={} command={} cursor={} error={:?}",owner.admission().role().rid,command,floor,&error);error}).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.helper_final(&owner,true).map_err(Failure::from)?;
        }else {self.helper_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.helper.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn helper_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.helper else{return Ok(());};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if command==10980&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn helper_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.helper.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.helper_check(false,true,true)?;let invocation=self.helper.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.helper_check(false,true,true)
    }
    async fn helper_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !domain::READ_COMMANDS.contains(&command)&&command!=10980 {return Err(Cause::ScopeChanged);}
        if command!=10980&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        helper_observed!("query-precheck",self.helper.as_ref().map(|state|state.invocation.admission.role().rid),command,self.sequence,self.helper_check(command==10980,command==1199,true))?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.helper.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let end=(began+Duration::from_secs(6)).min(invocation.admission.deadline()?);
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None});
        let stop=self.stop.clone();
        if command==10500 {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(10500))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            self.helper_check(false,false,true)?;
            let query=self.helper.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send_inner(command,&body,crate::transport::AssetRead::Server))=>value.map_err(|_error|{#[cfg(all(test,windows))]if command==10980{eprintln!("[helper-query-timeout] point=actual-send rid={} command={} elapsed_us={} cursor={} error={:?}",invocation.admission.role().rid,command,began.elapsed().as_micros(),self.sequence,&_error);}Cause::Timeout})?.map_err(|e|e.cause)?,
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.helper_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {
                    #[cfg(all(test,windows))]if command==10980{eprintln!("[helper-query-timeout] point=original-loop-deadline rid={} command={} elapsed_us={} cursor={} replies={} written={} quiet_age_us={:?}",invocation.admission.role().rid,command,began.elapsed().as_micros(),self.sequence,self.helper.as_ref().and_then(|state|state.query.as_ref()).map_or(0,|query|query.replies.len()),self.helper.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|query.written),last.map(|at:Instant|at.elapsed().as_micros()));}
                    return Err(Cause::Timeout);
                }
                let ready=self.helper.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
                if ready {let at=*last.get_or_insert(Instant::now());if Instant::now()>=at+Duration::from_millis(250) {break;}}
                let due=last.map_or(end,|at|at+Duration::from_millis(250)).min(end);let input=self.stonedun_reads.input_counter();
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due),if ready=>{},
                    value=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                        self.remember(value.map_err(|_error|{#[cfg(all(test,windows))]if command==10980{eprintln!("[helper-query-timeout] point=actual-read-packet rid={} command={} elapsed_us={} cursor={} error={:?}",invocation.admission.role().rid,command,began.elapsed().as_micros(),self.sequence,&_error);}Cause::Timeout})?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;last=if ready {Some(Instant::now())}else{None};
                    },
                }
            }
            self.helper_check(false,false,true)?;
        }
        let state=self.helper.as_mut().ok_or(Cause::ScopeChanged)?;let query=helper_observed!("query-take",state.invocation.admission.role().rid,state.query.take().ok_or(Cause::ScopeChanged))?;
        if command!=10980 {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }
    async fn helper_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause> {
        let collected=Instant::now();helper_observed!("snapshot-clock-turn",self.helper.as_ref().map(|state|state.invocation.admission.role().rid),self.helper_clock_turn().await)?;
        let floor=self.sequence;let start=self.helper.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        let commands=helper_observed!("snapshot-read-commands",self.helper.as_ref().map(|state|state.invocation.admission.role().rid),domain::read_commands(self.helper.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.options(),self.latest_role.as_ref().and_then(|packet|packet.data.as_ref()).ok_or(Cause::ScopeChanged)?)).map_err(|_|Cause::ScopeChanged)?;
        for command in commands {
            if command==1199 {self.helper_clock_turn().await?;}
            helper_observed!("snapshot-query",self.helper.as_ref().map(|state|state.invocation.admission.role().rid),command,self.sequence,self.helper_query(command,json!({})).await)?;
        }
        self.helper_check(false,false,true)?;
        let state=self.helper.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let (snapshot,time)=helper_observed!("snapshot-model",state.invocation.admission.role().rid,domain::native_snapshot(&self.codec,state.invocation.admission.role(),state.invocation.admission.options(),&packets,&reads)).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60) {return helper_observed!("snapshot-day-or-window",state.invocation.admission.role().rid,Err(Cause::ScopeChanged));}
        Ok((snapshot,packets,reads,collected))
    }
    async fn helper_owned(&mut self,invocation:&Arc<Invocation>,report:&mut HelperReport)->Result<(),Cause> {
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if journal.helper_pending().map_err(|_|Cause::ScopeChanged)? {report.pending=true;return Ok(());}
        let options=invocation.admission.options();
        if !options.writes() {report.preview=options.dry_run();report.disabled=!report.preview;return Ok(());}
        let (before,packets,reads,collected)=helper_observed!("owned-before-snapshot",invocation.admission.role().rid,self.helper_snapshot().await)?;
        let plan=helper_observed!("owned-plan",invocation.admission.role().rid,before.plan(options)).map_err(|_|Cause::InvalidPacket)?.ok_or(Cause::ScopeChanged)?;
        let policy=if plan.total>0 {Some(invocation.admission.policy().map_err(|_|Cause::ScopeChanged)?)}else{None};
        if let Some(policy)=&policy {
            if u64::from(plan.total)>policy.day_limit
                ||plan.cost.iter().any(|(key,cost)|policy.categories.get(key).is_none_or(|limit|u64::from(*cost)>*limit))
            {
                report.stopped=Some("小助手所选档位的最大钻石扣款超过已保存预算，未执行".into());
                return Ok(());
            }
        }
        let owner=HelperOwner(Arc::new(OriginalUse {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,
            plan,policy,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
        self.helper.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
        #[cfg(all(test,windows))]
        test_point("before-journal-create",&owner);
        helper_observed!("owned-ensure-present",invocation.admission.role().rid,invocation.admission.prepare_economic(&invocation.journal)).map_err(|_|Cause::ScopeChanged)?;
        helper_observed!("owner-current",owner.admission().role().rid,owner.current()).map_err(|_|Cause::ScopeChanged)?;
        let permit=helper_observed!("owned-reserve",invocation.admission.role().rid,journal.reserve_helper(&owner,||self.helper_final(&owner,false).map_err(|e|e.to_string()))).map_err(|_|Cause::ScopeChanged)?;
        let permit=Arc::new(Mutex::new(permit));self.helper.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
        permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.helper_final(&owner,false).map_err(|e|e.to_string())).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[helper-first-refusal] point=owned-handed rid={} error={:?}",invocation.admission.role().rid,&error);error}).map_err(|_|Cause::ScopeChanged)?;
        let replies=helper_observed!("owned-write-query",invocation.admission.role().rid,self.helper_query(10980,owner.plan().values()).await)?;
        if replies.len()!=1 {return Err(Cause::ScopeChanged);}
        #[cfg(all(test,windows))]test_point("after-ack",&owner);
        let (after,after_packets,after_reads,after_at)=helper_observed!("owned-after-snapshot",invocation.admission.role().rid,self.helper_snapshot().await)?;
        let cursor=self.sequence;let state=self.helper.as_ref().ok_or(Cause::ScopeChanged)?;
        let floor=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence;
        let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
        let facts=helper_observed!("owned-delivery-model",invocation.admission.role().rid,domain::delivered(&self.codec,owner.snapshot(),&after,owner.plan(),&replies[0],&history,floor)).map_err(|_|Cause::ScopeChanged)?;
        permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,facts.clone(),|| {
            self.helper_check(false,false,true).map_err(|e|e.to_string())?;
            if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60) {return Err("Original helper postread changed or expired".into());}invocation.current()
        }).map_err(|_|Cause::ScopeChanged)?;
        report.used=u32::try_from(facts["productiveCategories"].as_u64().ok_or(Cause::ScopeChanged)?).map_err(|_|Cause::ScopeChanged)?;
        report.failed=serde_json::from_value(facts["failedCategories"].clone()).map_err(|_|Cause::ScopeChanged)?;
        report.pending=facts["partial"].as_bool().ok_or(Cause::ScopeChanged)?;
        if report.pending {report.stopped=Some("小助手固定捐献奖励未交齐；其它已确认类别保留，原尝试继续待核实".into());}
        report.last=Some(after.evidence());report.facts.push(facts);
        let state=self.helper.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;

        Ok(())
    }
    pub(in crate::transport) async fn helper_message(&mut self,message:HelperMessage)->bool {
        let HelperMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.helper.is_some()||self.guildsecret.is_some()||self.usegift.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.heaven.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let legacy=if admission.options().writes() {
                Some(HelperGuard::capture(admission.original_settings(),&admission.identity().map_err(|_|Cause::ScopeChanged)?,admission.options())
                    .map_err(|_|Cause::ScopeChanged)?)
            }else{None};
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,legacy}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.helper=Some(HelperState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=HelperReport::default();let result=helper_observed!("owned-original-result",invocation.admission.role().rid,Box::pin(self.helper_owned(&invocation,&mut report)).await);
        let mut entered=false;
        if let Some(state)=&self.helper {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)!=0;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_helper(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            match (facts["productiveCategories"].as_u64().and_then(|n|u32::try_from(n).ok()),serde_json::from_value::<Vec<String>>(facts["failedCategories"].clone())) {
                                (Some(used),Ok(failed))=>{report.used=used;report.failed=failed;report.pending|=facts["partial"]==true;report.last=Some(last);report.facts.push(facts);},
                                _=>report.pending=true,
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
        if let Err(cause)=result {report.stopped=Some(cause.to_string());}
        let unfinished_query=self.helper.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.helper.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.helper=None;let _=reply.send(Ok(report));fatal
    }
}

impl Actor {
    pub(in crate::transport) fn helper_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::helper::HelperSocketGuard>,Failure> {
        let Some(state)=self.helper.as_ref() else{return Ok(None);};
        if command!=10980 {return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("socket-before-lock",&owner);
        let guard=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?
            .socket_guard(command,self.sequence,body,||owner.current()).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[helper-first-refusal] point=socket-original-guard rid={} command={} cursor={} error={:?}",owner.admission().role().rid,command,self.sequence,&error);error}).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.helper_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
    }
}
