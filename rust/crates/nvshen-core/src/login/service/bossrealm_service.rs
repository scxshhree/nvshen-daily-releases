//! Saved account/manual and typed DAILY use the same actual Bossrealm producer.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
use std::sync::Arc;
use crate::{assets::SessionNonce, codec::Codec, run_scope::NativeTime, transport::Packet};

fn check_preflight_role(codec: &Codec, packet: &Packet, role: &Role, latest: u64) -> Result<(), String> {
    if packet.command != 10301 || packet.sequence != latest {
        return Err("BOSS秘境战前角色回包已变化".into());
    }
    let value = crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| "BOSS秘境战前角色回包不完整")?;
    if value["rid"].as_u64() != Some(u64::from(role.rid))
        || value["srv_id"].as_str() != Some(role.server_id.as_str())
        || value["name"].as_str() != Some(role.name.as_str()) {
        return Err("BOSS秘境战前角色与原始选择不符".into());
    }
    Ok(())
}

async fn preflight_clock(session: &Session, original: SessionNonce, role: &Role, cancel: &CancellationToken)
    -> Result<NativeTime, String> {
    if original != session.scope_nonce() || !session.is_connected() || cancel.is_cancelled() {
        return Err("BOSS秘境战前原始连接已变化".into());
    }
    let codec = Codec::bundled().map_err(|error| error.to_string())?;
    let purpose = NativeClockUse::MutationPreparation;
    // This packet identifies the selected role on this connection; it is not
    // a wallet or combat snapshot. The actor collects those separately.
    let packet = if let Some(packet) = session.latest_role().await {
        packet
    } else {
        session.request(codec, crate::transport::RequestSpec {
            command:10300, expected:10301, effect:crate::transport::Effect::ReadOnly, timeout:std::time::Duration::from_secs(6)
        }, &json!({}), cancel).await.map_err(|e| format!("战前读取当前角色失败：原连接未收到角色资料；{e}"))?
    };
    check_preflight_role(codec, &packet, role, session.native_role_sequence())?;
    let clock = session.observe_clock_for(cancel, purpose).await.map_err(|e| format!("战前核对服务器时间失败：{e}"))?;
    if cancel.is_cancelled() || !session.is_connected() || session.scope_nonce()!=original {
        return Err("BOSS秘境战前原始连接已变化".into());
    }
    check_preflight_role(codec, &packet, role, session.native_role_sequence())?;
    clock.server_time_for(session,purpose).map_err(|e| format!("战前核对服务器时间失败：{e}"))?;
    Ok(clock)
}

pub(super) struct BossrealmTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool,
    pub(crate) facts:Option<DailyBossrealmFacts>}
enum BossrealmFactProof{Native(crate::transport::bossrealm_native::NativeDailyBossrealmFacts),BeforeActor{step:Arc<crate::daily_complete::DailyStep>,
    original:crate::settings::bossrealm::Original,guard:crate::accounts::AccountGuard,account:String,channel:String,role:Role,reason:String,at:i64}}
pub(crate) struct DailyBossrealmFacts{proof:BossrealmFactProof}
impl DailyBossrealmFacts{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{match &self.proof{
        BossrealmFactProof::Native(facts)=>facts.require_step(step),
        BossrealmFactProof::BeforeActor{step:held,original,guard,account,channel,role,reason,at}=>{
            if !held.same(step)||step.key()!="bossrealm"||reason.is_empty(){return Err("Foreign original Bossrealm preflight failure".into());}
            step.original_for(guard,account,channel,role)?;step.read_original(step.nonce())?;original.original()?;if step.original_parameters()?!=original.options(){return Err("Original Bossrealm before-actor row differs".into());}crate::bossrealm::Options::replay(original.options(),Some(step.parameters()?))?;step.check_native_time(*at)
        },}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match &self.proof{BossrealmFactProof::Native(f)=>f.recheck_original(),BossrealmFactProof::BeforeActor{step,..}=>self.require_step(step)}}
    pub(crate) fn recorded_at(&self)->i64{match &self.proof{BossrealmFactProof::Native(f)=>f.recorded_at(),BossrealmFactProof::BeforeActor{at,..}=>*at}}
    pub(crate) fn pending(&self)->bool{match &self.proof{BossrealmFactProof::Native(f)=>f.pending(),BossrealmFactProof::BeforeActor{..}=>false}}
    pub(crate) fn outcome(&self)->crate::daily_complete::StepDisposition{match &self.proof{BossrealmFactProof::Native(f)=>f.outcome(),BossrealmFactProof::BeforeActor{..}=>crate::daily_complete::StepDisposition::ReadFailed}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn bossrealm_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=BossrealmTaskRun>+Send+'a>> {Box::pin(self.run_bossrealm_context(context,operation,execution,None))}
    #[inline(never)]
    pub(super) fn bossrealm_task_daily_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,step:Arc<crate::daily_complete::DailyStep>)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=BossrealmTaskRun>+Send+'a>> {Box::pin(self.run_bossrealm_context(context,operation,execution,Some(step)))}
    async fn run_bossrealm_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>)->BossrealmTaskRun {
        let mut result=ResultSummary{task:"bossrealm",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut pending=false;let mut dry=false;let mut facts=None;let mut fights=0;let mut claims=0;let mut before_actor=true;
        let mut opening_status=None;
        let work=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("BOSS秘境原始连接缺失")?;
            let original_nonce=daily.as_ref().map_or_else(||session.scope_nonce(),|step|step.nonce());
            let role=context.selected.as_ref().ok_or("BOSS秘境原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("BOSS秘境需要原始已保存账号")?;
            if let Some(step)=&daily{execution.bossrealm_daily_preflight(guard,&context.account,context.channel.id(),role,step)?;}else{execution.bossrealm_public_preflight(guard,&context.account,context.channel.id(),role)?;}
            let original=execution.bossrealm_original()?;let options=if let Some(step)=&daily {
                if !step.native_qualified()?||step.key()!="bossrealm"||step.original_parameters()?!=original.options(){return Err("Original Bossrealm DAILY settings row differs".into());}
                step.original_for(guard,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;
                crate::bossrealm::Options::replay(original.options(),Some(step.parameters()?))?
            }else{execution.bossrealm_options()?};dry=options.dry;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if options.writes(){let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if journal.bossrealm_start_blocked().map_err(|e|e.to_string())?{pending=true;return Err("同角色有待核实或仅记账的交易，BOSS秘境未查询、未挑战或重发".into());}}
            let clock=preflight_clock(session,original_nonce,role,&operation.cancel).await?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let constraints=Constraints::role_day();if let Some(step)=&daily{constraints.hold_complete_daily(step.clone())?;}
            let admission=self.bind_bossrealm(context,operation,execution,&scope,&clock,&constraints,daily.clone())?;
            before_actor=false;
            let mut report=match session.run_bossrealm(admission.clone(),&operation.cancel).await{Ok(report)=>report,Err(error)=>{
                if error.outcome==crate::transport::Outcome::NotSent{before_actor=true;}else{pending=true;}return Err(error.to_string());}};
            fights=report.fights;claims=report.claims;result.done=report.used as usize;pending=report.pending;facts=report.daily.take().map(|native|DailyBossrealmFacts{proof:BossrealmFactProof::Native(native)});
            opening_status=report.opening.as_ref().and_then(|v|v["status"].as_str()).map(str::to_owned);
            result.evidence.push(json!({"kind":"bossrealm-native-full-owner-v1","opening":report.opening,"fights":fights,"claims":claims,"attemptedCommands":report.attempted,"realm":report.realm,
                "before":report.initial,"after":report.last,"nativeFacts":report.facts,"pending":pending,"source":admission.evidence().ok(),"grantsReplay":false}));
            if let Some(reason)=report.stopped{return Err(reason);}if pending{return Err("BOSS秘境尝试待核实，未继续".into());}
            admission.current()?;self.active(operation)?;Ok::<(),String>(())
        }.await;
        if let(Some(step),Err(reason))=(&daily,&work){if before_actor&&!pending{
            // This constructor is private to the actual service before it hands anything to the native Actor.
            let original=execution.bossrealm_original();let guard=context.account_guard.as_ref();let role=context.selected.as_ref();
            if let(Ok(original),Some(guard),Some(role))=(original,guard,role){let at=step.started_at();let failed=DailyBossrealmFacts{proof:BossrealmFactProof::BeforeActor{step:step.clone(),original,guard:guard.clone(),account:context.account.to_string(),channel:context.channel.id().into(),role:role.clone(),reason:reason.clone(),at}};
                if failed.require_step(step).is_ok(){facts=Some(failed);}}
        }}
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);
        result.kind=if pending{Kind::Pending}else if work.is_err(){Kind::Failed}else if dry{Kind::Queried}else if result.done==0{Kind::Ready}else{Kind::Completed};
        result.detail=format!("BOSS秘境确认挑战{fights}次、领奖{claims}档");
        if fights==0&&claims==0{if let Some(status)=opening_status{result.detail.push_str(&format!("；{status}"));}}
        if let Err(reason)=work{result.detail.push_str(&format!("；{reason}"));}
        result.observations.push(Observation{label:"BOSS秘境".into(),state:if pending{ObservationState::Pending}else if incomplete{ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        BossrealmTaskRun{summary:result,halt:incomplete,incomplete,facts}
    }
}


#[cfg(all(test,windows))]
#[path="bossrealm_fixture.rs"]
mod fixture;
