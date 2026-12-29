//! One sealed original guildbox invocation on the existing Actor/socket.
use super::*;
use crate::{guildbox as domain,economic::{Journal,guildbox::PaidPermit},
    login::service::guildbox::GuildboxAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type GuildboxHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<GuildboxHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&PaidOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {admission:GuildboxAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody}
impl Invocation {
    fn original(&self)->Result<(),String> {
        self.admission.original()?;self.journal.original()?;
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original guildbox caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        Ok(())
    }
}
struct OriginalPaid {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,policy:Option<crate::spending::Policy>,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct PaidOwner(Arc<OriginalPaid>);
impl PaidOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)>1 {return Err("Guildbox wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&GuildboxAdmission {&self.0.invocation.admission}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy> {self.0.policy.as_ref()}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct PaidState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<PaidOwner>,permit:Option<Arc<Mutex<PaidPermit>>>}
impl PaidState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102) {return Err(Cause::ScopeChanged);}
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),1199|10500|21300|24220|23800|24221|21305|21312|23806=>Some(packet.command),_=>None};
            let related=if matches!(packet.command,21300|24220|23800)&&self.query.as_ref().is_none_or(|query|query.command!=packet.command)
                &&self.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2) {None}else{related};
            if let Some(command)=related {
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if packet.command!=10504&&query.replies.iter().any(|old|old.command==packet.command)
                    ||packet.command==10504&&!query.replies.iter().any(|old|old.command==10500) {return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if matches!(packet.command,24221|21305|21312|23806) {
                if self.owner.as_ref().is_none_or(|owner|owner.plan().command()!=packet.command) {return Err(Cause::ScopeChanged);}
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct PaidMessage {admission:GuildboxAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<PaidReport,Error>>,live:Arc<AtomicBool>}
impl PaidMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct PaidReport {pub(crate) used:u32,pub(crate) war:u32,pub(crate) voyage:u32,pub(crate) buff:u32,pub(crate) bought:u32,pub(crate) gold:u32,pub(crate) red_gold:u32,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>}
impl Session {
    pub(crate) async fn run_guildbox(&self,admission:GuildboxAdmission,cancel:&CancellationToken)->Result<PaidReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Guildbox(Box::new(PaidMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn guildbox_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        invocation.current().map_err(|_|Cause::ScopeChanged)?;
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    fn guildbox_final(&mut self,owner:&PaidOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|_|Cause::ScopeChanged)?;self.guildbox_check(true,false,true)?;
        let now=owner.admission().native_now(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;if !owner.plan().clock_valid(now) {return Err(Cause::ScopeChanged);}
        let state=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged);}
        if let Some(query)=&state.query {if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn guildbox_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.guildbox else{return Ok(None);};
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if matches!(command,24221|21305|21312|23806) {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.guildbox_final(&owner,false).map_err(Failure::from)?;}
        else {self.guildbox_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn guildbox_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.guildbox else{return Ok(());};
        if matches!(command,24221|21305|21312|23806) {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.guildbox_final(&owner,true).map_err(Failure::from)?;
        }else {self.guildbox_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.guildbox.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn guildbox_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.guildbox else{return Ok(());};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if matches!(command,24221|21305|21312|23806)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn guildbox_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.guildbox_check(false,true,true)?;let invocation=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.guildbox_check(false,true,true)
    }
    async fn guildbox_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !matches!(command,1199|10300|10500|21300|24220|23800|24221|21305|21312|23806) {return Err(Cause::ScopeChanged);}
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string()) {return Err(Cause::InvalidPacket);}
        if !matches!(command,24221|21305|21312|23806)&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        self.guildbox_check(matches!(command,24221|21305|21312|23806),command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.guildbox.as_mut().ok_or(Cause::ScopeChanged)?;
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
            self.guildbox_check(false,false,true)?;
            let query=self.guildbox.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.guildbox_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.guildbox.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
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
            self.guildbox_check(false,false,true)?;
        }
        let state=self.guildbox.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !matches!(command,24221|21305|21312|23806) {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }
    async fn guildbox_snapshot(&mut self)->Result<Option<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant)>,Cause> {
        let collected=Instant::now();self.guildbox_clock_turn().await?;
        let floor=self.sequence;let start=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        self.guildbox_query(1199,json!({})).await?;self.guildbox_query(24220,json!({})).await?;self.guildbox_query(21300,json!({})).await?;self.guildbox_query(23800,json!({})).await?;self.guildbox_query(10500,json!({})).await?;
        self.guildbox_query(10300,json!({})).await?;self.guildbox_clock_turn().await?;self.guildbox_query(1199,json!({})).await?;
        self.guildbox_check(false,false,true)?;
        let state=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let role=state.invocation.admission.role();
        if packets.iter().rev().find(|packet|packet.command==10301).and_then(|packet|packet.data.as_ref()).is_some_and(|r|r["rid"].as_u64()==Some(u64::from(role.rid))&&r["srv_id"]==role.server_id&&r["name"]==role.name&&r["gid"].as_u64()==Some(0)) {
            return Ok(None);
        }
        let (snapshot,time)=domain::native_snapshot(&self.codec,role,&packets,&reads).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=crate::run_scope::live_window(15, 60) {return Err(Cause::ScopeChanged);}
        Ok(Some((snapshot,packets,reads,collected)))
    }
    async fn guildbox_owned(&mut self,invocation:&Arc<Invocation>,report:&mut PaidReport)->Result<(),Cause> {
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if invocation.admission.options().writes()&&journal.guildbox_pending().map_err(|_|Cause::ScopeChanged)? {report.pending=true;return Ok(());}
        let options=invocation.admission.options();
        let Some(first_snapshot)=self.guildbox_snapshot().await? else {return Ok(());};
        let mut initial=Some(first_snapshot);report.last=initial.as_ref().map(|value|value.0.evidence());
        for phase in [domain::Phase::War,domain::Phase::Buff,domain::Phase::Buy,domain::Phase::Voyage] {
            if !options.enabled(phase) {continue;}
            let (before,packets,reads,collected)=match initial.take() {Some(value)=>value,None=>match self.guildbox_snapshot().await? {Some(value)=>value,None=>return Ok(())}};
            report.last=Some(before.evidence());
            let Some(plan)=before.plan(options,phase).map_err(|_|Cause::InvalidPacket)? else {continue;};
            let policy=if plan.cost>0 {Some(invocation.admission.policy().map_err(|_|Cause::ScopeChanged)?)}else{None};
            if let Some(policy)=&policy {
                let balance=before.balance(&plan).map_err(|_|Cause::ScopeChanged)?;
                if policy.day_limit<u64::from(plan.cost)||policy.categories[plan.category()]<u64::from(plan.cost)
                    ||u64::from(balance)<policy.reserve.checked_add(u64::from(plan.cost)).ok_or(Cause::ScopeChanged)? {return Err(Cause::ScopeChanged);}
            }
            let owner=PaidOwner(Arc::new(OriginalPaid {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,policy,
                plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            self.guildbox.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
            #[cfg(all(test,windows))]
            test_point("before-journal-create",&owner);
            invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;
            owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.reserve_guildbox(&owner,||self.guildbox_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            let permit=Arc::new(Mutex::new(permit));self.guildbox.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            let statistics=if phase==domain::Phase::Voyage {match crate::guildbox_statistics::prepare(&owner) {
                Ok(prepared)=>Some(prepared),Err(reason)=>{report.facts.push(json!({"kind":"dispatch-statistics-warning","detail":reason,"walletCreditProven":false}));None}
            }}else{None};
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.guildbox_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            #[cfg(all(test,windows))]
            test_point("after-handed",&owner);
            let replies=self.guildbox_query(owner.plan().command(),owner.plan().values()).await?;
            if replies.len()!=1 {return Err(Cause::ScopeChanged);}
            let ack=replies[0].data.as_ref().ok_or(Cause::InvalidPacket)?;
            let Some((after,after_packets,after_reads,after_at))=self.guildbox_snapshot().await? else {return Err(Cause::ScopeChanged);};
            let cursor=self.sequence;let state=self.guildbox.as_ref().ok_or(Cause::ScopeChanged)?;
            let floor=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence;
            let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
            let _=ack;
            let facts=domain::delivered(&self.codec,owner.snapshot(),&after,owner.plan(),&replies[0],&history,floor).map_err(|_|Cause::ScopeChanged)?;
            // Preserve native settlement before receipt finalization or source cleanup can fail.
            report.retain(&facts);report.last=Some(after.evidence());report.facts.push(facts.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,facts.clone(),|| {
                self.guildbox_check(false,false,true).map_err(|e|e.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=crate::run_scope::live_window(15, 60) {return Err("Original guildbox postread changed or expired".into());}invocation.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            if let Some(prepared)=statistics {match prepared.confirm_native(&owner,&after,&after_packets,&replies[0],&history) {
                Ok(facts)=>report.facts.push(facts),Err(reason)=>report.facts.push(json!({"kind":"dispatch-statistics-warning","detail":reason,"nativeClaimRemainsSettled":true,"walletCreditProven":false})),
            }}
            let state=self.guildbox.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;
            if facts["partial"]==true {report.pending=true;return Err(Cause::ScopeChanged);}
            if facts["rejected"]==true {return Err(Cause::ScopeChanged);}
        }
        Ok(())
    }
    pub(in crate::transport) async fn guildbox_message(&mut self,message:PaidMessage)->bool {
        let PaidMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()||self.heaven.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.guildbox=Some(PaidState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=PaidReport::default();let result=Box::pin(self.guildbox_owned(&invocation,&mut report)).await;
        let mut entered=false;
        if let Some(state)=&self.guildbox {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_guildbox(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            if facts["partial"]==true {report.pending=true;}if !report.facts.iter().any(|known|known["command"]==facts["command"]) {report.retain(&facts);report.facts.push(facts);}report.last=Some(last);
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
        let unfinished_query=self.guildbox.as_ref().is_some_and(|state|state.query.is_some());
        let state_failure=self.guildbox.as_ref().and_then(|state|state.failure);
        let polluted=!self.buffer.is_empty()||matches!(state_failure,Some(Cause::InvalidPacket|Cause::Disconnected))||(entered&&state_failure.is_some());
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.guildbox=None;let _=reply.send(Ok(report));fatal
    }
}

#[cfg(all(test,windows))]
thread_local! {static COMMIT_GUILDBOX:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    COMMIT_GUILDBOX.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_GUILDBOX.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildbox_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM guildbox_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target {let hook=COMMIT_GUILDBOX.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl PaidReport {fn retain(&mut self,facts:&Value) {let done=facts["done"].as_u64().unwrap_or(0) as u32;self.used+=done;match facts["command"].as_u64() {Some(24221)=>self.war+=done,Some(23806)=>self.voyage+=done,Some(21305)=>self.buff+=done,Some(21312)=>self.bought+=done,_=>{}}
 self.gold+=facts["goldSpent"].as_u64().unwrap_or(0) as u32;self.red_gold+=facts["redGoldSpent"].as_u64().unwrap_or(0) as u32;}}

impl Actor {pub(in crate::transport) fn guildbox_socket_entering(&mut self,command:u16)->Result<(),Failure> {
 if !matches!(command,24221|21305|21312|23806) {return Ok(());}let Some(state)=&self.guildbox else{return Ok(());};let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.guildbox_final(&owner,true).map_err(Failure::from)?;
 if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())}}

impl Actor {
    pub(in crate::transport) fn guildbox_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.guildbox.as_ref() else{return Ok(None);};
        let Some(owner)=state.owner.clone() else{return Ok(None);};
        if owner.plan().command()!=command{return Ok(None);}
        let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("guildbox-lease-before-lock",owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("guildbox-lease-before-lock",owner.path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.guildbox_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
    }
}
