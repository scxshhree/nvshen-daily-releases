//! One sealed original blackshop invocation on the existing Actor/socket.
use super::*;
use crate::{blackshop as domain,economic::{Journal,blackshop::BlackshopPermit},
    login::service::blackshop::BlackshopAdmission,settings::recruit::DeferredJournalCustody,
    legacy_admission::blackshop::BlackshopGuard};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type BlackshopHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<BlackshopHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&BlackshopOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    let original=OWNER_HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point){slot.take()}else{None}});
    if let Some((_,hook))=original{hook(owner);}
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

// Original Result observation only; success objects and guards are never printed.
macro_rules! blackshop_observed {
    ($point:literal,$rid:expr,$result:expr) => {{
        let result=$result;
        #[cfg(all(test,windows))]
        if let Err(error)=&result{eprintln!("[blackshop-first-refusal] point={} rid={:?} error={:?}",$point,$rid,error);}
        result
    }};
}
struct Invocation {admission:BlackshopAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody,legacy:Option<BlackshopGuard>}
impl Invocation {
    fn original(&self)->Result<(),String> {
        blackshop_observed!("invocation-admission-original",self.admission.role().rid,self.admission.original())?;blackshop_observed!("invocation-journal-original",self.admission.role().rid,self.journal.original())?;
        if let Some(legacy)=&self.legacy {blackshop_observed!("invocation-legacy-original",self.admission.role().rid,legacy.original(&self.admission.identity()?))?;}Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return blackshop_observed!("invocation-caller-ended",self.admission.role().rid,Err("Original blackshop caller ended".into()));}
        blackshop_observed!("invocation-admission-current",self.admission.role().rid,self.admission.current())?;blackshop_observed!("invocation-journal-current",self.admission.role().rid,self.journal.current())?;
        if let Some(legacy)=&self.legacy {blackshop_observed!("invocation-legacy-current",self.admission.role().rid,legacy.current(&self.admission.identity()?))?;}Ok(())
    }
}
struct OriginalUse {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,policy:Option<crate::spending::Policy>,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct BlackshopOwner(Arc<OriginalUse>);
impl BlackshopOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Blackshop wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&BlackshopAdmission {&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn policy_current_in(&self,db:&rusqlite::Connection)->Result<(),crate::economic::Error>{
        use crate::economic::Error as EconomicError;
        self.current().map_err(|_|EconomicError::Proof)?;
        if self.plan().total==0{return Ok(());}
        let original=self.0.policy.as_ref().ok_or(EconomicError::Proof)?;let current=self.admission().policy().map_err(|_|EconomicError::Proof)?;
        if serde_json::to_value(original).ok()!=serde_json::to_value(&current).ok(){return Err(EconomicError::Changed);}
        let identity=self.admission().identity().map_err(|_|EconomicError::Proof)?;let day=self.admission().day().map_err(|_|EconomicError::Proof)?;
        let(total,merchant):(u64,u64)=db.query_row("SELECT COALESCE(SUM(spent),0),COALESCE(SUM(CASE WHEN category='merchant' THEN spent ELSE 0 END),0) FROM entries WHERE identity=? AND day=? AND state IN ('confirmed','accounted')",
            rusqlite::params![identity,day],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|_|EconomicError::Storage)?;
        if total.checked_add(u64::from(self.plan().total)).is_none_or(|sum|sum>current.day_limit)
            ||merchant.checked_add(u64::from(self.plan().total)).is_none_or(|sum|sum>current.categories.get("merchant").copied().unwrap_or(0)){return Err(EconomicError::Changed);}
        self.current().map_err(|_|EconomicError::Proof)
    }
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn python_before_shelf(&self)->Result<Value,String>{
        self.original()?;let packet=self.packets().iter().rev().find(|packet|packet.command==13403).ok_or("Original blackshop shelf packet missing")?;
        let value=crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|e|e.to_string())?,packet).map_err(|e|e.to_string())?;
        if domain::Shelf::parse(value)?!=self.snapshot().shelf{return Err("Original blackshop shelf packet changed".into());}Ok(value.clone())
    }
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,written_at:Option<Instant>,wire:Option<Vec<u8>>,last_received:Option<(u64,Instant)>}
pub(in crate::transport) struct BlackshopState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<BlackshopOwner>,permit:Option<Arc<Mutex<BlackshopPermit>>>}
impl BlackshopState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,received_at:Instant) {
        let result=(|| {
            blackshop_observed!("remember-original",self.invocation.admission.role().rid,self.invocation.original()).map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            blackshop_observed!("remember-complete-packet",self.invocation.admission.role().rid,crate::economic_resources::complete_native_packet(codec,packet)).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if let Some(query)=self.query.as_mut().filter(|query|query.written&&packet.sequence>query.floor){query.last_received=Some((packet.sequence,received_at));}
            if matches!(packet.command,10310|10102) {return Err(Cause::ScopeChanged);}
            if packet.command==13420 {
                let value=packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                if value["type"]==4&&self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2){return Err(Cause::ScopeChanged);}
            }
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),
                command if domain::READ_COMMANDS.contains(&command)||matches!(command,13405|13407)=>Some(command),_=>None};
            if let Some(command)=related {
                let query=self.query.as_mut().ok_or(Cause::ScopeChanged)?;
                if query.command==command&&query.written&&packet.sequence>query.floor {
                    if packet.command!=10504&&query.replies.iter().any(|old|old.command==packet.command)
                        ||packet.command==10504&&!query.replies.iter().any(|old|old.command==10500) {return Err(Cause::ScopeChanged);}
                    query.replies.push(packet.clone());
                }else if !matches!(query.command,13405|13407)||matches!(command,13405|13407) {return Err(Cause::ScopeChanged);}
            }
            if matches!(packet.command,13405|13407) {
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2||owner.plan().command()!=packet.command) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();
        if let Err(cause)=blackshop_observed!("remember-stored-first",self.invocation.admission.role().rid,result) {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct BlackshopMessage {admission:BlackshopAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<BlackshopReport,Error>>,live:Arc<AtomicBool>}
impl BlackshopMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct BlackshopReport {pub(crate) used:u32,pub(crate) progress:Option<domain::Progress>,pub(crate) planned:Vec<Value>,pub(crate) pending:bool,pub(crate) stopped:Option<String>,
    pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,pub(crate) failed:Vec<String>,pub(crate) preview:bool,pub(crate) disabled:bool}

impl Session {
    pub(crate) async fn run_blackshop(&self,admission:BlackshopAdmission,cancel:&CancellationToken)->Result<BlackshopReport,Error> {
        blackshop_observed!("session-admission-current",admission.role().rid,admission.current()).map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Blackshop(Box::new(BlackshopMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn blackshop_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return blackshop_observed!("check-stored-failure",state.invocation.admission.role().rid,Err(cause));}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        blackshop_observed!("check-invocation-current",invocation.admission.role().rid,invocation.current()).map_err(|_|Cause::ScopeChanged)?;
        if drain {blackshop_observed!("check-drain",invocation.admission.role().rid,self.drain_recruit_input().map_err(|e|e.cause))?;}
        let state=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return blackshop_observed!("check-cursor-buffer",invocation.admission.role().rid,Err(Cause::ScopeChanged));}
        if let Some(cause)=state.failure {return blackshop_observed!("check-stored-failure",state.invocation.admission.role().rid,Err(cause));}
        blackshop_observed!("check-actor",invocation.admission.role().rid,invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh))?;
        if Instant::now()>=invocation.admission.deadline()? {return blackshop_observed!("check-deadline",invocation.admission.role().rid,Err(Cause::ScopeChanged));}
        blackshop_observed!("check-final-current",invocation.admission.role().rid,invocation.current()).map_err(|_|Cause::ScopeChanged)
    }
    fn blackshop_final(&mut self,owner:&BlackshopOwner,own_output:bool)->Result<(),Cause> {
        blackshop_observed!("owner-current",owner.admission().role().rid,owner.current()).map_err(|_|Cause::ScopeChanged)?;self.blackshop_check(true,false,true)?;
        let current_role=self.latest_role.as_ref().and_then(|packet|packet.data.as_ref()).ok_or(Cause::ScopeChanged)?;
        if current_role["gid"]!=owner.snapshot().role["gid"]||current_role["gsrv_id"]!=owner.snapshot().role["gsrv_id"]{return Err(Cause::ScopeChanged);}
        let state=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return blackshop_observed!("final-window-ownership",owner.admission().role().rid,Err(Cause::ScopeChanged));}
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return blackshop_observed!("final-query-window",owner.admission().role().rid,Err(Cause::ScopeChanged));}}
        let now=owner.admission().control_time_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;
        owner.snapshot().shelf.valid_at(u32::try_from(now).map_err(|_|Cause::ScopeChanged)?).map_err(|_|Cause::ScopeChanged)?;
        blackshop_observed!("final-current",owner.admission().role().rid,owner.current()).map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn blackshop_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.blackshop else{return if matches!(command,13405|13407){Err(Cause::ScopeChanged.into())}else{Ok(None)};};
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if matches!(command,13405|13407) {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.blackshop_final(&owner,false).map_err(Failure::from)?;}
        else {self.blackshop_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn blackshop_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.blackshop else{return if matches!(command,13405|13407){Err(Cause::ScopeChanged.into())}else{Ok(())};};
        if matches!(command,13405|13407) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.blackshop_final(&owner,true).map_err(Failure::from)?;
        }else {self.blackshop_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.blackshop.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn blackshop_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.blackshop else{return if matches!(command,13405|13407){Err(Cause::ScopeChanged.into())}else{Ok(())};};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;query.written_at=Some(Instant::now());
        if matches!(command,13405|13407)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn blackshop_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.blackshop_check(false,true,true)?;let invocation=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.blackshop_check(false,true,true)
    }
    async fn blackshop_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !domain::READ_COMMANDS.contains(&command)&&!matches!(command,13405|13407) {return Err(Cause::ScopeChanged);}
        if !matches!(command,13405|13407)&&values!=domain::query_values(command) {return Err(Cause::ScopeChanged);}
        blackshop_observed!("query-entry-check",self.blackshop.as_ref().map(|state|state.invocation.admission.role().rid),self.blackshop_check(matches!(command,13405|13407),command==1199,true))?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.blackshop.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {return Err(Cause::ScopeChanged);}
        let invocation=state.invocation.clone();let end=(began+Duration::from_secs(6)).min(invocation.admission.deadline()?);
        state.query=Some(Query {command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,written_at:None,wire:None,last_received:None});
        let stop=self.stop.clone();
        if command==10500 {
            let packets=tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(10500))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            self.blackshop_check(false,false,true)?;
            let query=self.blackshop.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            // The original Reader starts its six-second ACK wait after send
            // returns. SQL/source preparation keeps its separate original
            // six-second send deadline and cannot consume the ACK window.
            let end=if matches!(command,13405|13407){
                let sent=self.blackshop.as_ref().and_then(|s|s.query.as_ref()).and_then(|q|q.written_at).ok_or(Cause::ScopeChanged)?;
                (sent+Duration::from_secs(6)).min(invocation.admission.deadline()?)
            }else{end};
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.blackshop_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.blackshop.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
                if ready {let received=self.blackshop.as_ref().and_then(|state|state.query.as_ref()).and_then(|query|query.last_received).ok_or(Cause::ScopeChanged)?.1;let at=*last.get_or_insert(received);if Instant::now()>=at+Duration::from_millis(250) {break;}}
                let due=last.map_or(end,|at|at+Duration::from_millis(250)).min(end);let input=self.stonedun_reads.input_counter();
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due),if ready=>{},
                    value=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                        self.remember(value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;last=self.blackshop.as_ref().and_then(|state|state.query.as_ref()).and_then(|query|query.last_received).map(|(_,at)|at);
                    },
                }
            }
            self.blackshop_check(false,false,true)?;
        }
        let state=self.blackshop.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !matches!(command,13405|13407) {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }
    async fn blackshop_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause> {
        let collected=Instant::now();blackshop_observed!("snapshot-clock-turn",self.blackshop.as_ref().map(|state|state.invocation.admission.role().rid),self.blackshop_clock_turn().await)?;
        let floor=self.sequence;let start=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        let commands=domain::READ_COMMANDS;
        for command in commands {
            if command==1199 {self.blackshop_clock_turn().await?;}
            blackshop_observed!("snapshot-query",self.blackshop.as_ref().map(|state|state.invocation.admission.role().rid),self.blackshop_query(command,domain::query_values(command)).await)?;
        }
        self.blackshop_check(false,false,true)?;
        let state=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let (snapshot,time)=blackshop_observed!("snapshot-model",state.invocation.admission.role().rid,domain::native_snapshot(&self.codec,state.invocation.admission.role(),state.invocation.admission.options(),&packets,&reads)).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60) {return blackshop_observed!("snapshot-day-window",state.invocation.admission.role().rid,Err(Cause::ScopeChanged));}
        Ok((snapshot,packets,reads,collected))
    }
    async fn blackshop_owned(&mut self,invocation:&Arc<Invocation>,report:&mut BlackshopReport)->Result<(),Cause> {
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        let options=invocation.admission.options();let mut progress=domain::Progress::initial(options);report.progress=Some(progress.clone());
        if options.no_query(){report.disabled=true;return Ok(());}
        if options.writes()&&(invocation.legacy.as_ref().is_some_and(|guard|guard.blocked())||journal.blackshop_pending().map_err(|_|Cause::ScopeChanged)?) {report.pending=true;return Ok(());}
        if options.dry {
            let packets=self.blackshop_query(13403,json!({"type":4})).await?;
            let value=packets.iter().find(|packet|packet.command==13403).and_then(|packet|packet.data.as_ref()).ok_or(Cause::ScopeChanged)?;
            let shelf=domain::Shelf::parse(value).map_err(|_|Cause::InvalidPacket)?;
            report.planned=shelf.preview(options,&progress).map_err(|_|Cause::InvalidPacket)?;report.last=Some(shelf.raw);report.preview=true;return Ok(());
        }
        loop {
            let (before,packets,reads,collected)=blackshop_observed!("owned-snapshot-before",invocation.admission.role().rid,self.blackshop_snapshot().await)?;
            report.last=Some(before.evidence());
            let Some(plan)=blackshop_observed!("owned-plan",invocation.admission.role().rid,before.plan(options,&progress)).map_err(|_|Cause::InvalidPacket)? else{return Ok(());};
            let policy=if plan.total>0{Some(invocation.admission.policy().map_err(|_|Cause::ScopeChanged)?)}else{None};
            let owner=BlackshopOwner(Arc::new(OriginalUse {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,
                plan,policy,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            self.blackshop.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
            #[cfg(all(test,windows))]test_point("before-journal-create",&owner);
            blackshop_observed!("owned-journal-ensure",invocation.admission.role().rid,invocation.journal.ensure_present()).map_err(|_|Cause::ScopeChanged)?;blackshop_observed!("owner-current",owner.admission().role().rid,owner.current()).map_err(|_|Cause::ScopeChanged)?;
            let permit=blackshop_observed!("owned-reserve",invocation.admission.role().rid,journal.reserve_blackshop(&owner,||self.blackshop_final(&owner,false).map_err(|e|e.to_string()))).map_err(|_|Cause::ScopeChanged)?;
            let permit=Arc::new(Mutex::new(permit));self.blackshop.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            blackshop_observed!("owned-python-publish",invocation.admission.role().rid,invocation.legacy.as_ref().ok_or(Cause::ScopeChanged)?.publish(&owner)).map_err(|_|Cause::ScopeChanged)?;
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.blackshop_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            let replies=blackshop_observed!("owned-write-query",invocation.admission.role().rid,self.blackshop_query(owner.plan().command(),owner.plan().values()).await)?;
            let acks=replies.iter().filter(|packet|packet.command==owner.plan().command()).collect::<Vec<_>>();if acks.len()!=1{return Err(Cause::ScopeChanged);}
            invocation.legacy.as_ref().ok_or(Cause::ScopeChanged)?.reply(&owner,acks[0]).map_err(|_|Cause::ScopeChanged)?;
            #[cfg(all(test,windows))]test_point("after-ack",&owner);
            let (after,after_packets,after_reads,after_at)=blackshop_observed!("owned-snapshot-after",invocation.admission.role().rid,self.blackshop_snapshot().await)?;
            let cursor=self.sequence;let state=self.blackshop.as_ref().ok_or(Cause::ScopeChanged)?;
            let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;
            let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=blackshop_observed!("owned-delivery",invocation.admission.role().rid,domain::delivered(&self.codec,owner.snapshot(),&after,owner.plan(),acks[0],&history,floor,&after_reads)).map_err(|_|Cause::ScopeChanged)?;
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,facts.clone(),|| {
                self.blackshop_check(false,false,true).map_err(|e|e.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60){return Err("Original blackshop postread changed or expired".into());}invocation.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            // Re-read the actual committed canonical row. Report counters come
            // only from a durable terminal and cannot fabricate a confirmed prefix.
            let confirmed=permit.lock().map_err(|_|Cause::ScopeChanged)?.confirmed_original().map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
            if confirmed.0!=facts||confirmed.1!=after.evidence(){return Err(Cause::ScopeChanged);}
            progress=progress.advanced(owner.plan(),&owner.attempt().simple().to_string()).map_err(|_|Cause::ScopeChanged)?;
            report.used=progress.purchases;report.progress=Some(progress.clone());report.last=Some(confirmed.1);report.facts.push(confirmed.0);
            let terminal=permit.lock().map_err(|_|Cause::ScopeChanged)?.terminal().map_err(|_|Cause::ScopeChanged)?.ok_or(Cause::ScopeChanged)?;
            #[cfg(all(test,windows))]test_point("before-mirror-clear",&owner);
            if invocation.legacy.as_ref().ok_or(Cause::ScopeChanged)?.clear(&terminal).is_err(){report.pending=true;return Err(Cause::ScopeChanged);}
            let state=self.blackshop.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;
        }
    }
    pub(in crate::transport) async fn blackshop_message(&mut self,message:BlackshopMessage)->bool {
        let BlackshopMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.blackshop.is_some()||self.usegift.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.heaven.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return blackshop_observed!("message-other-native-owner",admission.role().rid,Err(Cause::ScopeChanged));}
            blackshop_observed!("message-admission-current",admission.role().rid,admission.current()).map_err(|_|Cause::ScopeChanged)?;
            let journal=blackshop_observed!("message-journal-capture",admission.role().rid,DeferredJournalCustody::capture(&admission.journal_path())).map_err(|_|Cause::ScopeChanged)?;
            let legacy=if admission.options().writes() {
                Some(blackshop_observed!("message-legacy-capture",admission.role().rid,admission.legacy_guard()).map_err(|_|Cause::ScopeChanged)?)
            }else{None};
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,legacy}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.blackshop=Some(BlackshopState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=BlackshopReport::default();let result=blackshop_observed!("owned-original-result",invocation.admission.role().rid,Box::pin(self.blackshop_owned(&invocation,&mut report)).await);
        let mut entered=false;
        if let Some(state)=&self.blackshop {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_blackshop(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            let progress=owner.plan().progress.advanced(owner.plan(),&owner.attempt().simple().to_string());
                            let already_counted=report.progress.as_ref().is_some_and(|progress|progress.completed.contains(&owner.attempt().simple().to_string()));
                            match progress {Ok(progress)=>{report.used=progress.purchases;report.progress=Some(progress);report.last=Some(last);
                                if !already_counted{report.facts.push(facts);}
                                if invocation.legacy.as_ref().is_none_or(|legacy|legacy.pending_for(owner).unwrap_or(true)){report.pending=true;}
                            },Err(_)=>report.pending=true}
                        },
                        Ok(None) if !entered=>{if original.not_sent().is_err(){report.pending=true;}else if let Ok(Some(terminal))=original.terminal(){
                            if invocation.legacy.as_ref().is_none_or(|legacy|legacy.clear(&terminal).is_err()){report.pending=true;}}
                        },_=>report.pending=true,
                    },
                    Ok(None) if !entered=>{},
                    _=>report.pending=true,
                }
            }
        }}
        if let Err(cause)=result {report.stopped=Some(cause.to_string());}
        let unfinished_query=self.blackshop.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.blackshop.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.blackshop=None;let _=reply.send(Ok(report));fatal
    }
}

impl Actor {
    pub(in crate::transport) fn blackshop_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::blackshop::BlackshopSocketGuard>,Failure> {
        let Some(state)=self.blackshop.as_ref() else{return Ok(None);};
        if !matches!(command,13405|13407) {return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("socket-before-lock",&owner);
        let guard=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?
            .socket_guard(command,self.sequence,body,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.blackshop_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
    }
}

impl Actor {
    pub(in crate::transport) fn blackshop_socket_enter(&mut self,command:u16)->Result<(),Failure>{
        if !matches!(command,13405|13407){return Ok(());}
        let owner=self.blackshop.as_ref().and_then(|state|state.owner.clone()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("before-socket-enter",&owner);
        self.blackshop_final(&owner,true).map_err(Failure::from)?;
        if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}Ok(())
    }
}

#[cfg(all(test,windows))]thread_local!{static PARTIAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(all(test,windows))]pub(crate) fn partial_next(){PARTIAL.with(|value|value.set(true));}
#[cfg(all(test,windows))]pub(crate) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{
    if !matches!(command,13405|13407)||!PARTIAL.with(|value|value.replace(false)){return None;}
    let signature=u32::from_be_bytes(bytes[..4].try_into().unwrap())as usize;let prefix=signature+4+7;assert!(prefix<bytes.len());Some(prefix)
}

#[cfg(all(test,windows))]type OwnerHook=(&'static str,Box<dyn FnOnce(&BlackshopOwner)>);
#[cfg(all(test,windows))]thread_local!{static OWNER_HOOK:std::cell::RefCell<Option<OwnerHook>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn set_owner_test_hook(point:&'static str,hook:Box<dyn FnOnce(&BlackshopOwner)>){OWNER_HOOK.with(|slot|assert!(slot.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]pub(crate) struct BlackshopHookReset;
#[cfg(all(test,windows))]impl Drop for BlackshopHookReset{fn drop(&mut self){HOOK.with(|slot|{slot.borrow_mut().take();});OWNER_HOOK.with(|slot|{slot.borrow_mut().take();});PARTIAL.with(|flag|flag.set(false));}}
