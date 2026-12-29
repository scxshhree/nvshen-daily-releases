//! Only a saved AccountGuard + selected Context/Operation can bind this actor admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit,RewardRoleAliases},assets::SessionNonce,
    codec::Codec,economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,labyrinth_clock::LabyrinthClockScope},
    settings::{labyrinth::Original,account_source::Custody,labyrinth_legacy::LegacyOrigin},
    transport::{Cause,Packet}};
use std::sync::{Arc,Weak,Mutex as ClockMutex};
use serde_json::{json,Value};

enum Route {
    Exploration(Option<crate::settings::cycle_groups::Original>),
    MerchantRead,
    MerchantBuy,
}
struct Held{
    reconcile_only:bool,
    merchant:bool,writes:bool,
    group:Option<crate::settings::cycle_groups::Original>,
    caretaker:Option<Arc<crate::care::runtime_store::exploration::ExplorationRole>>,
    execution:ExecutionAdmission,exploration:Option<crate::settings::labyrinth_exploration::ExplorationOrigin>,original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    aliases:Arc<RewardRoleAliases>,legacy:Option<LegacyOrigin>,nonce:SessionNonce,
    generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,cancel:CancellationToken,
    observer:crate::transport::Observer,account_lease:LeaseWitness,role_lease:LeaseWitness,
    clock:ClockMutex<LabyrinthClockScope>,options:crate::labyrinth::Options,
    settings_lease:Option<crate::settings::labyrinth::MutationSettingsLease>,
    cross:Arc<crate::settings::GuildsecretCrossOrigin>,source_receipt:Option<Value>,
}
#[derive(Clone)]
pub(crate) struct LabyrinthAdmission(Arc<Held>);
impl LabyrinthAdmission{
    pub(crate) fn reconcile_only(&self)->bool{self.0.reconcile_only}
    pub(super) fn for_readback(mut self)->Result<Self,String>{
        Arc::get_mut(&mut self.0).ok_or("迷宫复核会话已被占用")?.reconcile_only=true;
        Ok(self)
    }
    pub(crate) fn full_approval(&self)->bool{self.0.execution.full_approval()}
    pub(crate) fn caretaker_owner(&self)->Option<&Arc<crate::care::runtime_store::exploration::ExplorationRole>>{self.0.caretaker.as_ref()}
    pub(crate) fn policy(&self)->Result<crate::spending::Policy,String>{self.current()?;self.0.execution.guildboss_policy(&self.identity()?)}
    pub(crate) fn require_legacy_plan(&self,plan:&crate::labyrinth::Plan)->Result<(),String>{self.current()?;self.0.exploration.as_ref().ok_or("原探索记录来源缺失")?.require_plan(plan)}
    pub(crate) fn same(&self,other:&Self)->bool{Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn role(&self)->&Role{&self.0.role}
    pub(crate) fn merchant(&self)->bool{self.0.merchant}
    pub(crate) fn writes(&self)->bool{self.0.writes}
    pub(crate) fn account(&self)->&str{&self.0.account_name}
    pub(crate) fn channel(&self)->&str{&self.0.channel}
    pub(crate) fn options(&self)->&crate::labyrinth::Options{&self.0.options}
    pub(crate) fn nonce(&self)->SessionNonce{self.0.nonce}
    pub(crate) fn cancel(&self)->&CancellationToken{&self.0.cancel}
    pub(crate) fn cross(&self)->&Arc<crate::settings::GuildsecretCrossOrigin>{&self.0.cross}
    pub(crate) fn journal_path(&self)->std::path::PathBuf{self.0.original.journal_path()}
    pub(crate) fn identity(&self)->Result<String,String>{crate::spending::identity(self.account(),self.channel(),self.role().rid,&self.role().server_id).map_err(|error|error.to_string())}
    pub(crate) fn receipt_identities(&self)->Result<std::collections::BTreeSet<String>,String>{
        self.current()?;let mut identities=self.0.aliases.identities()?.clone();
        identities.insert(crate::legacy_giftcode::role_digest(self.role().rid,&self.role().server_id)?);self.current()?;Ok(identities)
    }
    pub(crate) fn original(&self)->Result<(),String>{
        self.0.original.original()?;self.0.custody.check_result_custody()?;
        if let Some(owner)=&self.0.caretaker{owner.read_original(self.nonce())?;}
        self.0.account.require_original(self.account(),self.channel(),self.role()).map_err(|error|error.to_string())?;
        self.0.aliases.original()?;if let Some(legacy)=&self.0.legacy{legacy.original()?;}if let Some(exploration)=&self.0.exploration{exploration.original()?;}
        if let Some(lease)=&self.0.settings_lease{lease.current()?;}Ok(())
    }
    fn live(&self)->Result<(),String>{
        if self.cancel().is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|generation|generation.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|live|!live.load(Ordering::SeqCst)){return Err("隕落迷宮原调用已结束".into());}
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String>{
        self.original()?;if let Some(group)=&self.0.group{group.current()?;}self.live()?;if let Some(owner)=&self.0.caretaker{owner.read_native_owner(self.nonce())?;}self.0.account.recheck().map_err(|error|error.to_string())?;
        self.0.custody.check_current()?;self.0.original.current()?;self.0.aliases.current()?;
        if let Some(legacy)=&self.0.legacy{legacy.require_aliases(self.0.aliases.identities()?)?;}
        if let Some(exploration)=&self.0.exploration{exploration.current()?;}
        self.0.cross.current()?;super::super::legacy_process::ensure_absent()?;
        self.0.custody.check_current()?;self.0.original.current()?;self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause>{self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()}
    pub(crate) fn day(&self)->Result<i64,Cause>{Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())}
    pub(crate) fn check_actor(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause>{
        self.current().map_err(|_|Cause::ScopeChanged)?;let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        if refresh{held.clock_query_precheck(codec,nonce,role)?;}else if control{held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;}else{held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;}
        drop(held);self.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn native_now(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64)->Result<i64,Cause>{
        self.current().map_err(|_|Cause::ScopeChanged)?;let now=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;
        self.current().map_err(|_|Cause::ScopeChanged)?;Ok(now)
    }
    pub(crate) fn signing_time(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64,refresh:bool,control:bool)->Result<u32,Cause>{
        self.current().map_err(|_|Cause::ScopeChanged)?;let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        let time=if refresh{held.refresh_signing_time(codec,nonce,role)?}else if control{held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?}else{held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?};
        drop(held);self.current().map_err(|_|Cause::ScopeChanged)?;u32::try_from(time).map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn send_permit(&self)->Result<SendPermit,String>{self.current()?;self.0.account.send_permit().map_err(|error|error.to_string())}
    pub(crate) fn evidence(&self)->Result<Value,String>{
        self.original()?;Ok(json!({"kind":"labyrinth-native-origin-v1","identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"name":self.role().name,
            "sessionNonce":format!("{:?}",self.nonce()),"accountRevision":self.0.custody.sha256(),
            "accountSource":self.0.custody.path(),"sourceReceipt":self.0.source_receipt,"grantsWire":false}))
    }
}
impl LoginService{
    pub(super) fn bind_labyrinth(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints)->Result<LabyrinthAdmission,String>{
        self.bind_labyrinth_selected(context,operation,execution,scope,clock,constraints,None)
    }
    pub(super) fn bind_labyrinth_selected(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,scope:&RunScope,clock:&NativeTime,constraints:&Constraints,group:Option<crate::settings::cycle_groups::Original>)->Result<LabyrinthAdmission,String>{
        self.bind_labyrinth_route(context,operation,execution,scope,clock,constraints,Route::Exploration(group))
    }
    pub(super) fn bind_labyrinth_merchant(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,scope:&RunScope,clock:&NativeTime,constraints:&Constraints,buy:bool)->Result<LabyrinthAdmission,String>{
        self.bind_labyrinth_route(context,operation,execution,scope,clock,constraints,if buy{Route::MerchantBuy}else{Route::MerchantRead})
    }
    fn bind_labyrinth_route(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,scope:&RunScope,clock:&NativeTime,constraints:&Constraints,route:Route)->Result<LabyrinthAdmission,String>{
        self.active(operation)?;let role=context.selected.as_ref().ok_or("隕落迷宮原角色缺失")?;
        let session=context.session.as_ref().ok_or("隕落迷宮原Session缺失")?;
        let account=context.account_guard.as_ref().ok_or("隕落迷宮需要已保存账号")?;
        let original=execution.labyrinth_original()?;
        let (merchant,writes,group,options)=match route{
            Route::Exploration(group)=>{
                execution.labyrinth_public_preflight(account,&context.account,context.channel.id(),role)?;
                let mut options=execution.labyrinth_options()?;
                if let Some(group)=&group{group.current()?;if group.options("reset_2day")?.preview{options.dry=true;}}
                (false,options.writes(),group,options)
            }
            route=>{
                let writes=matches!(route,Route::MerchantBuy);
                execution.labyrinth_account_preflight(account,&context.account,context.channel.id(),role)?;
                if writes&&original.source().is_none(){return Err("购买需要已保存的本机工作区或原导入账本".into());}
                if execution.caretaker_exploration("labyrinth")?.is_some(){return Err("迷宫商人只接受当前角色的单次确认".into());}
                (true,writes,None,crate::labyrinth::Options::parse(Some(&original.configured_options()?))?)
            }
        };
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;
        let aliases=Arc::new(account.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?);
        let settings_lease=if writes{Some(original.mutation_lease()?)}else{None};
        let legacy=if writes{Some(LegacyOrigin::capture(&original,aliases.identities()?.clone())?)}else{None};
        let native=LabyrinthClockScope::capture(scope,clock,session,role,constraints).map_err(|error|error.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("隕落迷宮原角色租约缺失")?;
        let cross=crate::settings::GuildsecretCrossOrigin::capture(&original.journal_path(),&execution.reward_admission().journal_path)?;
        // Immutable original data only. Every later current/SQL/native check
        // remains live; post-credit retention can still name these old bytes.
        let source_receipt=if writes{Some(original.receipt_source_for(execution.caretaker_exploration("labyrinth")?.map(|owner|owner.as_ref()))?)}else{None};
        let exploration=if writes{Some(crate::settings::labyrinth_exploration::ExplorationOrigin::capture_at(original.source().ok_or("隕落迷宮原来源缺失")?,role.rid,&role.server_id,clock.server_time_for(session,crate::run_scope::NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?)?)}else{None};
        let caretaker=execution.caretaker_exploration("labyrinth")?.cloned();
        if let Some(owner)=&caretaker{owner.start_actor(execution,account,&context.account,context.channel.id(),role,session.scope_nonce(),
            clock.server_time_for(session,crate::run_scope::NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?)?;}
        let admission=LabyrinthAdmission(Arc::new(Held{reconcile_only:false,merchant,writes,group,caretaker,execution:execution.clone(),exploration,original,account:account.clone(),custody,role:role.clone(),account_name:context.account.to_string(),channel:context.channel.id().into(),aliases,legacy,
            nonce:session.scope_nonce(),generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,live:Arc::downgrade(&operation.labyrinth_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),options,settings_lease,cross,source_receipt}));
        admission.current()?;self.active(operation)?;Ok(admission)
    }
}
