//! One sealed original usegift invocation on the existing Actor/socket.
use super::*;
use crate::{usegift as domain,economic::{Journal,usegift::GiftPermit},
    login::service::usegift::UseGiftAdmission,settings::recruit::DeferredJournalCustody,
    legacy_admission::usegift::UseGiftGuard};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

#[cfg(all(test,windows))]
type GiftHook=(&'static str,Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test,windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<GiftHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(CancellationToken)>) {HOOK.with(|slot|*slot.borrow_mut()=Some((point,hook)));}
#[cfg(all(test,windows))]
pub(crate) fn test_point(point:&'static str,owner:&GiftOwner) {
    let hook=HOOK.with(|slot| {let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(target,_)|*target==point) {slot.take()}else{None}});
    if let Some((_,hook))=hook {hook(owner.admission().cancel().clone());}
}

struct Invocation {admission:UseGiftAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,
    run:uuid::Uuid,journal:DeferredJournalCustody,legacy:Option<UseGiftGuard>}
impl Invocation {
    fn original(&self)->Result<(),String> {
        self.admission.original()?;self.journal.original()?;
        if let Some(legacy)=&self.legacy {legacy.original(&self.admission.identity()?)?;}Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.original()?;
        if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst) {return Err("Original gift caller ended".into());}
        self.admission.current()?;self.journal.current()?;
        if let Some(legacy)=&self.legacy {legacy.current(&self.admission.identity()?)?;}Ok(())
    }
}
struct OriginalUse {invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct GiftOwner(Arc<OriginalUse>);
impl GiftOwner {
    pub(crate) fn original(&self)->Result<(),String> {self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String> {self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String> {
        self.original()?;if self.0.wire.load(Ordering::SeqCst)!=0 {return Err("Gift wire may already have entered".into());}Ok(())
    }
    pub(crate) fn attempt(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid {self.0.invocation.run}
    pub(crate) fn admission(&self)->&UseGiftAdmission {&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot {&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan {&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet] {&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read] {&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path {self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String> {self.original()?;self.0.invocation.journal.current()}
}
struct Query {command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>}
pub(in crate::transport) struct GiftState {invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<GiftOwner>,permit:Option<Arc<Mutex<GiftPermit>>>}
impl GiftState {
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet) {
        let result=(|| {
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192 {return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if matches!(packet.command,10310|10102) {return Err(Cause::ScopeChanged);}
            let related=match packet.command {10301|10302=>Some(10300),10504=>Some(10500),1199|10500|10515=>Some(packet.command),_=>None};
            if let Some(command)=related {
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if packet.command!=10504&&query.replies.iter().any(|old|old.command==packet.command)
                    ||packet.command==10504&&!query.replies.iter().any(|old|old.command==10500) {return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if matches!(packet.command,10510..=10512)&&self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
            if packet.command==10515 {
                if self.owner.as_ref().is_none_or(|owner|owner.0.wire.load(Ordering::SeqCst)!=2) {return Err(Cause::ScopeChanged);}
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}
pub(in crate::transport) struct GiftMessage {admission:UseGiftAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<GiftReport,Error>>,live:Arc<AtomicBool>}
impl GiftMessage {pub(in crate::transport) fn disconnected(self) {let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct GiftReport {pub(crate) used:u32,pub(crate) available:u64,pub(crate) pending:bool,
    pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,pub(crate) rewards:std::collections::BTreeMap<u32,u64>}
impl Session {
    pub(crate) async fn run_usegift(&self,admission:UseGiftAdmission,cancel:&CancellationToken)->Result<GiftReport,Error> {
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected() {return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let (reply,received)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::UseGift(Box::new(GiftMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    fn gift_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        let state=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        invocation.current().map_err(|_|Cause::ScopeChanged)?;
        if drain {self.drain_recruit_input().map_err(|e|e.cause)?;}
        let state=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    fn gift_final(&mut self,owner:&GiftOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|_|Cause::ScopeChanged)?;self.gift_check(true,false,true)?;
        let state=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=Duration::from_secs(15)||owner.0.selected.elapsed()>=Duration::from_secs(10)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged);}
        if let Some(query)=&state.query {if query.command!=10515||query.floor!=self.sequence
            ||query.body!=self.codec.encode(10515,&owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn gift_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.usegift else{return Ok(None);};
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if command==10515 {let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.gift_final(&owner,false).map_err(Failure::from)?;}
        else {self.gift_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn gift_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.usegift else{return Ok(());};
        if command==10515 {
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.gift_final(&owner,true).map_err(Failure::from)?;
        }else {self.gift_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.usegift.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
        query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn gift_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.usegift else{return Ok(());};let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if command==10515&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    async fn gift_clock_turn(&mut self)->Result<(),Cause> {
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.usegift.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end {
            self.gift_check(false,true,true)?;let invocation=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.gift_check(false,true,true)
    }
    async fn gift_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        if !matches!(command,1199|10300|10500|10515) {return Err(Cause::ScopeChanged);}
        if command!=10515&&values!=json!({}) {return Err(Cause::ScopeChanged);}
        self.gift_check(command==10515,command==1199,true)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.usegift.as_mut().ok_or(Cause::ScopeChanged)?;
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
            self.gift_check(false,false,true)?;
            let query=self.usegift.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body) {return Err(Cause::ScopeChanged);}
        }else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            let expected=if command==10300 {vec![10301,10302]}else{vec![command]};let mut last=None;
            loop {
                self.gift_check(false,command==1199&&last.is_none(),false)?;
                if Instant::now()>=end {return Err(Cause::Timeout);}
                let ready=self.usegift.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command)));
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
            self.gift_check(false,false,true)?;
        }
        let state=self.usegift.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if command!=10515 {state.reads.push(domain::Read {command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}
        Ok(query.replies)
    }
    async fn gift_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause> {
        let collected=Instant::now();self.gift_clock_turn().await?;
        let floor=self.sequence;let start=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        self.gift_query(1199,json!({})).await?;self.gift_query(10500,json!({})).await?;
        self.gift_query(10300,json!({})).await?;self.gift_clock_turn().await?;self.gift_query(1199,json!({})).await?;
        self.gift_check(false,false,true)?;
        let state=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let (snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?)||collected.elapsed()>=Duration::from_secs(15) {return Err(Cause::ScopeChanged);}
        Ok((snapshot,packets,reads,collected))
    }
    async fn gift_owned(&mut self,invocation:&Arc<Invocation>,report:&mut GiftReport)->Result<(),Cause> {
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if journal.usegift_pending().map_err(|_|Cause::ScopeChanged)? {report.pending=true;return Ok(());}
        let options=invocation.admission.options();let rules=domain::Rules::bundled().map_err(|_|Cause::InvalidPacket)?;
        let packets=self.gift_query(10500,json!({})).await?;let mut current=domain::Bag::observe(&self.codec,&packets).map_err(|_|Cause::InvalidPacket)?;
        report.available=current.available(options).map_err(|_|Cause::InvalidPacket)?;report.last=Some(current.evidence());
        if !options.writes()||report.available==0 {return Ok(());}
        for _ in 0..options.maximum {
            let (before,packets,reads,collected)=self.gift_snapshot().await?;
            if before.bag!=current {return Err(Cause::ScopeChanged);}
            let Some(plan)=before.plan(options,&rules).map_err(|_|Cause::InvalidPacket)? else{break;};
            let owner=GiftOwner(Arc::new(OriginalUse {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,
                plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            self.usegift.as_mut().ok_or(Cause::ScopeChanged)?.owner=Some(owner.clone());
            #[cfg(all(test,windows))]
            test_point("before-journal-create",&owner);
            invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;
            owner.current().map_err(|_|Cause::ScopeChanged)?;
            let permit=journal.reserve_usegift(&owner,||self.gift_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            let permit=Arc::new(Mutex::new(permit));self.usegift.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.gift_final(&owner,false).map_err(|e|e.to_string())).map_err(|_|Cause::ScopeChanged)?;
            let replies=self.gift_query(10515,owner.plan().values()).await?;
            if replies.len()!=1||replies[0].data.as_ref().is_none_or(|value|value["flag"]!=1||value["base_id"]!=39158) {return Err(Cause::ScopeChanged);}
            let (after,after_packets,after_reads,after_at)=self.gift_snapshot().await?;
            let facts=domain::confirmed(owner.snapshot(),&after,owner.plan()).map_err(|_|Cause::ScopeChanged)?;
            let cursor=self.sequence;let state=self.usegift.as_ref().ok_or(Cause::ScopeChanged)?;
            let floor=owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence;
            let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,facts.clone(),|| {
                self.gift_check(false,false,true).map_err(|e|e.to_string())?;
                if self.sequence!=cursor||after_at.elapsed()>=Duration::from_secs(15) {return Err("Original gift postread changed or expired".into());}invocation.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            current=after.bag;report.last=Some(current.evidence());report.used+=1;report.facts.push(facts);
            for reward in &owner.plan().rewards {*report.rewards.entry(reward.bid).or_default()+=u64::from(reward.num);}
            let state=self.usegift.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;
            if current.available(options).map_err(|_|Cause::InvalidPacket)?==0 {break;}
        }
        Ok(())
    }
    pub(in crate::transport) async fn gift_message(&mut self,message:GiftMessage)->bool {
        let GiftMessage {admission,cancel,reply,live}=message;
        let initialized=(|| {
            if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.helper.is_some()||self.usegift.is_some()||self.heaven.is_some()||self.guildboss.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            let legacy=if admission.options().writes() {
                let identity=admission.identity().map_err(|_|Cause::ScopeChanged)?;
                Some(UseGiftGuard::capture(admission.settings_origin(),&identity).map_err(|_|Cause::ScopeChanged)?)
            }else{None};
            Ok(Arc::new(Invocation {admission,cancel,live,run:uuid::Uuid::new_v4(),journal,legacy}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.usegift=Some(GiftState {invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None});
        let mut report=GiftReport::default();let result=Box::pin(self.gift_owned(&invocation,&mut report)).await;
        let mut entered=false;
        if let Some(state)=&self.usegift {if let Some(owner)=&state.owner {
            entered=owner.0.wire.load(Ordering::SeqCst)!=0;
            if result.is_err() {
                let observed=(|| {
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_usegift(owner).map_err(|_|Cause::ScopeChanged)
                })();
                match observed {
                    Ok(Some(mut original))=>match original.confirmed_original() {
                        Ok(Some((facts,last)))=>{
                            report.used+=1;report.last=Some(last);report.facts.push(facts);
                            for reward in &owner.plan().rewards {*report.rewards.entry(reward.bid).or_default()+=u64::from(reward.num);}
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
        let unfinished_query=self.usegift.as_ref().is_some_and(|state|state.query.is_some());
        let polluted=self.usegift.as_ref().is_some_and(|state|state.failure.is_some())||!self.buffer.is_empty();
        let fatal=entered&&report.stopped.is_some()||unfinished_query||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));self.usegift=None;let _=reply.send(Ok(report));fatal
    }
}

#[cfg(all(test,windows))]
thread_local! {static COMMIT_GIFT:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce()>)>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn set_commit_fixture(phase:&'static str,hook:Box<dyn FnOnce()>) {
    COMMIT_GIFT.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_commit(path:&std::path::Path) {
    let target=COMMIT_GIFT.with(|slot|slot.borrow().as_ref().map(|(phase,_)|*phase));
    let Some(target)=target else{return;};
    let db=rusqlite::Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='usegift_attempts_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return;}
    let state:String=db.query_row("SELECT record_json FROM usegift_attempts_v1 ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).unwrap();
    let state:Value=serde_json::from_str(&state).unwrap();
    if state["state"]==target {let hook=COMMIT_GIFT.with(|slot|slot.borrow_mut().take()).unwrap().1;hook();}
}

impl Actor {
    pub(in crate::transport) fn gift_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.usegift.as_ref() else{return Ok(None);};
        let Some(owner)=state.owner.clone() else{return Ok(None);};
        if command!=10515{return Ok(None);}
        let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("gift-lease-before-lock",owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("gift-lease-before-lock",owner.path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.gift_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
    }
}
