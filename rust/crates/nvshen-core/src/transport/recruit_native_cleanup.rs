//! Exact-ID cleanup on the original queued Actor. JSON never creates this owner.
use super::*;
use crate::{
    economic::{recruit::cleanup::CleanupPermit, Journal},
    legacy_admission::recruit::RecruitGuard,
    recruit_domain::CleanupRequirement,
    settings::recruit::JournalCustody,
};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::{Mutex, OnceLock, atomic::AtomicU8}};

#[path="recruit_cleanup_facts.rs"]
mod facts;
#[path="recruit_cleanup_persisted.rs"]
mod persisted;
#[path="recruit_native_cleanup_actor.rs"]
mod actor;
#[path="cleanup145_clock_transition.rs"]
mod clock_transition145;
#[path="recruit_cleanup_funding130.rs"]
pub(crate) mod funding;
pub(crate) use persisted::{validate_persisted_cleanup,validate_persisted_cleanup_record};
#[cfg(test)]
pub(crate) use persisted::storage163::{audit as storage163_audit,
    revision as storage163_revision,role_name as storage163_role_name};

fn hash(bytes:&[u8])->String {format!("{:X}",Sha256::digest(bytes))}
fn fact(packet:&Packet)->Value {json!({"sequence":packet.sequence,"command":packet.command,
    "body":packet.body.as_ref(),"tail":packet.tail.as_ref(),"data":packet.data})}


// Diagnostic-only inclusive intervals. No source result, timestamp, guard or
// receipt is retained or reused; all production expressions still execute.
#[cfg(test)]
#[derive(Default)]
struct CleanupCostStats {
    rows:Mutex<std::collections::BTreeMap<&'static str,(u64,u128,u128)>>,
}
#[cfg(test)]
pub(crate) struct CleanupCostSpan {stats:Arc<CleanupCostStats>,label:&'static str,began:Instant}
#[cfg(test)]
impl Drop for CleanupCostSpan {
    fn drop(&mut self) {
        let elapsed=self.began.elapsed().as_micros();
        if let Ok(mut rows)=self.stats.rows.lock() {
            let row=rows.entry(self.label).or_default();row.0=row.0.saturating_add(1);
            row.1=row.1.saturating_add(elapsed);row.2=row.2.max(elapsed);
        }
    }
}
#[cfg(test)]
thread_local! {
    static CLEANUP_COST_SCOPE:std::cell::RefCell<Option<Arc<CleanupCostStats>>>=const {std::cell::RefCell::new(None)};
}
#[cfg(test)]
struct CleanupCostContext {prior:Option<Arc<CleanupCostStats>>}
#[cfg(test)]
impl Drop for CleanupCostContext {
    fn drop(&mut self) {CLEANUP_COST_SCOPE.with(|slot|{let _=slot.replace(self.prior.take());});}
}
// Entered only around synchronous owner checks/preflight/send hooks, never across an await.
#[cfg(test)]
pub(crate) fn cost_subspan(label:&'static str)->Option<CleanupCostSpan> {
    CLEANUP_COST_SCOPE.with(|slot|slot.borrow().as_ref().map(|stats|
        CleanupCostSpan {stats:stats.clone(),label,began:Instant::now()}))
}

struct Original {
    admission:ReadAdmission, initial:RecruitBefore, selection:facts::Selection,
    intent:crate::recruit_domain::CleanupIntent,
    funding_policy:Option<crate::settings::recruit_policy::PolicyOrigin>,
    journal:JournalCustody, legacy:Option<Arc<RecruitGuard>>,run:uuid::Uuid,attempt:uuid::Uuid,
    call:CallLife, selected_at:Instant, preview:OnceLock<PreviewSeal>,
    rechecked:OnceLock<RecruitBefore>,post:OnceLock<RecruitBefore>,
    handed:OnceLock<String>,wire:AtomicU8,final_seal:Mutex<Option<FinalSeal>>,
    #[cfg(test)] cost:Arc<CleanupCostStats>,
}
struct PreviewSeal {preview:facts::Preview,outbound:Outbound,history:Vec<Packet>}
#[derive(Clone)]
pub(crate) struct CleanupOwner(Arc<Original>);
impl CleanupOwner {
    #[cfg(test)]
    fn cost_span(&self,label:&'static str)->CleanupCostSpan {
        CleanupCostSpan {stats:self.0.cost.clone(),label,began:Instant::now()}
    }
    #[cfg(test)]
    fn cost_context(&self)->CleanupCostContext {
        CleanupCostContext {prior:CLEANUP_COST_SCOPE.with(|slot|slot.replace(Some(self.0.cost.clone())))}
    }
    #[cfg(test)]
    fn cost_report(&self,stage:&str) {
        if let Ok(rows)=self.0.cost.rows.lock() {
            eprintln!("[cleanup-cost] stage={stage} inclusive_count_total_us_max_us={}",
                serde_json::to_string(&*rows).unwrap_or_else(|_|"unavailable".into()));
        }
    }

    #[cfg(all(test,windows))]
    pub(crate) fn test_owner_probe230(&self)->impl Fn()->usize+'static {
        let weak=Arc::downgrade(&self.0);move ||weak.strong_count()
    }
    pub(crate) fn journal_current193(&self)->Result<(),String> {self.original()?;self.0.journal.current()}
    pub(crate) fn wire_possible193(&self)->bool {self.0.wire.load(Ordering::SeqCst)!=0}
    pub(crate) fn require_invocation193(&self,admission:&ReadAdmission,run:uuid::Uuid)->Result<(),String> {
        if !self.0.admission.same(admission) || self.run_id()!=run {return Err("Foreign retained cleanup attempt".into());}
        self.original()
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn journal_path(&self)->&Path {self.0.journal.path()}
    pub(crate) fn account(&self)->&str {self.0.admission.account()}
    pub(crate) fn channel(&self)->&str {self.0.admission.channel()}
    pub(crate) fn rid(&self)->u32 {self.0.admission.role().rid}
    pub(crate) fn server(&self)->&str {&self.0.admission.role().server_id}
    pub(crate) fn run_id(&self)->uuid::Uuid {self.0.run}
    pub(crate) fn attempt_id(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn day(&self)->Result<i64,String> {self.0.admission.day().map_err(|e|e.to_string())}
    pub(crate) fn selection_evidence(&self)->Value {self.0.selection.evidence()}
    pub(crate) fn values(&self)->Value {self.0.selection.values()}
    pub(crate) fn wallet_packet(&self)->&Packet {&self.original_before().0.resources.baseline}
    pub(crate) fn clock_packet(&self)->Result<&Packet,String> {
        self.original_before().0.frames.iter().rev().find(|row|row.packet.command==1199)
            .map(|row|&row.packet).ok_or_else(||"Original cleanup clock missing".into())
    }
    pub(crate) fn timestamp(&self)->Result<i64,String> {
        self.clock_packet()?.data.as_ref().and_then(|row|row.get("time")).and_then(Value::as_i64)
            .ok_or_else(||"Original cleanup clock malformed".into())
    }
    fn original_before(&self)->&RecruitBefore {self.0.rechecked.get().unwrap_or(&self.0.initial)}
    pub(crate) fn source_evidence(&self)->Result<Value,String> {self.0.admission.source_evidence()}
    pub(crate) fn before_evidence(&self)->Result<Value,String> {persisted::before(self)}
    pub(crate) fn original(&self)->Result<(),String> {
        self.0.admission.check_result_custody()?;self.0.journal.original()?;
        if let Some(legacy)=&self.0.legacy {legacy.original(self.0.admission.identity())?;}
        if self.0.run.is_nil() || self.0.attempt.is_nil()
            || !self.0.initial.0.admission.same(&self.0.admission) {return Err("Foreign cleanup owner".into());}
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        #[cfg(test)] let _context=self.cost_context();
        #[cfg(test)] let _all=self.cost_span("current.full");
        self.original()?;
        {
            #[cfg(test)] let _cost=self.cost_span("current.admission");
            self.0.admission.recheck()?;
        }
        {
            #[cfg(test)] let _cost=self.cost_span("current.journal");
            self.0.journal.current()?;
        }
        if let Some(legacy)=&self.0.legacy {
            #[cfg(test)] let _cost=self.cost_span("current.legacy");
            legacy.current(self.0.admission.identity())?;
        }
        {
            #[cfg(test)] let _cost=self.cost_span("current.intent");
            self.check_intent_current()?;
        }
        self.0.call.check().map_err(|e|e.to_string())
    }
    pub(crate) fn stale_unsent_reservation(&self)->bool {
        self.0.wire.load(Ordering::SeqCst)==0 && self.current().is_ok()
            && self.0.rechecked.get().is_some_and(|read|read.0.passes.iter().any(|pass|
                Instant::now().checked_duration_since(pass.ended).is_some_and(|age|age>MAX_WINDOW)))
    }
    fn selection_age(&self)->Result<(),Cause> {
        // The preview is followed by a second complete two-pass roster read.
        // Allow time for that read, not for acting on a stale roster.
        let limit=Duration::from_secs(45);
        let now=Instant::now();
        #[cfg(all(test,windows))]
        let now=if tests::EXPIRED_SELECTION.with(|flag|flag.get()) {
            self.0.selected_at+limit+Duration::from_millis(1)
        } else {now};
        if now.checked_duration_since(self.0.selected_at).is_none_or(|age|age>limit) {
            #[cfg(test)] self.failure_age296("selection-expired",now);
            return Err(Cause::ScopeChanged);
        }
        if let Some(rechecked)=self.0.rechecked.get() {
            // Before installing this pair we checked both ages, every owned
            // row, and every protection twice. Age from the last identical
            // pass; keep the original selection deadline and input cursor.
            let [first,last]=&rechecked.0.passes;
            collected_age(first.ended,last.ended)?;
            return collected_age(last.ended,now);
        }
        // Selection already checked both passes. Only the read-only preview may
        // use the latest matching pass; removal requires a separate recheck.
        if self.0.preview.get().is_none() && self.0.wire.load(Ordering::SeqCst)==0 {
            let [first,last]=&self.original_before().0.passes;
            collected_age(first.ended,last.ended)?;
            return collected_age(last.ended,now);
        }
        self.original_before().check_collection_age(now).map_err(|error| {
            #[cfg(test)] self.failure_age296("initial-expired",now);
            error
        })
    }
    #[cfg(test)]
    fn failure_age296(&self,stage:&str,now:Instant) {
        self.cost_report(stage);
        eprintln!("[cleanup296] stage={stage} wire={} selected_ms={:?} initial_ms={:?}",
            self.0.wire.load(Ordering::SeqCst),now.checked_duration_since(self.0.selected_at).map(|age|age.as_millis()),
            self.0.initial.0.passes.iter().map(|pass|now.checked_duration_since(pass.ended).map(|age|age.as_millis())).collect::<Vec<_>>());
    }
    fn phase(&self,name:&str,facts:Value)->Result<Value,String> {
        let before=self.0.handed.get().ok_or("Cleanup handoff hash unavailable")?;
        Ok(json!({"attempt":self.attempt_id().simple().to_string(),"beforeSha256":before,
            "requestSha256":hash(&Codec::bundled().map_err(|_|"Native codec unavailable")?
                .encode(11076,&self.values()).map_err(|_|"Cleanup body invalid")?),"phase":name,"facts":facts}))
    }
}

pub(crate) struct CleanupCheck<'a> {actor:&'a mut Actor,owner:CleanupOwner}
impl CleanupCheck<'_> {
    pub(crate) fn owner(&self)->&CleanupOwner {&self.owner}
    pub(crate) fn recheck(&mut self)->Result<(),String> {
        self.recheck_in(None)
    }
    pub(crate) fn recheck_in(&mut self,original_db:Option<&rusqlite::Connection>)->Result<(),String> {
        self.owner.current()?;
        if self.owner.0.wire.load(Ordering::SeqCst)!=0 {return Err("Cleanup wire already entered".into());}
        let started=Instant::now();
        self.actor.cleanup_final_input_after_current_in(&self.owner,false,original_db).map_err(|e| {
            let [first,last]=&self.owner.original_before().0.passes;
            eprintln!("分解登记检查失败：{e}，锁内={}，校验 {:?}，采集后 {:?}/{:?}，候选年龄 {:?}",
                original_db.is_some(),started.elapsed(),first.ended.elapsed(),last.ended.elapsed(),self.owner.0.selected_at.elapsed());
            e.to_string()
        })
    }
}
#[derive(Clone)]
struct Outbound {body:Arc<[u8]>,wire:Arc<[u8]>,floor:u64,serial:u64,written_at:Option<Instant>}
struct QueryOwner {command:u16,body:Arc<[u8]>,floor:u64,began:Instant,
    reply:Option<Packet>,send:Option<Outbound>}
struct FinalSeal {cursor:u64,input:u64,version:u64,at:Instant}
pub(in crate::transport) struct CleanupState {
    owner:CleanupOwner,frames:Vec<Retained>,bytes:usize,version:u64,serial:u64,
    query:Option<QueryOwner>,reading:bool,failure:Option<Cause>,
    fixed_clock_refresh:bool,
    permit:Option<Arc<Mutex<CleanupPermit>>>,deletion:Option<Outbound>,ack:Option<Packet>,
}
impl CleanupState {
    pub(in crate::transport) fn unresolved180(&self,completed:&[Arc<CleanupPublication>])->(bool,bool) {
        let complete=completed.iter().any(|native|native.owner.same(&self.owner));
        (!complete&&self.permit.is_some(),!complete&&self.owner.0.wire.load(Ordering::SeqCst)!=0)
    }
    pub(in crate::transport) fn delegates_read(&self)->bool {self.reading}
    fn live(&self)->Result<(),Cause> {
        if let Some(cause)=self.failure {return Err(cause);}
        self.owner.0.call.check()?;
        self.owner.0.admission.result_live().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,at:Instant,
        original_at:std::time::Instant,reader:&ReadState) {
        let result=(|| {
            self.live()?;
            let floor=self.frames.last().map_or(self.owner.0.initial.0.cursor,|row|row.packet.sequence);
            if floor.checked_add(1)!=Some(packet.sequence) {return Err(Cause::ScopeChanged);}
            self.bytes=self.bytes.checked_add(packet.body.len()).and_then(|n|n.checked_add(6))
                .filter(|n|*n<=MAX_BYTES).ok_or(Cause::ScopeChanged)?;
            if self.frames.len()>=MAX_FRAMES {return Err(Cause::ScopeChanged);}
            self.frames.push(Retained {packet:packet.clone(),at,original_at});
            self.version=self.version.checked_add(1).ok_or(Cause::ScopeChanged)?;
            state::native(codec,packet)?;
            if packet.command==10310 {return Err(Cause::Disconnected);}
            if self.reading {
                reader.check_owner(&self.owner.0.admission)?;
                if !Arc::ptr_eq(&reader.origin,&self.owner.0.initial.0.origin) {return Err(Cause::ScopeChanged);}
                self.received_fixed_clock145(packet,reader)?;
                return Ok(());
            }
            if let Some(query)=&mut self.query {
                if packet.command==query.command {
                    if query.reply.is_some() || packet.sequence<=query.floor {return Err(Cause::InvalidPacket);}
                    if query.send.as_ref().is_none_or(|send|send.written_at.is_none()
                        ||send.body!=query.body||send.floor!=query.floor) {return Err(Cause::ScopeChanged);}
                    query.reply=Some(packet.clone());
                    if packet.command==11076 {
                        if self.ack.is_some() {return Err(Cause::InvalidPacket);}
                        let outbound=self.deletion.clone().ok_or(Cause::ScopeChanged)?;
                        let witness=CleanupAck {owner:self.owner.clone(),packet:packet.clone(),outbound};
                        // Retain the exact original ACK even if CURRENT was edited after send.
                        self.permit.as_ref().ok_or(Cause::ScopeChanged)?.lock().map_err(|_|Cause::ScopeChanged)?
                            .ack(&witness).map_err(|_|Cause::ScopeChanged)?;
                        self.ack=Some(packet.clone());
                    }
                    return Ok(());
                }
            }
            if self.owner.0.wire.load(Ordering::SeqCst)==2
                && matches!(packet.command,10302|10305|10510|10511|10512|11006) {return Ok(());}
            if matches!(packet.command,1199|10102) {return Ok(());}
            if crate::recruit_domain::protection::invalidates_protection(packet.command)
                || matches!(packet.command,10302|10500|10504|23200|23201|23202|23204|11075|11076|11095|23212|16607) {
                return Err(Cause::ScopeChanged);
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}

pub(crate) struct CleanupWire {owner:CleanupOwner,facts:Value}
pub(crate) struct CleanupAck {owner:CleanupOwner,packet:Packet,outbound:Outbound}
pub(crate) struct CleanupKnown {owner:CleanupOwner,facts:Value}
pub(crate) struct CleanupPublication {owner:CleanupOwner,facts:Value}
pub(crate) struct CleanupUnsent {owner:CleanupOwner}
macro_rules! witness {
    ($kind:ty,$name:literal,$facts:expr)=>{
        impl $kind {
            pub(crate) fn original_owner(&self)->&CleanupOwner {&self.owner}
            pub(crate) fn check(&self)->Result<(),String> {self.owner.original()?;self.owner.0.journal.current()}
            pub(crate) fn evidence(&self)->Result<Value,String> {self.owner.phase($name,($facts)(self))}
        }
    };
}
witness!(CleanupWire,"wire_entered",|value:&CleanupWire|value.facts.clone());
witness!(CleanupAck,"ack",|value:&CleanupAck|json!({"packet":fact(&value.packet),
    "floor":value.outbound.floor,"serial":value.outbound.serial,"wire":value.outbound.wire.as_ref(),
    "written":value.outbound.written_at.is_some()}));
witness!(CleanupKnown,"known",|value:&CleanupKnown|value.facts.clone());
witness!(CleanupPublication,"complete",|value:&CleanupPublication|value.facts.clone());
impl CleanupPublication {
    pub(crate) fn same_owner193(&self,owner:&CleanupOwner)->bool {self.owner.same(owner)}
    pub(crate) fn require_invocation180(&self,admission:&ReadAdmission,run:uuid::Uuid)->Result<(),String> {
        if !self.owner.0.admission.same(admission) || self.owner.run_id()!=run {
            return Err("Foreign configured cleanup completion".into());
        }
        self.check()
    }
}
impl CleanupUnsent {
    pub(crate) fn original_owner(&self)->&CleanupOwner {&self.owner}
    pub(crate) fn check(&self)->Result<(),String> {
        self.owner.original()?;
        if self.owner.0.wire.load(Ordering::SeqCst)!=0 {return Err("Cleanup may have entered wire".into());}
        Ok(())
    }
    pub(crate) fn evidence(&self)->Result<Value,String> {self.owner.phase("not_sent",json!({"wireNeverEntered":true}))}
}
pub(crate) struct CleanupPublicationCheck<'a> {actor:&'a mut Actor,owner:CleanupOwner}
impl CleanupPublicationCheck<'_> {
    pub(crate) fn recheck(&mut self,native:&CleanupPublication)->Result<(),String> {
        if !self.owner.same(&native.owner) {return Err("Foreign cleanup publication".into());}
        self.owner.current()?;
        self.actor.drain_recruit_input().map_err(|e|e.cause.to_string())?;
        let state=self.actor.recruit_cleanup.as_ref().ok_or("Cleanup state missing")?;
        state.live().map_err(|e|e.to_string())?;
        let locked=self.owner.0.final_seal.lock().map_err(|_|"Cleanup final seal unavailable")?;
        let seal=locked.as_ref().ok_or("Cleanup final read missing")?;
        let post=self.owner.0.post.get().ok_or("Cleanup postread missing")?;
        if self.actor.sequence!=seal.cursor || state.version!=seal.version
            || self.actor.stonedun_reads.input_counter().load(Ordering::SeqCst)!=seal.input
            || !self.actor.buffer.is_empty()
            || Instant::now().checked_duration_since(seal.at).is_none_or(|age|age>=Duration::from_secs(9)) {
            return Err("Cleanup final input changed or expired".into());
        }
        post.check_collection_age(Instant::now()).map_err(|e|e.to_string())?;
        self.owner.0.admission.original_result_actor(&self.actor.codec,self.actor.session_nonce,
            self.actor.latest_role.as_ref(),self.actor.native_clock.as_ref(),self.actor.activity_epoch.load(Ordering::SeqCst))
            .map_err(|e|e.to_string())?;
        self.owner.current()
    }
}

/// Shared atomic use survives clones, but never serialization or process restart.
#[derive(Clone)]
pub(crate) struct ReleasedSlotCredit(Arc<Credit>);
struct Credit {owner:CleanupOwner,before:RecruitBefore,used:AtomicBool,
    publication180:Arc<CleanupPublication>}
pub(crate) struct SlotUse {credit:Arc<Credit>}
impl ReleasedSlotCredit {
    pub(crate) fn consume(self,admission:&ReadAdmission,before:&RecruitBefore)->Result<SlotUse,String> {
        let credit=&self.0;
        credit.owner.current()?;
        if !credit.owner.0.admission.same(admission) || !credit.before.same_owner(before)
            || credit.owner.0.selection.ids.len()!=credit.owner.0.selection.deficit as usize || credit.owner.0.wire.load(Ordering::SeqCst)!=2 {
            return Err("Foreign or stale cleanup slot credit".into());
        }
        before.check_collection_age(Instant::now()).map_err(|e|e.to_string())?;
        if credit.used.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err() {
            return Err("Cleanup slot credit already used".into());
        }
        Ok(SlotUse {credit:self.0})
    }
}
impl SlotUse {
    pub(crate) fn completed_evidence180(&self)->Result<Value,String> {
        let native=&self.credit.publication180;
        if !native.owner.same(&self.credit.owner) || !self.credit.used.load(Ordering::SeqCst) {
            return Err("Foreign or unused cleanup completion".into());
        }
        native.check()?;
        native.evidence()
    }
    pub(crate) fn match_domain_proposal(&self,planner:&crate::recruit_domain::RecruitPlanner,
        proposal:&crate::recruit_domain::RecruitProposal,current:&crate::recruit_domain::RecruitObservation)->Result<(),String> {
        self.credit.owner.0.intent.match_post_proposal(planner,proposal,current,self.credit.owner.0.admission.options())
            .map_err(|e|e.to_string())
    }
    pub(crate) fn recheck_after_owned_output(&self,admission:&ReadAdmission,before:&RecruitBefore)->Result<(),String> {
        self.credit.owner.current()?;
        if !self.credit.used.load(Ordering::SeqCst) || !self.credit.owner.0.admission.same(admission)
            || !self.credit.before.same_owner(before) || before.0.origin.closed.load(Ordering::SeqCst)
            || before.0.input!=before.0.origin.input.load(Ordering::SeqCst) {
            return Err("Original cleanup slot use changed before draw bytes".into());
        }
        before.check_collection_age(Instant::now()).map_err(|e|e.to_string())
    }
    pub(crate) fn recheck(&self,admission:&ReadAdmission,before:&RecruitBefore)->Result<(),String> {
        self.credit.owner.current()?;
        if !self.credit.used.load(Ordering::SeqCst) || !self.credit.owner.0.admission.same(admission)
            || !self.credit.before.same_owner(before)
            || before.0.version!=before.0.origin.version.load(Ordering::SeqCst)
            || before.0.input!=before.0.origin.input.load(Ordering::SeqCst) {
            return Err("Cleanup slot use invalidated by input, acquisition or source".into());
        }
        before.check_collection_age(Instant::now()).map_err(|e|e.to_string())
    }
    pub(crate) fn run_id(&self)->uuid::Uuid {self.credit.owner.run_id()}
    pub(crate) fn check_domain_boundary(&self,boundary:crate::recruit_domain::ReadBoundary)->Result<(),String> {
        self.recheck(&self.credit.owner.0.admission,&self.credit.before)?;
        if self.credit.before.pools().boundary()==boundary {Ok(())}else{Err("Foreign cleanup boundary".into())}
    }
    pub(crate) fn domain_slot_admission(&self)->crate::recruit_domain::SlotAdmission {
        crate::recruit_domain::SlotAdmission::ReleasedCleanupSlot {
            cleanup_attempt:self.credit.owner.attempt_id().simple().to_string(),
            run:self.run_id().simple().to_string(),released_slots:1,
        }
    }
    pub(crate) fn evidence(&self)->Value {json!({"cleanupAttempt":self.credit.owner.attempt_id().simple().to_string(),
        "run":self.run_id().simple().to_string(),"releasedSlots":1,"nativeRosterTotalKnown":false})}
}
pub(super) struct CleanupCompleted {pub(super) before:RecruitBefore,pub(super) credit:ReleasedSlotCredit}

#[cfg(all(test,windows))]
#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub(crate) enum SqlPoint {Reserve,Handoff,Wire,Final}
#[cfg(all(test,windows))]
thread_local! {
    static SQL_HOOKS:std::cell::RefCell<BTreeMap<SqlPoint,Box<dyn FnOnce()>>>=
        std::cell::RefCell::new(BTreeMap::new());
    static CREDIT_HOOK:std::cell::RefCell<Option<Box<dyn FnOnce(&ReleasedSlotCredit,&ReadAdmission,&RecruitBefore)>>>=
        const {std::cell::RefCell::new(None)};
}
#[cfg(all(test,windows))]
pub(crate) fn test_sql_hook(point:SqlPoint) {
    if let Some(hook)=SQL_HOOKS.with(|hooks|hooks.borrow_mut().remove(&point)) {hook();}
}
#[cfg(all(test,windows))]
pub(in crate::transport) fn take_test_partial_cleanup_prefix(command:u16,bytes:&[u8])->Option<usize> {
    tests::take_partial_prefix(command,bytes)
}
#[cfg(all(test,windows))]
pub(in crate::transport) async fn pause_cleanup_socket145(command:u16,stream:&mut TcpStream,bytes:&[u8],diagnostic:&crate::transport::CloseState)->Result<(),Failure> {
    tests::edges145::pause_socket(command,stream,bytes,diagnostic).await
}

#[cfg(all(test,windows))]
#[path="recruit_cleanup_tests.rs"]
mod tests;

impl CleanupOwner{pub(crate) fn socket_wire_evidence(&self,floor:u64,serial:u64,body:&[u8],wire:&[u8])->Result<Value,String>{self.phase("wire_entered",json!({"floor":floor,"serial":serial,"command":11076,"body":body,"wire":wire}))}}

impl CleanupOwner{pub(crate) fn original_socket_before_hash(&self)->Result<&str,String>{self.original()?;self.0.handed.get().map(String::as_str).ok_or_else(||"Original durable native handoff hash unavailable".into())}}
