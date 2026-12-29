//! A single intended native draw, owned and settled by the original queued Actor.
use super::*;
use crate::{economic::{Journal,recruit::RecruitPermit},
    recruit_domain::{BoundedSingleRoster,Consumption,RecruitBudget,RecruitDiamondPolicy,
        RecruitNext,RecruitPlanner,RecruitProposal,RecruitResources,RecruitRules,RecruitWallet},
    settings::{recruit::JournalCustody,recruit_policy::PolicyOrigin},
    legacy_admission::recruit::RecruitGuard};
use sha2::{Digest,Sha256};
use std::{path::Path,sync::{Mutex,OnceLock,atomic::AtomicU8}};

#[path="recruit_draw_settlement.rs"]
mod settlement;
#[path="recruit_native_action_actor.rs"]
mod actor;
#[path="recruit_native_action_persisted.rs"]
mod persisted;
#[path="recruit_action_cleanup130.rs"]
mod cleanup_prepare;
#[path="recruit_configured180.rs"]
pub(crate) mod configured180;
pub(crate) use persisted::validate_persisted_draw;

fn hash(bytes:&[u8])->String {format!("{:X}",Sha256::digest(bytes))}
fn fact(packet:&Packet)->Value {
    json!({"sequence":packet.sequence,"command":packet.command,"body":packet.body.as_ref(),
        "tail":packet.tail.as_ref(),"data":packet.data})
}

struct Original {
    admission:ReadAdmission,before:RecruitBefore,proposal:RecruitProposal,
    slot_use:Option<super::cleanup::SlotUse>,
    policy:Option<PolicyOrigin>,journal:JournalCustody,legacy:Option<Arc<RecruitGuard>>,
    run:uuid::Uuid,attempt:uuid::Uuid,wire:AtomicU8,handed:OnceLock<String>,
    final_seal:Mutex<Option<FinalSeal>>,
}
#[derive(Clone)]
pub(crate) struct ActionOwner(Arc<Original>);
impl ActionOwner {
    #[cfg(all(test,windows))]
    pub(crate) fn test_owner_probe230(&self)->impl Fn()->usize+'static {
        let weak=Arc::downgrade(&self.0);move ||weak.strong_count()
    }
    pub(crate) fn journal_current193(&self)->Result<(),String> {self.check_original()?;self.0.journal.current()}
    pub(crate) fn wire_possible193(&self)->bool {matches!(self.0.wire.load(Ordering::SeqCst),1|2)}
    // Only a synchronous refusal in the two guards *before* write_all can
    // seal a daily free draw as unsent. Cancellation and I/O errors cannot.
    fn refused_before_socket(&self) {
        if self.0.admission.daily() && self.0.admission.options().normalized_values()["allow_gold"]==false
            && matches!(self.proposal().consumption(),crate::recruit_domain::Consumption::Free{..}|crate::recruit_domain::Consumption::OwnedItem{..}) {
            let _=self.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst);
        }
    }
    pub(crate) fn require_invocation193(&self,admission:&ReadAdmission,run:uuid::Uuid)->Result<(),String> {
        if !self.0.admission.same(admission) || self.run_id()!=run {return Err("Foreign retained draw attempt".into());}
        self.check_original()
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn journal_path(&self)->&Path {self.0.journal.path()}
    pub(crate) fn account(&self)->&str {self.0.admission.account()}
    pub(crate) fn channel(&self)->&str {self.0.admission.channel()}
    pub(crate) fn rid(&self)->u32 {self.0.admission.role().rid}
    pub(crate) fn server(&self)->&str {&self.0.admission.role().server_id}
    pub(crate) fn run_id(&self)->uuid::Uuid {self.0.run}
    pub(crate) fn attempt_id(&self)->uuid::Uuid {self.0.attempt}
    pub(crate) fn proposal(&self)->&RecruitProposal {&self.0.proposal}
    pub(crate) fn policy(&self)->Option<&PolicyOrigin> {self.0.policy.as_ref()}
    pub(crate) fn timestamp(&self)->i64 {self.clock_packet().data.as_ref().expect("sealed native1199")
        ["time"].as_i64().expect("validated native timestamp")}
    pub(crate) fn day(&self)->Result<i64,String> {self.0.admission.day().map_err(|error|error.to_string())}
    pub(crate) fn clock_packet(&self)->&Packet {
        self.0.before.0.frames.iter().rev().find(|row|row.packet.command==1199)
            .map(|row|&row.packet).expect("sealed acquisition has final1199")
    }
    pub(crate) fn wallet_packet(&self)->Option<&Packet> {Some(&self.0.before.0.resources.baseline)}
    pub(crate) fn original_current_wallet(&self)->Result<Value,String> {
        self.check_original()?;
        let resources=&self.0.before.0.resources;
        let mut wallet=crate::assets::Snapshot::full(resources.baseline.sequence,
            Some(state::native(Codec::bundled().map_err(|_|"Native codec unavailable")?,&resources.baseline)
                .map_err(|_|"Original wallet baseline invalid")?.clone()));
        for packet in &resources.updates {
            let data=state::native(Codec::bundled().map_err(|_|"Native codec unavailable")?,packet)
                .map_err(|_|"Original wallet update invalid")?;
            match packet.command {
                10302=>wallet=crate::assets::Snapshot::full(packet.sequence,Some(data.clone())),
                10305=>wallet.apply(packet.sequence,Some(data)),
                _=>return Err("Unexpected original wallet source".into()),
            }
        }
        let current=wallet.data.ok_or("Original wallet invalidated")?;
        if current!=resources.wallet {return Err("Original current wallet replay mismatch".into());}
        Ok(current)
    }
    pub(crate) fn source_evidence(&self)->Value {
        json!({"selection":self.0.admission.source_evidence().expect("held original source"),
            "policy":self.policy().map(PolicyOrigin::evidence)})
    }
    pub(crate) fn before_evidence(&self)->Value {persisted::before(self)}
    pub(crate) fn check_original(&self)->Result<(),String> {
        self.0.admission.check_result_custody()?;
        self.0.journal.original()?;
        if let Some(legacy)=&self.0.legacy {legacy.original(self.0.admission.identity())?;}
        if self.0.run.is_nil() || self.0.attempt.is_nil()
            || !self.0.before.0.admission.same(&self.0.admission) {
            return Err("Original recruit action owner changed".into());
        }
        Ok(())
    }
    fn current(&self)->Result<(),String> {
        self.check_original()?;self.0.admission.recheck()?;self.0.journal.current()?;
        if let Some(legacy)=&self.0.legacy {legacy.current(self.0.admission.identity())?;}
        if let Some(policy)=self.policy() {self.0.admission.check_policy(policy)?;}
        Ok(())
    }
    fn evidence(&self,phase:&str,facts:Value)->Value {
        json!({"attempt":self.attempt_id().simple().to_string(),
            "beforeSha256":self.0.handed.get().expect("original durable handoff"),
            "requestSha256":hash(&Codec::bundled().expect("bundled codec").encode(23201,
                &self.proposal().request_values()).expect("validated proposal")),
            "phase":phase,"facts":facts})
    }
}

pub(crate) struct ActionCheck<'a> {actor:&'a mut Actor,owner:ActionOwner,failed_at:Option<&'static str>}
impl ActionCheck<'_> {
    pub(crate) fn owner(&self)->&ActionOwner {&self.owner}
    pub(crate) fn recheck(&mut self)->Result<(),String> {
        self.failed_at=Some("角色或设置变化");
        self.owner.current()?;
        self.failed_at=Some("分解槽位凭据失效");
        if let Some(slot)=&self.owner.0.slot_use {
            if slot.run_id()!=self.owner.run_id() {return Err("Foreign cleanup run".into());}
            slot.recheck(&self.owner.0.admission,&self.owner.0.before)?;
        }
        self.failed_at=Some("招募已进入发送阶段");
        if self.owner.0.wire.load(Ordering::SeqCst)!=0 {return Err("Original draw wire already entered".into());}
        self.failed_at=Some("连接有新输入或已断开");
        self.actor.drain_recruit_input().map_err(|error|error.cause.to_string())?;
        self.failed_at=Some("角色数据已更新，需要重新读取");
        let before=&self.owner.0.before.0;
        if !self.actor.buffer.is_empty() || self.actor.sequence!=before.cursor
            || !Arc::ptr_eq(&self.actor.recruit_reads.origin,&before.origin)
            || before.version!=before.origin.version.load(Ordering::SeqCst)
            || before.input!=before.origin.input.load(Ordering::SeqCst) {
            return Err("Original recruit input changed before action".into());
        }
        self.failed_at=Some("招募数据已过期");
        self.owner.0.before.check_collection_age(Instant::now()).map_err(|error|error.to_string())?;
        self.failed_at=Some("角色或时间校验失败");
        // owner.current() brackets this synchronous check with full admission checks.
        let (guard,_) = self.owner.0.admission.check_control_actor_buffered(&self.actor.codec,self.actor.session_nonce,
            self.actor.latest_role.as_ref(),self.actor.native_clock.as_ref(),self.actor.activity_epoch.load(Ordering::SeqCst))
            .map_err(|error|error.to_string())?;
        self.failed_at=Some("角色或设置变化");
        self.owner.current()?;
        self.failed_at=Some("服务器时间或服务日变化");
        let now=guard.server_time().map_err(|error|error.to_string())?;
        self.owner.0.admission.check_daily_clock190(now).map_err(|error|error.to_string())?;
        self.failed_at=None;
        Ok(())
    }
}

#[derive(Clone)]
struct Outbound {command:u16,body:Arc<[u8]>,wire:Arc<[u8]>,floor:u64,serial:u64,written_at:Option<Instant>}
struct QueryOwner {command:u16,body:Arc<[u8]>,responses:Vec<u16>,multi:bool,
    floor:u64,began:Instant,replies:Vec<Packet>,send:Option<Outbound>}
struct FinalSeal {cursor:u64,input:u64,version:u64,at:Instant,clock:NativeTime}

pub(in crate::transport) struct ActionState {
    owner:ActionOwner,call:CallLife,frames:Vec<Retained>,bytes:usize,serial:u64,
    sends:Vec<Outbound>,
    query:Option<QueryOwner>,version:u64,failure:Option<Cause>,permit:Option<Arc<Mutex<RecruitPermit>>>,
    draw:Option<Outbound>,ack:Option<Packet>,
}

impl ActionState {
    fn live(&self)->Result<(),Cause> {
        if let Some(cause)=self.failure {return Err(cause);}
        self.call.check()?;self.owner.0.admission.result_live().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,at:Instant,
        original_at:std::time::Instant) {
        let result=(|| {
            self.live()?;
            let expected=self.frames.last().map_or_else(||self.draw.as_ref().map(|wire|wire.floor)
                .or_else(||self.query.as_ref().map(|query|query.floor)),|row|Some(row.packet.sequence))
                .ok_or(Cause::ScopeChanged)?.checked_add(1).ok_or(Cause::ScopeChanged)?;
            if packet.sequence!=expected {return Err(Cause::ScopeChanged);}
            let bytes=self.bytes.checked_add(packet.body.len()).and_then(|bytes|bytes.checked_add(6))
                .filter(|bytes|*bytes<=MAX_BYTES).ok_or(Cause::ScopeChanged)?;
            if self.frames.len()>=MAX_FRAMES {return Err(Cause::ScopeChanged);}
            self.frames.push(Retained {packet:packet.clone(),at,original_at});self.bytes=bytes;
            self.version=self.version.checked_add(1).ok_or(Cause::ScopeChanged)?;
            // Equipment display notifications may have a server-specific tail.
            // Keep their position and raw bytes, but never use them as proof.
            if packet.command==30600 && self.ack.is_some() && self.query.as_ref().is_some_and(|q|q.command==23201) {
                return Ok(());
            }
            state::native(codec,packet)?;
            if packet.command==10310 {return Err(Cause::Disconnected);}
            if matches!(packet.command,11095|23212|11075|11076|16607) {return Err(Cause::ScopeChanged);}
            if let Some(query)=&mut self.query {
                if query.responses.contains(&packet.command) {
                    if query.send.as_ref().is_none_or(|send|send.written_at.is_none()) {return Err(Cause::ScopeChanged);}
                    if !query.multi && query.replies.iter().any(|old|old.command==packet.command) {
                        return Err(Cause::InvalidPacket);
                    }
                    if packet.command==23201 {
                        if self.ack.is_some() {return Err(Cause::InvalidPacket);}
                        crate::recruit_domain::RecruitResult::from_native(codec,packet)
                            .map_err(|_|Cause::InvalidPacket)?;
                        self.ack=Some(packet.clone());
                        let outbound=self.draw.clone().ok_or(Cause::ScopeChanged)?;
                        let witness=NativeAck {owner:self.owner.clone(),packet:packet.clone(),outbound};
                        self.permit.as_ref().ok_or(Cause::ScopeChanged)?.lock().map_err(|_|Cause::ScopeChanged)?
                            .ack(&witness).map_err(|_|Cause::ScopeChanged)?;
                    }
                    query.replies.push(packet.clone());return Ok(());
                }
            }
            if matches!(packet.command,10302|11002|11007) && self.owner.0.wire.load(Ordering::SeqCst)==2
                && self.query.as_ref().is_some_and(|query|query.command==23201)
                && matches!(self.owner.proposal().consumption(),Consumption::Free{..}|Consumption::OwnedItem{..}) {
                return Ok(());
            }
            if self.owner.0.wire.load(Ordering::SeqCst)==2
                && matches!(packet.command,10305|10510|10511|10512|11001|23202|23204) {return Ok(());}
            if crate::recruit_domain::protection::invalidates_protection(packet.command)
                || matches!(packet.command,10302|10500|10504|23200|23201|23204|10400|13000) {
                return Err(Cause::ScopeChanged);
            }
            Ok(())
        })();
        if let Err(cause)=result {self.failure.get_or_insert(cause);}
    }
}

pub(crate) struct NativeWireEntry {owner:ActionOwner,facts:Value}
pub(crate) struct NativeAck {owner:ActionOwner,packet:Packet,outbound:Outbound}
pub(crate) struct NativeSettlement {owner:ActionOwner,facts:Value,gold_debit:u32,gold_income:u32,diamond_debit:u32,diamond_income:u32}
pub(crate) struct NativePublication {owner:ActionOwner,facts:Value}
pub(crate) struct NativeUnsent {owner:ActionOwner}
macro_rules! witness {
    ($kind:ty,$phase:literal,$facts:expr)=> {
        impl $kind {
            pub(crate) fn original_owner(&self)->&ActionOwner {&self.owner}
            pub(crate) fn check(&self)->Result<(),String> {self.owner.check_original()?;self.owner.0.journal.current()}
            pub(crate) fn evidence(&self)->Value {self.owner.evidence($phase,($facts)(self))}
        }
    }
}
witness!(NativeWireEntry,"wire_entered",|native:&NativeWireEntry|native.facts.clone());
witness!(NativeAck,"ack",|native:&NativeAck|json!({"packet":fact(&native.packet),
    "floor":native.outbound.floor,"serial":native.outbound.serial,"wire":native.outbound.wire.as_ref()}));
witness!(NativeSettlement,"known",|native:&NativeSettlement|native.facts.clone());
witness!(NativePublication,"complete",|native:&NativePublication|native.facts.clone());
impl NativeSettlement {
    pub(crate) fn ledger_debit(&self)->u32 {self.diamond_debit}
    pub(crate) fn ledger_income(&self)->u32 {self.diamond_income}
    pub(crate) fn gross_gold_debit(&self)->u32 {self.gold_debit}
    pub(crate) fn gross_gold_income(&self)->u32 {self.gold_income}
    pub(crate) fn matches_proposal(&self,proposal:&RecruitProposal)->bool {
        self.owner.proposal().same_original(proposal)
    }
    pub(crate) fn send_floor(&self)->u64 {self.facts["sendFloor"].as_u64().expect("sealed send floor")}
    pub(crate) fn post_cursor(&self)->u64 {self.facts["postCursor"].as_u64().expect("sealed post cursor")}
    pub(crate) fn has_daily_progress(&self)->bool {self.facts.get("dailyProgress").is_some_and(Value::is_object)}
}
impl NativeUnsent {
    pub(crate) fn before_handoff(owner:ActionOwner)->Self {Self{owner}}
    pub(crate) fn original_owner(&self)->&ActionOwner {&self.owner}
    pub(crate) fn check(&self)->Result<(),String> {
        self.owner.check_original()?;
        self.owner.0.journal.current()?;
        if !matches!(self.owner.0.wire.load(Ordering::SeqCst),0|3) {return Err("Original wire may have entered".into());}Ok(())
    }
    pub(crate) fn socket_refused(&self)->bool {self.owner.0.wire.load(Ordering::SeqCst)==3}
}

pub(crate) struct PublicationCheck<'a> {actor:&'a mut Actor,owner:ActionOwner}
impl PublicationCheck<'_> {
    pub(crate) fn recheck(&mut self,native:&NativePublication)->Result<(),String> {
        if !self.owner.same(&native.owner) {return Err("Foreign recruit publication".into());}
        self.owner.current()?;self.actor.drain_recruit_input().map_err(|error|error.cause.to_string())?;
        let locked=self.owner.0.final_seal.lock().map_err(|_|"Original final seal unavailable")?;
        let seal=locked.as_ref().ok_or("Original final read seal missing")?;
        let action=self.actor.recruit_action.as_ref().ok_or("Original Actor action missing")?;
        action.live().map_err(|error|error.to_string())?;
        if seal.cursor!=self.actor.sequence || seal.version!=action.version
            || seal.input!=self.actor.stonedun_reads.input_counter().load(Ordering::SeqCst)
            || !self.actor.buffer.is_empty()
            || Instant::now().checked_duration_since(seal.at).is_none_or(|age|age>MAX_WINDOW) {
            return Err("Original recruit final resources changed or expired".into());
        }
        let (_,clock)=self.owner.0.admission.original_result_actor(&self.actor.codec,self.actor.session_nonce,
            self.actor.latest_role.as_ref(),self.actor.native_clock.as_ref(),self.actor.activity_epoch.load(Ordering::SeqCst))
            .map_err(|error|error.to_string())?;
        clock.continue_from(&seal.clock).map_err(|error|error.to_string())?;
        self.owner.current()
    }
}

#[derive(Default)]
pub(crate) struct SingleReport {pub(crate) settled:bool,pub(crate) pending:bool,pub(crate) cleanup_mutated:bool,
    pub(crate) attempt:Option<String>,pub(crate) before_wire:bool,pub(crate) detail:String,
    pub(crate) facts:Option<Value>,pub(crate) cleanup_required:Option<crate::recruit_domain::CleanupRequirement>,
    native180:Option<configured180::CompletedDraw180>,
    unavailable180:Option<configured180::Unavailable193>,
    idle180:Option<crate::recruit_domain::RecruitIdle>}
impl SingleReport {pub(crate) fn evidence(&self)->Value {json!({"settled":self.settled,"pending":self.pending,
    "attempt":self.attempt,"beforeWire":self.before_wire,"detail":self.detail,"facts":self.facts,
    "cleanupMutated":self.cleanup_mutated,
    "cleanupRequired":self.cleanup_required.as_ref().map(|requirement|json!({
        "requiredFreeSlots":requirement.required_free_slots,"observedCapacity":requirement.observed_capacity,
        "observedOccupancy":requirement.observed_occupancy,"observedBuyCount":requirement.observed_buy_count})),
    "grantsReplay":false})}}
pub(in crate::transport) struct SingleMessage {admission:ReadAdmission,cancel:CancellationToken,
    reply:oneshot::Sender<Result<SingleReport,Error>>,call:CallLife}
impl SingleMessage {pub(in crate::transport) fn disconnected(self) {
    let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
impl Session {
    pub(crate) async fn run_recruit_single(&self,admission:ReadAdmission,cancel:&CancellationToken)
        ->Result<SingleReport,Error> {
        admission.check_session(self).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let reply_live=Arc::new(AtomicBool::new(true));let _life=ReplyLife(reply_live.clone());
        let call=CallLife {cancel:cancel.clone(),reply_live,cleanup_mutated:Arc::new(AtomicBool::new(false)),
            cleanup_results180:None,cleanup_uncertain180:None,attempts193:None};
        let (reply,receive)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            result=self.messages.send(Message::RecruitSingle(Box::new(SingleMessage {admission,cancel:cancel.clone(),reply,call})) )
                =>result.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}

#[cfg(all(test,windows))]
pub(in crate::transport) fn take_test_partial_draw_prefix(command:u16,bytes:&[u8])->Option<usize> {
    tests::take_partial_prefix(command,bytes)
}
#[cfg(all(test,windows))]
pub(in crate::transport) fn take_arena235_partial(command:u16,bytes:&[u8])->Option<usize> {
    tests::arena235_tests::take_partial235(command,bytes)
}
#[cfg(all(test,windows))]
pub(in crate::transport) fn arena235_test_point(point:&'static str) {
    tests::arena235_tests::test_point235(point);
}
#[cfg(all(test,windows))]
pub(crate) fn test_before_sql127(owner:&ActionOwner,path:&Path,phase:&str) {
    tests::edges127::before_sql(owner,path,phase);
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_sql127(owner:&ActionOwner,path:&Path,phase:&str,ok:bool) {
    tests::edges127::after_sql(owner,path,phase,ok);
}
#[cfg(all(test,windows))]
pub(crate) fn test_transaction127(path:&Path,exclusive:bool) {
    tests::edges127::before_transaction(path,exclusive);
}
#[cfg(all(test,windows))]
#[path="recruit_native_action_tests.rs"]
pub(crate) mod tests;
#[cfg(all(test,windows))]
pub(crate) async fn story_sweep_native_journal_fixture(pending:bool)->(tempfile::TempDir,std::path::PathBuf) {
    Box::pin(tests::arena235_tests::story_sweep_native_tests::native_story_journal_directory(pending)).await
}
#[cfg(all(test,windows))]
pub(crate) async fn usegift_native_journal_fixture(pending:bool)->tempfile::TempDir {
    Box::pin(tests::arena235_tests::usegift_native_tests::native_gift_journal_directory(pending)).await
}
#[cfg(all(test,windows))]
pub(crate) async fn guildboss_native_journal_fixture(pending:bool)->tempfile::TempDir {
    tests::guildboss_native_tests::native_journal_directory(pending).await
}

#[cfg(all(test,windows))]
pub(crate) fn test_history146_cleanup(path:&Path,state:&str) {
    tests::history146::audit_cleanup(path,state);
}
#[cfg(all(test,windows))]
pub(crate) fn test_history146_raw_import(value:bool) {
    tests::history146::set_raw_import(value);
}
#[cfg(all(test,windows))]
pub(crate) fn test_history146_before_import(path:&Path) {
    tests::history146::fixture_before_import(path);
}
#[cfg(all(test,windows))]
pub(crate) fn test_history146_skip_gui_default()->bool {
    tests::history146::skip_gui_default()
}

#[cfg(all(test,windows))]
pub(crate) async fn reverse127_prepare(tag:&'static str,source:&Path) {
    Box::pin(tests::edges127::reverse127::prepare_selected(tag,source)).await;
}
#[cfg(all(test,windows))]
pub(crate) fn reverse127_writer(tag:&'static str,path:&Path,identity:&str) {
    tests::edges127::reverse127::writer_entered(tag,path,identity);
}
#[cfg(all(test,windows))]
pub(crate) fn reverse127_clock_origin(tag:&'static str,time:u32,at:Instant) {
    tests::edges127::reverse127::retain_clock(tag,time,at);
}
#[cfg(all(test,windows))]
pub(crate) fn reverse127_peer_clock()->Option<u32> {
    tests::edges127::reverse127::current_peer_clock()
}

impl ActionOwner{pub(crate) fn socket_wire_evidence(&self,floor:u64,serial:u64,body:&[u8],wire:&[u8])->Value{self.evidence("wire_entered",json!({"floor":floor,"serial":serial,"command":23201,"body":body,"wire":wire}))}}

impl ActionOwner{pub(crate) fn original_socket_before_hash(&self)->Result<&str,String>{self.check_original()?;self.0.handed.get().map(String::as_str).ok_or_else(||"Original durable native handoff hash unavailable".into())}}
