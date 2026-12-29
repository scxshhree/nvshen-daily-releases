//! One saved-account/Operation composite and its consumable native stages.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,codec::Codec,economic_callers::ExecutionAdmission,
    festivalclaim::{Catalog,Options,Stage},login::lease::dispatch_read_life::LeaseWitness,
    settings::{account_source::Custody,festivalclaim::Original},transport::{Packet,Session}};
use std::sync::{Arc,Weak,Mutex};
use serde_json::Value;
#[path="festivalclaim_trace.rs"]
mod native_trace;
struct Held{
    claim_preview:Option<super::activity_claim_preview::Selection>,
    entry:Option<super::activity_entries_binding::Binding>,
    group:Option<super::cycle_groups_binding::Binding>,original:Original,options:Options,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,cancel:CancellationToken,
    observer:crate::transport::Observer,account_lease:LeaseWitness,role_lease:LeaseWitness,
    settings_lease:Option<crate::settings::festivalclaim::MutationSettingsLease>,aliases:crate::accounts::RewardRoleAliases,
    stages:Mutex<(u8,Vec<Weak<StageHeld>>,Vec<crate::pass_receipt_model::composite::PhaseSelection>)>,generic:Mutex<std::collections::BTreeMap<u32,Vec<u32>>>,holiday:Mutex<Vec<crate::pyramid::Frame>>,
}
#[derive(Clone)]pub(crate) struct FestivalclaimAdmission(Arc<Held>);
struct StageHeld{admission:FestivalclaimAdmission,ordinal:usize,stage:Stage,catalog:Option<Packet>,overview:Option<Packet>,reported:AtomicBool,owner:Mutex<Option<Weak<crate::receipts::festivalclaim::CompositeWriteOwner>>>,expiry:Option<u32>,idle:Mutex<Option<Arc<crate::legacy_idle::Guard>>>,clock:Mutex<Option<CompositeClock>>,epoch:AtomicU64,legacy:Mutex<Vec<(String,Arc<crate::legacy_admission::FestivalGuard>)>>,trace:Mutex<Option<NativeTrace>>,collection_identity:Arc<()>}
struct NativeTrace{floor:u64,cursor:u64,bytes:usize,packets:Vec<Packet>,windows:Vec<crate::transport::festivalclaim_read::CompletedReadWindow>}
macro_rules! stage_clock_observed {
    ($point:literal,$rid:expr,$result:expr) => {{
        let result=$result;
        #[cfg(all(test,windows))]
        if let Err(error)=&result{eprintln!("[festivalclaim-clock-branch] point={} rid={} error={:?}",$point,$rid,error);}
        result
    }};
}
struct CompositeClock{scope:crate::run_scope::RunScope,sample:crate::run_scope::NativeTime,constraints:crate::run_scope::Constraints,started:i64,at:tokio::time::Instant,day:i64}
#[derive(Clone)]pub(crate) struct StageScope(Arc<StageHeld>);
fn original_for_selection(
    execution:&ExecutionAdmission,
    group:Option<&super::cycle_groups_binding::Binding>,
    entry:Option<&super::activity_entries_binding::Binding>,
)->Result<Original,String>{
    if entry.is_some(){return execution.activity_entry_original();}
    if let Some(group)=group{
        if !group.original.base().is_local_workspace(){return execution.festivalclaim_original();}
        let owner=execution.cycle_groups_original()?;
        if !owner.base().same(group.original.base()){return Err("本机周期活动属于不同的工作区快照".into());}
        return Ok(owner.base().clone());
    }
    execution.festivalclaim_aggregate_original()
}
impl FestivalclaimAdmission{
    pub(super) fn skip_phase(&self,phase:u8)->Result<(),String>{
        self.current()?;let disabled=match phase{0=>!self.options().festival,1=>!self.options().holiday,2=>!self.options().hook,_=>false};
        let mut held=self.0.stages.lock().map_err(|_|"活动步骤状态不可用")?;
        if !disabled||phase!=held.0||held.1.iter().any(|stage|stage.upgrade().is_none_or(|stage|!stage.reported.load(Ordering::SeqCst))){return Err("原活动阶段不允许零查询跳过".into());}held.2.push(crate::pass_receipt_model::composite::PhaseSelection::skipped(phase));held.0+=1;Ok(())
    }
    pub(crate) fn options(&self)->&Options{&self.0.options}
    pub(crate) fn nonce(&self)->SessionNonce{self.0.nonce}
    pub(crate) fn role(&self)->&Role{&self.0.role}
    pub(crate) fn identity(&self)->Result<String,String>{crate::spending::identity(&self.0.account_name,&self.0.channel,self.role().rid,&self.role().server_id).map_err(|error|error.to_string())}
    pub(crate) fn source(&self)->Option<&std::path::Path>{self.0.original.source()}
    pub(crate) fn workspace_source(&self)->Option<Original>{
        self.0.original.is_local_workspace().then(||self.0.original.clone())
    }
    pub(crate) fn aliases(&self)->&crate::accounts::RewardRoleAliases{&self.0.aliases}
    pub(crate) fn original(&self)->Result<(),String>{
        self.0.original.original()?;if let Some(lease)=&self.0.settings_lease{lease.current()?;}
        self.0.custody.check_result_custody()?;self.0.aliases.original()?;self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|error|error.to_string())
    }
    pub(crate) fn current(&self)->Result<(),String>{
        self.original()?;if let Some(entry)=&self.0.entry{entry.current()?;}
        if let Some(group)=&self.0.group{group.current_for_stage(&self.0.original)?;}else{self.0.original.current()?;}
        self.0.custody.check_current()?;self.0.aliases.current()?;self.0.account.recheck().map_err(|error|error.to_string())?;
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()?;super::super::legacy_process::ensure_absent()?;
        if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)){return Err("原活動總領獎调用已结束".into());}
        self.0.custody.check_current()?;self.0.original.current()
    }
    pub(super) fn select_stages(&self,phase:u8,catalog:Option<Packet>,overview:Option<Packet>,clock:&crate::run_scope::NativeTime,session:&Session)->Result<Vec<StageScope>,String>{
        self.current()?;let at=u32::try_from(clock.scheduler_sample(session).map_err(|error|error.to_string())?.0).map_err(|_|"活动原服务时间无效")?;
        let mut held=self.0.stages.lock().map_err(|_|"活动步骤状态不可用")?;
        if phase!=held.0||phase>2||held.1.iter().any(|stage|stage.upgrade().is_none_or(|stage|!stage.reported.load(Ordering::SeqCst))){return Err("活动总领奖原前阶段未结清或目录重复选择".into());}
        let codec=Codec::bundled().map_err(|error|error.to_string())?;
        let parsed=if let Some(packet)=&catalog{if packet.command!=16601{return Err("原活动目录协议不符".into());}
            Some(Catalog::parse(crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?)?)}else{None};
        let data=if let Some(packet)=&overview{if packet.command!=16602{return Err("原活动概览协议不符".into());}
            Some(crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?)}else{None};
        if let Some(preview)=&self.0.claim_preview {
            preview.check_epoch(session.activity_epoch())?;
            preview.check_catalog(parsed.as_ref().ok_or("活动领奖缺少原生目录")?,at)?;
        }
        let stages=crate::festivalclaim::Rules::bundled()?.stages(&self.options().phase(phase)?,parsed.as_ref(),data)?;
        let selected=crate::pass_receipt_model::composite::PhaseSelection::capture(phase,at,catalog.as_ref(),overview.as_ref())?;
        let offset=held.1.len();let mut values=Vec::new();for(index,stage)in stages.into_iter().enumerate(){
            let mut expiry=stage.event.as_ref().filter(|event|event.remain>0).map(|event|at.checked_add(event.remain).ok_or("活动原截止时间溢出")).transpose()?;
            if let Some(group)=&self.0.group{if let Some(end)=group.scope.expiry()?{expiry=Some(expiry.map_or(end,|old|old.min(end)));}}
            if let (Some(preview),Some(event))=(&self.0.claim_preview,&stage.event) {
                if let Some(end)=preview.expiry(event.bid){expiry=Some(expiry.map_or(end,|old|old.min(end)));}
            }
            values.push(Arc::new(StageHeld{admission:self.clone(),ordinal:offset+index,stage,catalog:catalog.clone(),overview:overview.clone(),reported:AtomicBool::new(false),owner:Mutex::new(None),expiry,idle:Mutex::new(None),clock:Mutex::new(None),epoch:AtomicU64::new(0),legacy:Mutex::new(Vec::new()),trace:Mutex::new(None),collection_identity:Arc::new(())}));
        }
        let result=values.iter().cloned().map(StageScope).collect();held.1.extend(values.iter().map(Arc::downgrade));held.2.push(selected);held.0+=1;Ok(result)
    }
}
impl StageScope{
    pub(crate) fn require_execution(&self,execution:&ExecutionAdmission)->Result<(),String>{
        self.current_owner()?;
        let held=&self.admission().0;
        let expected=original_for_selection(execution,held.group.as_ref(),held.entry.as_ref())?;
        if !expected.same(&held.original){return Err("外来活动总领奖原始执行来源".into());}Ok(())
    }
    pub(crate) fn recheck_catalog(&self,catalog:&Catalog)->Result<(),String>{
        self.current_owner()?;let Some(original)=self.0.catalog.as_ref()else{return if self.stage().event.is_none(){Ok(())}else{Err("原活动目录缺失".into())};};
        let codec=Codec::bundled().map_err(|error|error.to_string())?;
        let data=crate::economic_resources::complete_native_packet(codec,original).map_err(|error|error.to_string())?;Catalog::parse(data)?.recheck(catalog)
    }
    #[cfg(all(test,windows))]
    pub(crate) fn cancel_for_test(&self){self.admission().0.cancel.cancel();}
    pub(super) fn hold_legacy(&self,guards:Vec<(String,Arc<crate::legacy_admission::FestivalGuard>)>)->Result<(),String>{
        self.current_owner()?;if self.admission().options().dry||guards.is_empty(){return Err("原活动旧执行围栏缺失".into());}
        let identities=guards.iter().map(|(identity,_)|identity.clone()).collect::<std::collections::BTreeSet<_>>();
        if &identities!=self.admission().aliases().identities()?||identities.len()!=guards.len(){return Err("原活动同角色旧围栏范围不符".into());}
        for(identity,guard)in &guards{self.check_legacy_tasks(guard,identity)?;}
        let mut held=self.0.legacy.lock().map_err(|_|"原活动旧围栏不可用")?;if !held.is_empty(){return Err("原活动旧围栏已持有".into());}*held=guards;Ok(())
    }
    pub(crate) fn legacy_task(&self)->&'static str{if self.stage().event.is_some()&&self.stage().route!=crate::festivalclaim::Route::Festival{"festivalclaim"}else{self.canonical_task()}}
    fn check_legacy_tasks(&self,guard:&crate::legacy_admission::FestivalGuard,identity:&str)->Result<(),String>{
        let legacy=self.legacy_task();
        let canonical=self.canonical_task();
        guard.check_task(identity,legacy)?;
        if canonical!=legacy{guard.check_task(identity,canonical)?;}
        Ok(())
    }
    pub(crate) fn catalog_epoch(&self)->Result<Option<u64>,String>{
        self.original()?;if self.0.clock.lock().map_err(|_|"原活动时钟不可用")?.is_none(){return Err("原活动时钟尚未激活".into());}
        Ok((self.stage().route!=crate::festivalclaim::Route::Idle).then_some(self.0.epoch.load(Ordering::SeqCst)))
    }
    pub(super) fn activate_clock(&self,clock:&crate::run_scope::NativeTime,session:&Session)->Result<(),String>{
        self.current(session)?;let mut held=self.0.clock.lock().map_err(|_|"原活动时钟不可用")?;if held.is_some(){return Err("原活动时钟不得重建".into());}
        let at=clock.server_time_for(session,crate::run_scope::NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
        let scope=crate::run_scope::RunScope::from_native(session,self.admission().role(),at,clock)?;
        let mut constraints=crate::run_scope::Constraints::role_day();if let Some(end)=self.0.expiry{constraints.bound_absolute_expiry(end)?;}
        if self.stage().event.is_some(){constraints.pin_catalog(session.activity_epoch())?;}
        *held=Some(CompositeClock{scope,sample:clock.clone(),constraints,started:at,at:tokio::time::Instant::now(),day:crate::spending::server_day(at).map_err(|error|error.to_string())?});self.0.epoch.store(session.activity_epoch(),Ordering::SeqCst);Ok(())
    }
    pub(crate) fn check_actor_clock(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&crate::run_scope::NativeClock>,epoch:u64,refresh:bool)->Result<(),crate::transport::Cause>{
        stage_clock_observed!("owner-current",self.admission().role().rid,self.current_owner()).map_err(|_|crate::transport::Cause::ScopeChanged)?;
        if let Some(preview)=&self.0.admission.0.claim_preview{
            preview.check_epoch(epoch).map_err(|_|crate::transport::Cause::ScopeChanged)?;
        }
        let mut held=stage_clock_observed!("clock-lock",self.admission().role().rid,self.0.clock.lock().map_err(|_|crate::transport::Cause::ScopeChanged))?;let held=stage_clock_observed!("clock-not-activated",self.admission().role().rid,held.as_mut().ok_or(crate::transport::Cause::ScopeChanged))?;
        let failure=crate::transport::Cause::ScopeChanged;
        let packet=stage_clock_observed!("role-packet-missing",self.admission().role().rid,role.ok_or(failure))?;let native=stage_clock_observed!("role-packet-complete",self.admission().role().rid,crate::economic_resources::complete_native_packet(codec,packet)).map_err(|_|failure)?;
        let expected=self.admission().role();if nonce!=self.nonce()||packet.command!=10301||native["rid"]!=expected.rid||native["srv_id"]!=expected.server_id||native["name"]!=expected.name{return stage_clock_observed!("role-identity",self.admission().role().rid,Err(failure));}
        // The original factory has no two-minute whole-stage cap. Preserve its
        // original service day and catalog deadline while every actual sample
        // keeps the same NativeTime lineage and original RunScope high water.
        let elapsed=stage_clock_observed!("elapsed-range",self.admission().role().rid,i64::try_from(held.at.elapsed().as_secs()).map_err(|_|failure))?;let projected=stage_clock_observed!("projected-overflow",self.admission().role().rid,held.started.checked_add(elapsed).ok_or(failure))?;
        if crate::spending::server_day(projected).ok()!=Some(held.day)||self.0.expiry.is_some_and(|end|projected>=i64::from(end)){#[cfg(all(test,windows))]eprintln!("[festivalclaim-clock-boundary] rid={} projected={} expected_day={} expiry={:?}",self.admission().role().rid,projected,held.day,self.0.expiry);return stage_clock_observed!("projected-day-or-expiry",self.admission().role().rid,Err(failure));}
        if !refresh{
            let current=stage_clock_observed!("mutation-clock-missing-invalid-or-aged",self.admission().role().rid,clock.filter(|clock|clock.recent_for(crate::run_scope::NativeClockUse::MutationPreparation)).ok_or(failure)).map_err(|error|{#[cfg(all(test,windows))]eprintln!("[festivalclaim-clock-age] rid={} refresh={} age={:?} previous_sample_age={:?}",self.admission().role().rid,refresh,clock.map(|clock|clock.original_sampled_at().elapsed()),held.sample.original_sampled_at().elapsed());error})?;
            let sample=stage_clock_observed!("native-lineage",self.admission().role().rid,stage_clock_observed!("observation",self.admission().role().rid,current.observation(nonce))?.continue_from(&held.sample))?;
            stage_clock_observed!("original-run-scope",self.admission().role().rid,held.scope.check(codec,nonce,role,clock,epoch,&held.constraints))?;held.sample=sample;
        }Ok(())
    }
    pub(super) fn hold_idle(&self,guard:crate::legacy_idle::Guard)->Result<(),String>{
        self.current_owner()?;if self.stage().route!=crate::festivalclaim::Route::Idle||self.admission().options().dry{return Err("非原复合挂机阶段".into());}
        let role=self.admission().role();guard.check(role.rid,&role.server_id)?;let mut held=self.0.idle.lock().map_err(|_|"原挂机锁状态不可用")?;
        if held.is_some(){return Err("原挂机锁已持有".into());}*held=Some(Arc::new(guard));Ok(())
    }
    pub(crate) fn report_battlepass(&self,facts:&crate::transport::CompositePassFacts)->Result<usize,String>{
        self.original()?;facts.require(self)?;if !facts.may_continue(){return Err("原招募战令未完整结清，停止总领奖后阶段".into());}
        self.0.reported.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原战令步骤已消费")?;Ok(facts.confirmed_count())
    }
    pub(crate) fn report_pyramid(&self,admission:&super::pyramid::PyramidAdmission,conclusion:&crate::transport::pyramid_native::PyramidConclusion)->Result<usize,String>{
        self.original()?;if admission.composite().is_none_or(|scope|!scope.same(self)){return Err("外来首次免费祈願结论".into());}
        conclusion.require(admission)?;
        if matches!(conclusion.outcome(),crate::daily_complete::StepDisposition::ReadFailed|crate::daily_complete::StepDisposition::ExplicitRejection){return Err("首次免费祈願未完成，保留原收据并停止后阶段".into());}
        self.0.reported.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原祈願步骤已消费")?;Ok(conclusion.confirmed_count())
    }
    pub(crate) fn report_pyramid_no_query(&self)->Result<(),String>{
        self.current_owner()?;let options=self.stage().pyramid_options()?;if !options.no_query(){return Err("原祈願并非零查询设置".into());}
        self.0.reported.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原祈願步骤已消费")?;Ok(())
    }
    pub(crate) fn account_guard(&self)->&AccountGuard{&self.admission().0.account}
    pub(crate) fn require_account(&self,account:&str,channel:&str,role:&Role)->Result<(),String>{
        self.current_owner()?;let held=&self.admission().0;
        if account!=held.account_name||channel!=held.channel||role.rid!=held.role.rid||role.server_id!=held.role.server_id||role.name!=held.role.name{return Err("外来复合任务账号或角色".into());}
        held.account.require_original(account,channel,role).map_err(|error|error.to_string())
    }
    pub(crate) fn absolute_expiry(&self)->Result<Option<u32>,String>{self.original()?;Ok(self.0.expiry)}
    pub(crate) fn record_generic(&self,plans:&[crate::festivalclaim::Proposal])->Result<(),String>{
        self.current_owner()?;let(crate::festivalclaim::Route::Generic{bid},crate::festivalclaim::Phase::GenericScan)=(self.stage().route,self.stage().phase)else{return Err("原活动generic扫描阶段不符".into());};
        let mut aims=Vec::new();for plan in plans{if plan.route!=self.stage().route||plan.command!=16604{return Err("原generic扫描计划不符".into());}
            let aim=plan.values["aim"].as_u64().and_then(|aim|u32::try_from(aim).ok()).ok_or("generic档位无效")?;if aims.contains(&aim){return Err("generic档位重复".into());}aims.push(aim);}
        if self.admission().0.generic.lock().map_err(|_|"原generic扫描状态不可用")?.insert(bid,aims).is_some(){return Err("generic扫描重复".into());}Ok(())
    }
    pub(crate) fn generic_aims(&self)->Result<Vec<u32>,String>{
        self.current_owner()?;let(crate::festivalclaim::Route::Generic{bid},crate::festivalclaim::Phase::GenericClaims)=(self.stage().route,self.stage().phase)else{return Err("原generic领取阶段不符".into());};
        self.admission().0.generic.lock().map_err(|_|"原generic扫描状态不可用")?.get(&bid).cloned().ok_or("原generic扫描尚未完成".into())
    }
    pub(crate) fn install_owner(&self,owner:Arc<crate::receipts::festivalclaim::CompositeWriteOwner>)->Result<(),String>{
        self.current_owner()?;if !owner.scope().same(self){return Err("外来活动sender所有者".into());}
        let mut held=self.0.owner.lock().map_err(|_|"活动sender状态不可用")?;
        if held.as_ref().and_then(Weak::upgrade).is_some(){return Err("活动sender尚有原操作未结清".into());}*held=Some(Arc::downgrade(&owner));Ok(())
    }
    pub(crate) fn release_owner(&self,owner:&Arc<crate::receipts::festivalclaim::CompositeWriteOwner>)->Result<(),String>{
        self.original()?;let mut held=self.0.owner.lock().map_err(|_|"活动sender状态不可用")?;
        if held.as_ref().and_then(Weak::upgrade).is_none_or(|old|!Arc::ptr_eq(&old,owner)){return Err("活动sender原所有者变化".into());}*held=None;Ok(())
    }
    pub(crate) fn handoff_owner(&self)->Result<Arc<crate::receipts::festivalclaim::CompositeWriteOwner>,String>{
        self.current_owner()?;self.0.owner.lock().map_err(|_|"活动sender状态不可用")?.as_ref().and_then(Weak::upgrade).ok_or("活动sender未持有实际canonical Permit".into())
    }
    pub(crate) fn allow_read(&self,command:u16,values:&Value)->Result<(),String>{
        self.current_owner()?;let common=matches!(command,1199|16601|16602|10300|10500..=10503)&&values==&serde_json::json!({});
        let exact=self.stage().reads().iter().any(|(cmd,body)|*cmd==command&&body==values);
        let theme=match self.stage().route{crate::festivalclaim::Route::Theme{group}=>matches!(command,30400|30401|30416)&&values==&serde_json::json!({"group_id":group}),_=>false};
        if !common&&!exact&&!theme{return Err("活动只读请求不属于原选中stage".into());}Ok(())
    }
    pub(crate) fn same(&self,other:&Self)->bool{Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn stage(&self)->&Stage{&self.0.stage}
    pub(crate) fn admission(&self)->&FestivalclaimAdmission{&self.0.admission}
    pub(crate) fn nonce(&self)->SessionNonce{self.0.admission.nonce()}
    pub(crate) fn identity(&self)->Result<String,String>{self.0.admission.identity()}
    pub(crate) fn canonical_task(&self)->&'static str{match self.0.stage.route{
        crate::festivalclaim::Route::Festival=>"festival",crate::festivalclaim::Route::Theme{..}=>"ts",crate::festivalclaim::Route::Idle=>"hangji",_=>"festivalclaim",
    }}
    pub(crate) fn original(&self)->Result<(),String>{
        self.0.admission.original()?;let held=self.0.admission.0.stages.lock().map_err(|_|"活动步骤状态不可用")?;
        if held.1.get(self.0.ordinal).and_then(Weak::upgrade).is_none_or(|stage|!Arc::ptr_eq(&stage,&self.0)){return Err("外来活动总领奖步骤".into());}
        drop(held);for(identity,guard)in self.0.legacy.lock().map_err(|_|"原活动旧围栏不可用")?.iter(){self.check_legacy_tasks(guard,identity)?;}
        if let Some(guard)=self.0.idle.lock().map_err(|_|"原挂机锁状态不可用")?.as_ref(){let role=self.admission().role();guard.check_ownership(role.rid,&role.server_id)?;}
        // The immutable catalog/overview were validated by select_stages.
        Ok(())
    }
    pub(crate) fn current(&self,session:&Session)->Result<(),String>{
        self.current_owner()?;
        if let Some(preview)=&self.0.admission.0.claim_preview{preview.check_epoch(session.activity_epoch())?;}
        if session.scope_nonce()!=self.nonce()||!session.is_connected(){return Err("原活动步骤已消费或连接变化".into());}Ok(())
    }
    pub(crate) fn current_owner(&self)->Result<(),String>{
        self.original()?;self.0.admission.current()?;if self.0.reported.load(Ordering::SeqCst){return Err("原活动步骤已消费".into());}
        let held=self.0.admission.0.stages.lock().map_err(|_|"活动步骤状态不可用")?;let stages=&held.1;
        if stages[..self.0.ordinal].iter().any(|stage|stage.upgrade().is_none_or(|stage|!stage.reported.load(Ordering::SeqCst))){return Err("原活动前一步尚未结清".into());}Ok(())
    }
    /// Run one full live parent bracket for the exact same saved account and
    /// physical settings snapshot. No bool/token survives this invocation.
    pub(crate) fn current_pyramid_owner(&self,child:&crate::settings::pyramid::Original,
        account:&AccountGuard,custody:&Custody)->Result<(),String>{
        if !self.admission().0.account.same(account)||!self.admission().0.custody.same(custody) {
            return Err("Original composite Pyramid account custody differs".into());
        }
        self.admission().0.original.require_pyramid_capture(child)?;
        self.current_owner()
    }
    pub(crate) fn check_actor_role(&self,nonce:SessionNonce,rid:u32,server:&str,name:&str)->Result<(),String>{
        self.current_owner()?;let role=self.0.admission.role();
        if self.0.reported.load(Ordering::SeqCst)||nonce!=self.nonce()||rid!=role.rid||server!=role.server_id||name!=role.name{return Err("原活动总领奖sender角色或步骤变化".into());}Ok(())
    }
    pub(crate) fn account_send_permit(&self)->Result<SendPermit,String>{self.current_owner()?;
        if !self.admission().options().dry&&self.0.legacy.lock().map_err(|_|"原活动旧围栏不可用")?.is_empty(){return Err("原活动发送没有原旧执行围栏".into());}
        if self.0.reported.load(Ordering::SeqCst){return Err("活动步骤已消费".into());}self.0.admission.0.account.send_permit().map_err(|error|error.to_string())}
    pub(crate) fn report_terminal(&self,facts:&crate::receipts::festivalclaim::CompositeReceiptFacts)->Result<(),String>{
        self.original()?;facts.require_scope(self)?;if !facts.may_continue()&&!facts.may_finish_dynamic(){return Err("原活动步骤未完整结清，未进入下一阶段".into());}
        self.0.reported.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原活动步骤已经消费".to_owned())?;Ok(())}
}
impl LoginService{
    pub(super) fn bind_festivalclaim(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->Result<FestivalclaimAdmission,String>{
        self.bind_festivalclaim_selected(context,operation,execution,None)
    }
    pub(super) fn bind_festivalclaim_selected(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,group:Option<super::cycle_groups_binding::Binding>)->Result<FestivalclaimAdmission,String>{
        self.bind_festivalclaim_factories(context,operation,execution,group,None)
    }
    pub(super) fn bind_festivalclaim_factories(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,group:Option<super::cycle_groups_binding::Binding>,entry:Option<super::activity_entries_binding::Binding>)->Result<FestivalclaimAdmission,String>{
        if group.is_some()&&entry.is_some(){return Err("原活动选择器不唯一".into());}
        self.active(operation)?;
        let original=original_for_selection(execution,group.as_ref(),entry.as_ref())?;
        original.current()?;let options=if let Some(entry)=&entry{entry.current()?;crate::festivalclaim::Options::from_source(&entry.source()?)?}else if let Some(group)=&group{group.current()?;crate::festivalclaim::Options::from_source(&group.source()?)?}else{execution.festivalclaim_options()?};
        let session=context.session.as_ref().ok_or("活動總領獎原连接缺失")?;let role=context.selected.as_ref().ok_or("原活动角色缺失")?;
        let account=context.account_guard.as_ref().ok_or("活動總領獎需要原已保存账号")?;
        if let Some(entry)=&entry{execution.activity_entry_preflight_bound(account,&context.account,context.channel.id(),role,entry)?;}else if let Some(group)=&group{execution.cycle_groups_public_preflight(account,&context.account,context.channel.id(),role,&group.scope.options.key)?;}else{execution.festivalclaim_public_preflight(account,&context.account,context.channel.id(),role)?;}
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;
        let aliases=account.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;
        let settings_lease=if options.writes(){Some(original.mutation_lease()?)}else{None};
        let role_lease=context.role_lease.as_ref().ok_or("原活动角色租约缺失")?;
        let result=FestivalclaimAdmission(Arc::new(Held{claim_preview:execution.activity_claim_selection().cloned(),entry,group,original,options,account:account.clone(),custody,role:role.clone(),account_name:context.account.to_string(),channel:context.channel.id().into(),
            nonce:session.scope_nonce(),generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,live:Arc::downgrade(&operation.festivalclaim_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,settings_lease,aliases,stages:Mutex::new((0,Vec::new(),Vec::new())),generic:Mutex::new(Default::default()),holiday:Mutex::new(Vec::new())}));result.current()?;Ok(result)
    }
}

impl StageScope{pub(crate) fn receipt_origin_identity(&self)->Result<(String,String,Role,usize),String>{self.current_owner()?;let a=&self.admission().0;Ok((a.account_name.clone(),a.channel.clone(),a.role.clone(),self.0.ordinal))}}

impl StageScope{pub(crate) fn receipt_origin_source(&self)->Result<(Value,Option<Value>,Option<Value>),String>{self.current_owner()?;let source=if let Some(entry)=&self.admission().0.entry{entry.source()?}else if let Some(group)=&self.admission().0.group{group.source()?}else{self.admission().0.original.evidence()};let catalog=self.0.catalog.as_ref().map(|p|p.data.clone().ok_or("原catalog无完整data")).transpose()?;let overview=self.0.overview.as_ref().map(|p|p.data.clone().ok_or("原overview无完整data")).transpose()?;Ok((source,catalog,overview))}}


impl StageScope {
    pub(crate) fn pass_receipt_inputs(&self) -> Result<(
        Value, Vec<crate::pass_receipt_model::composite::PhaseSelection>, u64, i64, Option<u32>
    ), String> {
        self.current_owner()?;
        if self.stage().route != crate::festivalclaim::Route::BattlePass {
            return Err("Original composite pass selection custody changed".into());
        }
        let source = if let Some(entry)=&self.admission().0.entry{self.admission().0.original.entry_pass_receipt_snapshot(&entry.source()?)?}else if let Some(group)=&self.admission().0.group{self.admission().0.original.group_pass_receipt_snapshot(&group.scope)?}else{self.admission().0.original.pass_receipt_snapshot()?};
        let phases = {
            let held = self.admission().0.stages.lock()
                .map_err(|_| "Original composite phase custody changed")?;
            if held.0 < 2 { return Err("Original composite pass phase was not selected".into()); }
            held.2.get(..2).ok_or("Original composite phase inputs are missing")?.to_vec()
        };
        let day = {
            let held = self.0.clock.lock().map_err(|_| "Original composite clock custody changed")?;
            held.as_ref().ok_or("Original composite clock was not activated")?.day
        };
        let epoch = self.0.epoch.load(Ordering::SeqCst);
        self.current_owner()?;
        Ok((source, phases, epoch, day, self.0.expiry))
    }
}

#[cfg(all(test,windows))]
impl StageScope{
    // Read-only observation of the actual retained sample, never an age setter.
    pub(crate) fn post_credit_sampled_at_for_test(&self)->Result<tokio::time::Instant,String>{
        let held=self.0.clock.lock().map_err(|_|"Original clock probe poisoned")?;
        Ok(held.as_ref().ok_or("Original clock probe inactive")?.sample.original_sampled_at())
    }
}
