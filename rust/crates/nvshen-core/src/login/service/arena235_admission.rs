//! Arena-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        arena_clock::ArenaClockScope},settings::{arena235::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

struct Held {
    execution:ExecutionAdmission,original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,clock:ClockMutex<ArenaClockScope>,
    daily315:Option<Arc<crate::care::runtime_store::daily190::DailyRole190>>,
    goals:crate::arena235_domain::execution::ExecutionGoals235,
}
#[derive(Clone)]
pub(crate) struct Admission235(Arc<Held>);
impl Admission235 {
    pub(crate) fn execution_goals(&self)->&crate::arena235_domain::execution::ExecutionGoals235 {&self.0.goals}
    pub(crate) fn purchase_policy(&self)->Result<crate::spending::Policy,String> {
        self.current()?;
        if self.0.daily315.is_some() {return Err("Original DAILY arena profile does not authorize purchases".into());}
        self.0.execution.arena_completion_policy(&self.identity()?)
    }
    pub(crate) fn daily_owner315(&self)->Option<&Arc<crate::care::runtime_store::daily190::DailyRole190>> {self.0.daily315.as_ref()}
    pub(crate) fn bind_daily315(mut self,owner:Arc<crate::care::runtime_store::daily190::DailyRole190>,
        execution:&ExecutionAdmission,guard:&AccountGuard)->Result<Self,String> {
        if self.0.daily315.is_some() {return Err("Original arena DAILY admission already bound".into());}
        owner.original_for(execution,guard,self.account(),self.channel(),self.role())?;
        owner.read_current_arena315(self.nonce())?;
        let goals=crate::arena235_domain::execution::ExecutionGoals235::daily(self.options())?;
        let held=Arc::get_mut(&mut self.0).ok_or("Original arena admission shared before DAILY binding")?;
        held.goals=goals;held.daily315=Some(owner);
        self.current()?;Ok(self)
    }
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn options(&self)->&Value {self.0.original.options()}
    pub(crate) fn role(&self)->&Role {&self.0.role}
    pub(crate) fn account(&self)->&str {&self.0.account_name}
    pub(crate) fn channel(&self)->&str {&self.0.channel}
    pub(crate) fn nonce(&self)->SessionNonce {self.0.nonce}
    pub(crate) fn cancel(&self)->&CancellationToken {&self.0.cancel}
    pub(crate) fn journal_path(&self)->std::path::PathBuf {self.0.original.journal_path()}
    pub(crate) fn legacy_guard(&self)->Result<Option<crate::legacy_admission::arena235::Guard235>,String> {
        self.0.original.source().map(|_|crate::legacy_admission::arena235::Guard235::capture(&self.0.original,&self.identity()?)).transpose()
    }
    pub(crate) fn legacy_wins(&self,day:i64)->Result<u32,String> {self.0.original.legacy_wins(self.role().rid,&self.role().server_id,day)}
    pub(crate) fn legacy_pending(&self)->Result<bool,String> {self.0.original.legacy_pending(self.role().rid,&self.role().server_id)}
    pub(crate) fn identity(&self)->Result<String,String> {
        crate::spending::identity(&self.0.account_name,&self.0.channel,self.role().rid,&self.role().server_id).map_err(|e|e.to_string())
    }
    pub(crate) fn original(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("admission.original");
        self.0.goals.require_binding(self.options(),self.0.daily315.is_some())?;
        if let Some(owner)=&self.0.daily315 {owner.read_original_arena315(self.nonce())?;}
        self.0.original.original()?;self.0.custody.check_result_custody()?;
        self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|e|e.to_string())
    }
    pub(crate) fn live(&self)->Result<(),String> {
        if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)) {
            return Err("Original arena operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("admission.current");
        #[cfg(all(test,windows))] let deep_deadline_r1_daily=crate::transport::arena235::cost235_test("admission.current.daily-optional");
        if let Some(owner)=&self.0.daily315 {owner.read_current_arena315(self.nonce())?;}
        #[cfg(all(test,windows))] drop(deep_deadline_r1_daily);
        #[cfg(all(test,windows))] let deep_deadline_r1_original=crate::transport::arena235::cost235_test("admission.current.original");
        self.original()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_original);
        #[cfg(all(test,windows))] let deep_deadline_r1_live_before=crate::transport::arena235::cost235_test("admission.current.live-before");
        self.live()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_live_before);
        #[cfg(all(test,windows))] let deep_deadline_r1_custody_before=crate::transport::arena235::cost235_test("admission.current.account-custody-before");
        self.0.custody.check_current()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_custody_before);
        #[cfg(all(test,windows))] let deep_deadline_r1_settings=crate::transport::arena235::cost235_test("admission.current.settings");
        self.0.original.current()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_settings);
        #[cfg(all(test,windows))] let deep_deadline_r1_custody_after=crate::transport::arena235::cost235_test("admission.current.account-custody-after");
        self.0.custody.check_current()?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_custody_after);
        #[cfg(all(test,windows))] let deep_deadline_r1_live_after=crate::transport::arena235::cost235_test("admission.current.live-after");
        self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    /// The Actor must bracket this with current checks on its original invocation.
    pub(crate) fn check_actor_clock(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause> {
        self.checked_actor_time(codec,nonce,role,clock,epoch,control,refresh).map(|_| ())
    }
    pub(crate) fn mutation_signing_time(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64)->Result<u32,Cause> {
        self.checked_actor_time(codec,nonce,role,clock,epoch,true,false)?
            .and_then(|now|u32::try_from(now).ok()).ok_or(Cause::ScopeChanged)
    }
    fn checked_actor_time(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<Option<i64>,Cause> {
        #[cfg(all(test,windows))] let deep_deadline_r1_actor_clock=crate::transport::arena235::cost235_test("admission.actor.clock");
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        if refresh {
            held.clock_query_precheck(codec,nonce,role)?;
            return Ok(None);
        }
        let now=if control {
            held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?
        } else {
            held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?
        };
        if let Some(owner)=&self.0.daily315 {owner.check_native_time190(now).map_err(|_|Cause::ScopeChanged)?;}
        Ok(Some(now))
    }
    pub(crate) fn send_permit(&self)->Result<SendPermit,String> {
        self.current()?;self.0.account.send_permit().map_err(|e|e.to_string())
    }
    pub(crate) fn read_send_permit(&self)->Result<SendPermit,String> {
        // Fixed read sending rechecks the entire invocation while this lock is held.
        self.0.account.send_permit().map_err(|e|e.to_string())
    }
    pub(crate) fn evidence(&self)->Result<Value,String> {
        self.original()?;
        let mut evidence=json!({"source":self.0.original.evidence(),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        if let Some(profile)=self.0.goals.evidence() {evidence["executionProfile"]=profile;}
        Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_arena235(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints)->Result<Admission235,String> {
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("Arena original role missing")?;
        let session=context.session.as_ref().ok_or("Arena original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("Arena requires saved account selection")?;
        let original=execution.arena235_original()?;original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let native=ArenaClockScope::capture(scope,clock,session,role,constraints).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("Arena original role lease missing")?;
        let goals=crate::arena235_domain::execution::ExecutionGoals235::manual(original.options());
        let held=Admission235(Arc::new(Held {execution:execution.clone(),original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.arena235_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),daily315:None,goals}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
