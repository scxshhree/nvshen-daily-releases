//! Child of original DAILY ownership: private step state for the additive V8 plan.
use super::*;
#[path="runtime_daily_dispatch_v8.rs"]
pub(crate) mod dispatch_joint;
use crate::{daily_complete::{profile::Profile,StepDisposition},assets::SessionNonce,transport::{Observer,Session},run_scope::{NativeTime,NativeClockUse}};
use tokio_util::sync::CancellationToken;
use crate::daily_complete::profile::FINALIZER;
static ABSENT_ROW:Value=Value::Null;
pub(crate) struct StepStatus{disposition:StepDisposition,remaining:u32}
impl StepStatus{
    pub(crate) fn disposition(&self)->StepDisposition{self.disposition}
    pub(crate) fn remaining(&self)->u32{self.remaining}
}
pub(super) struct FullExecution{original:crate::settings::daily_complete::Original,lease:crate::settings::daily_complete::MutationSettingsLease}
impl FullExecution{
    pub(super) fn capture(plan:&Plan,execution:&ExecutionAdmission)->Result<Option<Self>>{
        if !plan.native_complete_v8()?{return Ok(None);}let original=execution.daily_complete_original()?;plan.complete_original_v8(&original)?;
        Self::bind(original).map(Some)
    }
    pub(super) fn manual(execution:&ExecutionAdmission)->Result<Self>{
        let original=execution.daily_complete_original()?;
        if original.source().is_none(){return Err("请先建立本机工作区，或导入旧版设置以保留原日常和交易记录".into());}
        if original.reward_journal_path()!=execution.reward_admission().journal_path{return Err("手动日常奖励凭据路径无效".into());}
        Self::bind(original)
    }
    fn bind(original:crate::settings::daily_complete::Original)->Result<Self>{
        let lease=original.mutation_lease()?;let value=Self{original,lease};value.current()?;Ok(value)
    }
    pub(super) fn settings(&self)->&crate::settings::daily_complete::Original{&self.original}
    pub(super) fn tasks(&self)->&Value{self.original.tasks()}
    pub(super) fn original(&self)->Result<()>{self.lease.current()?;self.original.original()}
    pub(super) fn current(&self)->Result<()>{self.original()?;self.original.current()?;self.lease.current()}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::care) struct ReportedStep{pub(in crate::care) key:String,pub(in crate::care) at:i64,pub(in crate::care) disposition:StepDisposition,pub(in crate::care) remaining:u32,pub(in crate::care) tail_may_continue:bool,pub(in crate::care) initial_read_failed:bool}
enum PrivateFacts{Four(Box<crate::daily_four::Facts>),Dispatch(Box<crate::login::service::dispatch_daily_v8::DailyDispatchFacts>),Hangji(Box<crate::login::service::dispatch_daily_v8::DailyHangjiFacts>),Bossrealm(Arc<crate::bossrealm::DailyBossrealmFacts>),Endless(Arc<crate::endless2::DailyEndlessFacts>),Heaven(Arc<crate::heaven::DailyHeavenFacts>),Element(Arc<crate::element::DailyElementFacts>),Pyramid(Arc<crate::pyramid_daily::DailyPyramidFacts>),Free(Box<crate::free_rewards::daily_complete::DailyFreeFacts>),Finalizer(Box<crate::free_rewards::daily_finalizer::DailyFinalizationFacts>),
    Arena(Box<crate::login::service::DailyArenaFactsV8>),Guildboss(Box<crate::login::service::DailyGuildbossFactsV8>),Recruit(Box<crate::login::service::DailyRecruitFactsV8>),
    Donation(Box<crate::donation::engine::daily_complete::DailyDonationFacts>),Progress(Box<crate::daily_complete::progress::DailyProgressFacts>),InitialFailure(Box<crate::daily_complete::progress::DailyReadFailureFacts>),Equipment(Box<crate::transport::equipment_daily_selected::daily_complete::DailyEquipmentFacts>),Battlepass(Mutex<Box<crate::login::service::DailyBattlepassNativeV8>>)}
impl PrivateFacts{fn recheck(&self)->Result<()>{match self{Self::Four(facts)=>facts.recheck_original(),Self::Dispatch(facts)=>facts.recheck_original(),Self::Hangji(facts)=>facts.recheck_original(),Self::Bossrealm(facts)=>facts.recheck_original(),Self::Endless(facts)=>facts.recheck_original(),Self::Heaven(facts)=>facts.recheck_original(),Self::Element(facts)=>facts.recheck_original(),Self::Pyramid(facts)=>facts.recheck_original(),Self::Free(facts)=>facts.recheck_original(),Self::Finalizer(facts)=>facts.recheck_original(),
    Self::Arena(facts)=>facts.recheck_original(),Self::Guildboss(facts)=>facts.recheck_original(),Self::Recruit(facts)=>facts.recheck_original(),Self::Donation(facts)=>facts.recheck_original(),Self::Progress(facts)=>facts.recheck_original(),Self::InitialFailure(facts)=>facts.recheck_original(),Self::Equipment(facts)=>facts.recheck_original(),Self::Battlepass(facts)=>facts.lock().map_err(|_|error())?.recheck_original()}}}
enum StateV8{Selected,Started{nonce:SessionNonce,id:uuid::Uuid},Reported{nonce:Option<SessionNonce>,id:Option<uuid::Uuid>,result:ReportedStep,proof:Option<Arc<PrivateFacts>>}}
pub(super) struct FullRole{profile:Profile,order:Vec<String>,qualified:BTreeSet<String>,states:Mutex<BTreeMap<String,StateV8>>,initial:Mutex<Option<Arc<crate::daily_complete::progress::InitialProgress>>>,initial_failed:std::sync::atomic::AtomicBool,dispatch_joint_bound:std::sync::atomic::AtomicBool,hangji_display:Mutex<Option<crate::free_rewards::ResultSummary>>}
impl FullRole{
    pub(super) fn capture(plan:&Plan,identity:&str)->Result<Option<Self>>{
        if !plan.native_complete_v8()?{return Ok(None);}let profile=plan.complete_profile_v8(identity)?;
        Ok(Some(Self::with_profile(profile,plan.daily_native_keys315(identity)?.into_iter().collect())))
    }
    pub(super) fn with_profile(profile:Profile,mut qualified:BTreeSet<String>)->Self{
        let order=profile.execution_order().map(str::to_owned).collect::<Vec<_>>();
        let states=order.iter().map(|key|(key.clone(),StateV8::Selected)).collect();qualified.insert(FINALIZER.into());
        Self{profile,order,qualified,states:Mutex::new(states),initial:Mutex::new(None),initial_failed:std::sync::atomic::AtomicBool::new(false),dispatch_joint_bound:std::sync::atomic::AtomicBool::new(false),hangji_display:Mutex::new(None)}
    }
    fn preceding<'a>(&self,key:&str,states:&'a BTreeMap<String,StateV8>)->Result<Vec<&'a ReportedStep>>{
        let through=self.order.iter().position(|step|step==key).ok_or_else(error)?;let mut prior=Vec::new();
        for old in &self.order[..through]{match states.get(old).ok_or_else(error)?{StateV8::Reported{result,..}=>prior.push(result),_=>return Err("原完整日常前一步尚未报告，未进入后续步骤".into())}}
        Ok(prior)
    }
    pub(super) fn reports(&self)->Result<Vec<ReportedStep>>{
        let states=self.states.lock().map_err(|_|error())?;let mut results=Vec::new();let mut proofs=Vec::new();for key in &self.order{match states.get(key).ok_or_else(error)?{
            StateV8::Reported{result,proof,..}=>{results.push(result.clone());if let Some(proof)=proof{proofs.push(proof.clone());}else if result.disposition!=StepDisposition::NotStarted{return Err(error());}},_=>return Err("完整日常尚有未报告或未知步骤，原预约保留".into()),
        }}drop(states);for proof in proofs{proof.recheck()?;}Ok(results)
    }
    pub(super) fn release_terminal_owners(&self)->Result<()>{let mut states=self.states.lock().map_err(|_|error())?;for state in states.values_mut(){if let StateV8::Reported{proof,..}=state{*proof=None;}}Ok(())}
    pub(super) fn order(&self)->&[String]{&self.order}
}
/// Only DailyRole190::begin_complete_step_v8 creates this object. It carries the
/// original owner; native modules retain their separate sealed send authority.
pub(crate) struct DailyStep{role:Arc<DailyRole190>,key:String,id:uuid::Uuid,nonce:SessionNonce,started:i64,qualified:bool,
    account_source:crate::settings::account_source::Custody,legacy:crate::legacy_admission::daily_complete::DailyGuard,
    account_lease:crate::login::lease::dispatch_read_life::LeaseWitness,role_lease:crate::login::lease::dispatch_read_life::LeaseWitness,
    cancel:CancellationToken,observer:Observer,_native:NativeTime}
impl DailyStep{
    pub(crate) fn same(&self,other:&Self)->bool{std::ptr::eq(self,other)}
    pub(crate) fn same_role_step(&self,other:&Self)->bool{self.role.same(&other.role)}
    pub(crate) fn native_qualified(&self)->Result<bool>{self.read_original(self.nonce)?;Ok(self.qualified)}
    pub(crate) async fn prepare_read_observation(self:&Arc<Self>,session:&Session,cancel:&CancellationToken)->Result<crate::run_scope::SendGuard>{
        self.read_current(session.scope_nonce())?;let scope=crate::run_scope::RunScope::from_native(session,&self.role.role,self.started,&self._native)?;
        let constraints=crate::run_scope::Constraints::role_day();constraints.hold_complete_daily(self.clone())?;
        let guard=scope.prepare(session,&constraints,cancel).await.map_err(|e|e.to_string())?;
        self.read_current(session.scope_nonce())?;Ok(guard)
    }
    pub(crate) fn account_read_permit(&self)->Result<crate::accounts::SendPermit>{self.read_current(self.nonce)?;self.role.guard.send_permit().map_err(|e|e.to_string())}
    pub(crate) async fn initial_progress(self:&Arc<Self>,session:&Session,cancel:&CancellationToken)->Result<crate::daily_complete::progress::InitialRead>{
        self.read_current(session.scope_nonce())?;let full=self.role.full.as_ref().ok_or_else(error)?;
        let prior=full.initial.lock().map_err(|_|error())?.clone();
        if let Some(initial)=prior{initial.require_step(self)?;return Ok(crate::daily_complete::progress::InitialRead::Observed(initial));}
        let initial=crate::daily_complete::progress::InitialProgress::capture(self.clone(),session,cancel).await?;
        if let crate::daily_complete::progress::InitialRead::Observed(observed)=&initial{
            let mut slot=full.initial.lock().map_err(|_|error())?;if slot.is_some(){return Err("Original DAILY initial snapshot was already captured".into());}*slot=Some(observed.clone());
        }Ok(initial)
    }
    pub(crate) fn require_role_owner(&self,owner:&DailyRole190)->Result<()>{if !self.role.same(owner){return Err("Foreign complete DAILY role owner".into());}self.read_original(self.nonce)}
    pub(crate) fn require_execution_origin(&self,execution:&ExecutionAdmission)->Result<()>{self.read_original(self.nonce)?;self.role.inner.execution.daily_complete_same_origin(execution)}
    pub(crate) fn is_manual(&self)->bool{matches!(&self.role.inner.source,Source190::Manual(_))}
    pub(crate) fn key(&self)->&str{&self.key}
    pub(crate) fn identity(&self)->&str{&self.role.identity}
    pub(crate) fn rid(&self)->u32{self.role.role.rid}
    pub(crate) fn server(&self)->&str{&self.role.role.server_id}
    pub(crate) fn role_name(&self)->&str{&self.role.role.name}
    pub(crate) fn nonce(&self)->SessionNonce{self.nonce}
    pub(crate) fn started_at(&self)->i64{self.started}
    pub(crate) fn day(&self)->Result<i64>{crate::spending::server_day(self.started).map_err(|e|e.to_string())}
    pub(crate) fn original_for(&self,guard:&AccountGuard,account:&str,channel:&str,role:&Role)->Result<()>{
        if !self.role.guard.same(guard)||self.role.account!=account||self.role.channel!=channel||self.rid()!=role.rid||self.server()!=role.server_id||self.role.role.name!=role.name{return Err("Foreign complete DAILY step role".into());}
        self.role.original()?;self.account_source.check_result_custody()?;guard.require_original(account,channel,role).map_err(|e|e.to_string())
    }
    pub(crate) fn read_original(&self,nonce:SessionNonce)->Result<()>{
        self.role.original()?;if nonce!=self.nonce{return Err(error());}self.account_source.check_result_custody()?;self.legacy.original(self.identity())?;
        let full=self.role.full.as_ref().ok_or_else(error)?;let states=full.states.lock().map_err(|_|error())?;
        match states.get(&self.key).ok_or_else(error)?{
            StateV8::Started{nonce,id}if *nonce==self.nonce&&*id==self.id=>Ok(()),
            StateV8::Reported{nonce:Some(nonce),id:Some(id),..}if *nonce==self.nonce&&*id==self.id=>Ok(()),
            _=>Err("完整日常步骤已被消耗或不属于原Session".into()),
        }
    }
    pub(crate) fn read_current(&self,nonce:SessionNonce)->Result<()>{
        if nonce!=self.nonce{return Err(error());}
        if self.cancel.is_cancelled()||!self.observer.is_connected(){return Err("完整日常步骤已取消或断开".into());}
        self.role.inner.current()?;self.role.original_selection()?;
        // The selected source checks the original revision and the file identity.
        self.account_source.check_current()?;self.legacy.current(self.identity())?;self.account_lease.recheck()?;self.role_lease.recheck()?;
        let full=self.role.full.as_ref().ok_or_else(error)?;let states=full.states.lock().map_err(|_|error())?;
        if !matches!(states.get(&self.key),Some(StateV8::Started{nonce:original,id})if *original==nonce&&*id==self.id){return Err("完整日常步骤已报告，不能再发包".into());}Ok(())
    }
    pub(crate) fn tower_economic_current(&self, identity: &str, role: &Role) -> Result<()> {
        if self.key() != "tower" || !self.qualified || self.identity() != identity {
            return Err("Foreign complete DAILY Tower mutation".into());
        }
        self.check_actor_role(self.nonce, role.rid, &role.server_id, &role.name, false)?;
        self.legacy.check_tower_economic(identity)
    }
    pub(crate) fn check_native_time(&self,server_now:i64)->Result<()>{self.role.check_native_time190(server_now)?;if server_now<self.started{return Err(error());}Ok(())}
    pub(crate) fn account_send_permit(&self)->Result<crate::accounts::SendPermit>{self.read_current(self.nonce)?;if !self.qualified{return Err("Unqualified DAILY observation grants no sender".into());}self.role.guard.send_permit().map_err(|e|e.to_string())}
    pub(crate) fn check_actor_role(&self,nonce:SessionNonce,rid:u32,server:&str,name:&str,result_only:bool)->Result<()>{
        if self.rid()!=rid||self.server()!=server||self.role.role.name!=name{return Err("Foreign DAILY native role frame".into());}
        if result_only{self.read_original(nonce)}else{self.read_current(nonce)}
    }
    pub(crate) fn parameters(&self)->Result<&Value>{
        let profile=&self.role.full.as_ref().ok_or_else(error)?.profile;
        if self.key==FINALIZER{return Err("收尾使用独立原生参数与canonical journal".into());}profile.step_parameters(&self.key)
    }
    pub(crate) fn original_parameters(&self)->Result<&Value>{
        let profile=&self.role.full.as_ref().ok_or_else(error)?.profile;
        let key=if self.key==FINALIZER{"actchain"}else{self.key.as_str()};Ok(profile.original().get(key).unwrap_or(&ABSENT_ROW))
    }
    // Receiver adapters in the original owning module call this only after
    // accepting a concrete private native fact, never a DTO or arbitrary JSON.
    fn accept_verified(&self,at:i64,disposition:StepDisposition,remaining:u32,tail_may_continue:bool,proof:PrivateFacts)->Result<()>{
        self.read_original(self.nonce)?;self.check_native_time(at)?;
        let full=self.role.full.as_ref().ok_or_else(error)?;let mut states=full.states.lock().map_err(|_|error())?;
        if !matches!(states.get(&self.key),Some(StateV8::Started{nonce,id})if *nonce==self.nonce&&*id==self.id){return Err("完整日常事实已报告或从未开始".into());}
        states.insert(self.key.clone(),StateV8::Reported{nonce:Some(self.nonce),id:Some(self.id),result:ReportedStep{key:self.key.clone(),at,disposition,remaining,tail_may_continue,initial_read_failed:false},proof:Some(Arc::new(proof))});Ok(())
    }
    pub(crate) fn report_endless2(&self,facts:Arc<crate::endless2::DailyEndlessFacts>)->Result<()>{
        facts.require_step(self)?;let outcome=facts.outcome();
        let complete=!facts.pending()&&matches!(outcome,StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction);
        self.accept_verified(facts.recorded_at(),outcome,u32::from(!complete),complete,PrivateFacts::Endless(facts))
    }
    pub(crate) fn report_heaven(&self,facts:Arc<crate::heaven::DailyHeavenFacts>)->Result<()>{
        facts.require_step(self)?;let outcome=facts.outcome();
        let complete=!facts.pending()&&matches!(outcome,StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction);
        self.accept_verified(facts.recorded_at(),outcome,u32::from(!complete),complete,PrivateFacts::Heaven(facts))
    }
    pub(crate) fn report_element(&self,facts:Arc<crate::element::DailyElementFacts>)->Result<()>{
        facts.require_step(self)?;let outcome=facts.outcome();
        let complete=!facts.pending()&&matches!(outcome,StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction);
        self.accept_verified(facts.recorded_at(),outcome,u32::from(!complete),complete,PrivateFacts::Element(facts))
    }
    pub(crate) fn report_pyramid(&self,facts:Arc<crate::pyramid_daily::DailyPyramidFacts>)->Result<()>{
        facts.require_step(self)?;let outcome=facts.outcome();
        let complete=!facts.pending()&&matches!(outcome,StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction);
        self.accept_verified(facts.recorded_at(),outcome,u32::from(!complete),complete,PrivateFacts::Pyramid(facts))
    }
    pub(crate) fn report_bossrealm(&self,facts:Arc<crate::bossrealm::DailyBossrealmFacts>)->Result<()>{facts.require_step(self)?;let outcome=facts.outcome();let complete=!facts.pending()&&matches!(outcome,StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction);self.accept_verified(facts.recorded_at(),outcome,u32::from(!complete),complete,PrivateFacts::Bossrealm(facts))}
    pub(crate) fn report_dispatch_v8(&self,facts:crate::login::service::dispatch_daily_v8::DailyDispatchFacts)->Result<()>{
        facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Dispatch(Box::new(facts)))
    }
    pub(crate) fn report_hangji_v8(&self,facts:crate::login::service::dispatch_daily_v8::DailyHangjiFacts,display:crate::free_rewards::ResultSummary)->Result<()>{
        facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Hangji(Box::new(facts)))?;
        let full=self.role.full.as_ref().ok_or_else(error)?;let mut slot=full.hangji_display.lock().map_err(|_|error())?;if slot.is_some(){return Err(error());}*slot=Some(display);Ok(())
    }
    pub(crate) fn report_free(&self,facts:crate::free_rewards::daily_complete::DailyFreeFacts)->Result<()>{
        facts.require_step(self)?;let outcome=facts.disposition();let can_continue=facts.tail_may_continue();
        self.accept_verified(facts.recorded_at(),outcome,facts.remaining(),can_continue,PrivateFacts::Free(Box::new(facts)))
    }
    pub(crate) fn report_finalizer(&self,facts:crate::free_rewards::daily_finalizer::DailyFinalizationFacts)->Result<()>{
        if self.key!=FINALIZER{return Err(error());}facts.require_step(self)?;
        self.accept_verified(facts.recorded_at(),facts.disposition(),facts.remaining(),facts.tail_allowed(),PrivateFacts::Finalizer(Box::new(facts)))
    }
    pub(crate) fn report_arena_v8(&self,facts:crate::login::service::DailyArenaFactsV8)->Result<()>{
        facts.require_step(self)?;facts.report_original_owner(&self.role)?;
        self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Arena(Box::new(facts)))
    }
    pub(crate) fn report_guildboss_v8(&self,facts:crate::login::service::DailyGuildbossFactsV8)->Result<()>{
        facts.require_step(self)?;facts.report_original_owner(&self.role)?;
        self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Guildboss(Box::new(facts)))
    }
    pub(crate) fn report_recruit_v8(&self,facts:crate::login::service::DailyRecruitFactsV8)->Result<()>{
        facts.require_step(self)?;facts.report_original_owner(&self.role)?;
        self.accept_verified(facts.recorded_at()?,facts.outcome(),facts.remaining(),true,PrivateFacts::Recruit(Box::new(facts)))
    }
    pub(crate) fn report_donation_v8(&self,facts:crate::donation::engine::daily_complete::DailyDonationFacts)->Result<()>{
        facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Donation(Box::new(facts)))
    }
    pub(crate) fn report_progress_v8(&self,facts:crate::daily_complete::progress::DailyProgressFacts)->Result<()>{
        facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Progress(Box::new(facts)))
    }
    pub(crate) fn report_initial_failure_v8(&self,facts:crate::daily_complete::progress::DailyReadFailureFacts)->Result<()>{
        facts.require_step(self)?;let full=self.role.full.as_ref().ok_or_else(error)?;
        if full.initial.lock().map_err(|_|error())?.is_some(){return Err("Initial DAILY failure cannot overwrite an observed snapshot".into());}
        self.accept_verified(facts.recorded_at(),StepDisposition::ReadFailed,0,false,PrivateFacts::InitialFailure(Box::new(facts)))?;
        let mut states=full.states.lock().map_err(|_|error())?;match states.get_mut(&self.key){Some(StateV8::Reported{result,..})=>result.initial_read_failed=true,_=>return Err(error())}drop(states);
        full.initial_failed.store(true,std::sync::atomic::Ordering::SeqCst);Ok(())
    }
    pub(crate) fn report_equipment_v8(&self,facts:crate::transport::equipment_daily_selected::daily_complete::DailyEquipmentFacts)->Result<()>{
        facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),true,PrivateFacts::Equipment(Box::new(facts)))
    }
    pub(crate) fn report_battlepass_v8(&self,facts:crate::login::service::DailyBattlepassNativeV8)->Result<()>{
        facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),facts.tail_may_continue(),PrivateFacts::Battlepass(Mutex::new(Box::new(facts))))
    }
}
impl DailyRole190{
    pub(crate) fn require_complete_native_v8(&self,key:&str,nonce:SessionNonce,result_only:bool)->Result<()>{
        let Some(full)=&self.full else{return Ok(());};let states=full.states.lock().map_err(|_|error())?;
        match states.get(key).ok_or_else(error)?{
            StateV8::Started{nonce:held,..}if *held==nonce=>Ok(()),
            StateV8::Reported{nonce:Some(held),..}if result_only&&*held==nonce=>Ok(()),
            _=>Err("Original V8 native step was not started or has already reported".into()),
        }
    }
    pub(crate) fn complete_guildboss_options_v8(&self,execution:&ExecutionAdmission)->Result<Option<crate::guildboss::Options>>{
        self.original()?;let Some(full)=&self.full else{return Ok(None);};
        self.inner.execution.daily_complete_same_origin(execution)?;
        let original=execution.guildboss_original()?;
        let derived=crate::guildboss::Options::complete_daily(original.options())?;
        let mut planned=crate::guildboss::Options::parse(full.profile.step_parameters("guildboss")?)?;
        if original.is_local_workspace() {planned.buy_limit=derived.buy_limit;}
        if planned!=derived{return Err("Original V8 guildboss derivation differs from saved task rows".into());}Ok(Some(derived))
    }
    pub(crate) fn native_complete_v8(&self)->Result<bool>{
        self.original()?;
        match &self.inner.source{Source190::Caretaker(run)=>run.plan.native_complete_v8(),Source190::Manual(_)=>Ok(true)}
    }
    pub(crate) fn manual_recruit_options(&self)->Result<Option<crate::recruit_domain::RecruitOptions>>{
        if !matches!(&self.inner.source,Source190::Manual(_)){return Ok(None);}
        self.original()?;
        let step=self.full.as_ref().ok_or_else(error)?.profile.step_parameters("recruit")?;
        crate::recruit_domain::RecruitOptions::parse(Some(step)).map(Some).map_err(|error|error.to_string())
    }
    pub(crate) fn manual_exclusions(&self)->Result<impl Iterator<Item=(&str,Option<&str>)>+'_>{
        if !matches!(&self.inner.source,Source190::Manual(_)){return Err(error());}
        self.original()?;
        let profile=&self.full.as_ref().ok_or_else(error)?.profile;
        Ok(profile.exclusions().iter().map(move |key|
            (key.as_str(),profile.historical_exclusions().get(key).map(String::as_str))))
    }
    pub(crate) fn close_manual(&self)->Result<()>{
        if !matches!(&self.inner.source,Source190::Manual(_)){return Err(error());}
        let full=self.full.as_ref().ok_or_else(error)?;
        // Proofs retain their originating Step. Break that ownership cycle
        // even on an incomplete run; durable pending receipts stay untouched.
        let result=self.finish_unstarted315().and_then(|()|full.reports().map(|_|()));
        full.release_terminal_owners()?;
        Ok(result?)
    }
    /// Read-only status after a concrete private fact has been accepted. This
    /// does not accept caller supplied state and cannot authorize any sender.
    pub(crate) fn take_reported_joint_hangji_display_v8(&self)->Result<Option<crate::free_rewards::ResultSummary>>{
        self.original()?;let full=self.full.as_ref().ok_or_else(error)?;let states=full.states.lock().map_err(|_|error())?;
        if !matches!(states.get("hangji"),Some(StateV8::Reported{proof:Some(proof),..})if matches!(proof.as_ref(),PrivateFacts::Hangji(_))){return Ok(None);}drop(states);
        full.hangji_display.lock().map_err(|_|error()).map(|mut value|value.take())
    }
    #[cfg(all(test,windows))]
    pub(crate) fn reported_native_time_for_test_v8(&self,key:&str)->Result<Option<i64>>{
        self.original()?;let full=self.full.as_ref().ok_or_else(error)?;let states=full.states.lock().map_err(|_|error())?;
        Ok(match states.get(key){Some(StateV8::Reported{result,proof:Some(_),..})=>Some(result.at),_=>None})
    }
    #[cfg(all(test,windows))]
    pub(crate) fn recheck_reported_complete_prefix_v8(&self)->Result<()>{
        self.original()?;let full=self.full.as_ref().ok_or_else(error)?;let states=full.states.lock().map_err(|_|error())?;
        let proofs=states.values().filter_map(|state|match state{StateV8::Reported{proof:Some(proof),..}=>Some(proof.clone()),_=>None}).collect::<Vec<_>>();drop(states);
        for proof in proofs{proof.recheck()?;}Ok(())
    }
    pub(crate) fn complete_step_reported_v8(&self,key:&str)->Result<Option<StepStatus>>{
        self.original()?;let full=self.full.as_ref().ok_or_else(error)?;
        let states=full.states.lock().map_err(|_|error())?;
        match states.get(key).ok_or_else(error)?{StateV8::Reported{result,..}=>Ok(Some(StepStatus{disposition:result.disposition,remaining:result.remaining})),_=>Ok(None)}
    }
    pub(crate) fn complete_step_entered_v8(&self, key: &str) -> Result<bool> {
        let full = self.full.as_ref().ok_or_else(error)?;
        let states = full.states.lock().map_err(|_| error())?;
        Ok(!matches!(states.get(key).ok_or_else(error)?, StateV8::Selected))
    }
    pub(crate) fn complete_step_may_begin_v8(&self,key:&str)->Result<bool>{
        self.original()?;let full=self.full.as_ref().ok_or_else(error)?;
        let states=full.states.lock().map_err(|_|error())?;let prior=full.preceding(key,&states)?;
        if full.initial_failed.load(std::sync::atomic::Ordering::SeqCst){return Ok(false);}
        if !matches!(states.get(key),Some(StateV8::Selected)){return Ok(false);}
        if key==FINALIZER&&full.profile.finalization_blocked(){return Ok(false);}
        if full.profile.tail().iter().any(|tail|tail==key){
            let finalizer=prior.iter().find(|row|row.key==FINALIZER).ok_or_else(error)?;
            if !finalizer.tail_may_continue||prior.iter().filter(|row|full.profile.tail().iter().any(|tail|tail==&row.key)).any(|row|!row.tail_may_continue){return Ok(false);}
        }Ok(true)
    }
    pub(crate) fn complete_keys_v8(&self)->Result<&[String]>{self.original()?;Ok(self.full.as_ref().ok_or_else(error)?.order())}
    pub(crate) fn complete_step_qualified_v8(&self,key:&str)->Result<bool>{self.original()?;Ok(self.full.as_ref().ok_or_else(error)?.qualified.contains(key))}
    pub(crate) fn begin_complete_step_v8(self:&Arc<Self>,key:&str,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role,session:&Session,clock:&NativeTime,cancel:&CancellationToken,
        account_lease:crate::login::lease::dispatch_read_life::LeaseWitness,role_lease:crate::login::lease::dispatch_read_life::LeaseWitness)->Result<Arc<DailyStep>>{
        self.original_for(execution,guard,account,channel,role)?;self.inner.current()?;
        if cancel.is_cancelled()||!session.is_connected(){return Err(error());}
        let nonce=session.scope_nonce();
        if matches!(&self.inner.source,Source190::Manual(run) if run.nonce!=nonce){return Err("手动日常原连接已变化".into());}
        let at=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;self.check_native_time190(at)?;
        let full=self.full.as_ref().ok_or_else(error)?;let qualified=full.qualified.contains(key);
        if key==FINALIZER&&full.profile.finalization_blocked(){return Err("原日常收尾待核实标记保留，未重发".into());}
        let source=guard.recruit_source_custody(account,channel,role).map_err(|e|e.to_string())?;
        let original=execution.daily_complete_original()?;let legacy=crate::legacy_admission::daily_complete::DailyGuard::capture(&original,&self.identity,key)?;account_lease.recheck()?;role_lease.recheck()?;
        let mut states=full.states.lock().map_err(|_|error())?;let prior=full.preceding(key,&states)?;
        if full.profile.tail().iter().any(|tail|tail==key){
            let finalizer=prior.iter().find(|row|row.key==FINALIZER).ok_or_else(error)?;
            if !finalizer.tail_may_continue||prior.iter().filter(|row|full.profile.tail().iter().any(|tail|tail==&row.key)).any(|row|!row.tail_may_continue){return Err("原收尾或前项尾链未确认，未继续".into());}
        }
        if !matches!(states.get(key),Some(StateV8::Selected)){return Err("完整日常步骤已开始或已报告".into());}
        let id=uuid::Uuid::new_v4();states.insert(key.into(),StateV8::Started{nonce,id});drop(states);
        let step=Arc::new(DailyStep{role:self.clone(),key:key.into(),id,nonce,started:at,qualified,account_source:source,legacy,account_lease,role_lease,cancel:cancel.clone(),observer:session.observer(),_native:clock.clone()});step.read_current(nonce)?;Ok(step)
    }
    pub(crate) fn complete_step_not_started_v8(&self,key:&str)->Result<()>{
        self.original()?;let full=self.full.as_ref().ok_or_else(error)?;let mut states=full.states.lock().map_err(|_|error())?;full.preceding(key,&states)?;
        if !matches!(states.get(key),Some(StateV8::Selected)){return Err("已进入的完整日常步骤不能改成未开始".into());}
        states.insert(key.into(),StateV8::Reported{nonce:None,id:None,result:ReportedStep{key:key.into(),at:self.inner.captured_at(),disposition:StepDisposition::NotStarted,remaining:0,tail_may_continue:false,initial_read_failed:false},proof:None});Ok(())
    }
    pub(super) fn finish_unstarted_complete_v8(&self)->Result<()>{
        let Some(full)=&self.full else{return Ok(());};self.original()?;let mut states=full.states.lock().map_err(|_|error())?;
        if states.values().any(|state|matches!(state,StateV8::Started{..})){return Err("完整日常步骤结果未知，原预约保留".into());}
        for key in &full.order{if matches!(states.get(key),Some(StateV8::Selected)){states.insert(key.clone(),StateV8::Reported{nonce:None,id:None,result:ReportedStep{key:key.clone(),at:self.inner.captured_at(),disposition:StepDisposition::NotStarted,remaining:0,tail_may_continue:false,initial_read_failed:false},proof:None});}}Ok(())
    }
}
impl DailyStep{pub(crate) fn report_four(&self,facts:crate::daily_four::Facts)->Result<()>{facts.require_step(self)?;self.accept_verified(facts.recorded_at(),facts.outcome(),facts.remaining(),facts.tail_may_continue(),PrivateFacts::Four(Box::new(facts)))}}
