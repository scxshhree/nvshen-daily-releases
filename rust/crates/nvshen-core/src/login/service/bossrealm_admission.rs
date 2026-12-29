//! BOSS秘境-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        bossrealm_clock::BossrealmClockScope},settings::{bossrealm::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

struct Held {
    execution:ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>,legacy:Option<Arc<crate::legacy_admission::bossrealm::BossrealmGuard>>,
    original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,clock:ClockMutex<BossrealmClockScope>,
    options:crate::bossrealm::Options,settings_lease:Option<crate::settings::bossrealm::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct BossrealmAdmission(Arc<Held>);
impl BossrealmAdmission {
    pub(crate) fn options(&self)->&crate::bossrealm::Options {&self.0.options}
    pub(crate) fn daily(&self)->Option<&Arc<crate::daily_complete::DailyStep>> {self.0.daily.as_ref()}
    pub(crate) fn policy(&self)->Result<crate::spending::Policy,String> {self.current()?;self.0.execution.guildboss_policy(&self.identity()?)}
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn role(&self)->&Role {&self.0.role}
    pub(crate) fn account(&self)->&str {&self.0.account_name}
    pub(crate) fn channel(&self)->&str {&self.0.channel}
    pub(crate) fn nonce(&self)->SessionNonce {self.0.nonce}
    pub(crate) fn cancel(&self)->&CancellationToken {&self.0.cancel}
    pub(crate) fn journal_path(&self)->std::path::PathBuf {self.0.original.journal_path()}
    pub(crate) fn source_folder(&self)->Option<&std::path::Path> {self.0.original.source()}
    pub(crate) fn identity(&self)->Result<String,String> {
        crate::spending::identity(&self.0.account_name,&self.0.channel,self.role().rid,&self.role().server_id).map_err(|e|e.to_string())
    }
    pub(crate) fn original(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("admission.original.inclusive");

        if let Some(lease)=&self.0.settings_lease {lease.current()?;}
        self.0.original.original()?;self.0.custody.check_result_custody()?;
        self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|e|e.to_string())?;
        if let Some(legacy)=&self.0.legacy{legacy.original(&self.identity()?)?;}
        if let Some(step)=self.daily(){step.original_for(&self.0.account,&self.0.account_name,&self.0.channel,self.role())?;step.read_original(self.nonce())?;}Ok(())
    }
    pub(crate) fn live(&self)->Result<(),String> {
        if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)) {
            return Err("Original bossrealm operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("admission.current.inclusive");

        self.original()?;self.live()?;self.0.account.recheck().map_err(|e|e.to_string())?;
        self.0.custody.check_current()?;self.0.original.current()?;if let Some(legacy)=&self.0.legacy{legacy.current(&self.identity()?)?;}super::super::legacy_process::ensure_absent()?;self.0.custody.check_current()?;if let Some(step)=self.daily(){step.read_current(self.nonce())?;}self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    // Only the owning Actor calls these between its original full-current
    // checks; the methods below validate clock lineage and native bounds.
    pub(crate) fn clock_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("admission.check_actor.inclusive");

        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        if refresh {held.clock_query_precheck(codec,nonce,role)?;}
        else if control {
            held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;
            }
        else {
            held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;
            }
        if !refresh{if let Some(step)=self.daily(){let now=held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;step.check_native_time(now).map_err(|_|Cause::ScopeChanged)?;}}
        drop(held);Ok(())
    }
    pub(crate) fn native_now_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64)->Result<i64,Cause> {let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;let now=held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;drop(held);if let Some(step)=self.daily(){step.check_native_time(now).map_err(|_|Cause::ScopeChanged)?;}Ok(now)}
    pub(crate) fn signing_time_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64,refresh:bool,control:bool)->Result<u32,Cause>{
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        let time=if refresh{held.refresh_signing_time(codec,nonce,role)?}else if control{held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?}else{held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?};
        drop(held);if let Some(step)=self.daily(){step.check_native_time(time).map_err(|_|Cause::ScopeChanged)?;}u32::try_from(time).map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn send_permit(&self)->Result<SendPermit,String> {
        self.current()?;self.0.account.send_permit().map_err(|e|e.to_string())
    }
    pub(crate) fn evidence(&self)->Result<Value,String> {
        self.original()?;
        let daily=self.daily().map(|step|Ok::<Value,String>(json!({"key":step.key(),"identity":step.identity(),"rid":step.rid(),"server":step.server(),"day":step.day()?,"nonce":format!("{:?}",step.nonce()),"derived":self.options().derived()}))).transpose()?;
        let evidence=json!({"daily":daily,"sessionNonce":format!("{:?}",self.nonce()),"source":self.0.original.evidence(),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_bossrealm(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>)->Result<BossrealmAdmission,String> {
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("BOSS秘境 original role missing")?;
        let session=context.session.as_ref().ok_or("BOSS秘境 original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("BOSS秘境 requires saved account selection")?;
        let original=execution.bossrealm_original()?;original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let native=BossrealmClockScope::capture(scope,clock,session,role,constraints).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("BOSS秘境 original role lease missing")?;
        let options=if let Some(step)=&daily {if !step.native_qualified()?||step.key()!="bossrealm"||step.original_parameters()?!=original.options(){return Err("Original bossrealm DAILY row differs".into());}step.original_for(account,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;crate::bossrealm::Options::replay(original.options(),Some(step.parameters()?))?}else{crate::bossrealm::Options::parse(original.options())?};
        if options.writes()&&original.source().is_none() {return Err("Original bossrealm mutation source missing".into());}
        let settings_lease=if options.writes() {Some(original.mutation_lease()?)}else{None};
        let legacy=if options.writes(){let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;Some(Arc::new(crate::legacy_admission::bossrealm::BossrealmGuard::capture(&original,&identity)?))}else{None};
        let held=BossrealmAdmission(Arc::new(Held {execution:execution.clone(),daily,legacy,original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.bossrealm_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),options,settings_lease}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
