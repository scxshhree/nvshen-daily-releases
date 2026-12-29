//! 陣營秘境-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        stonedun_clock::StonedunClockScope},settings::{element::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

struct Held {
    execution:ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>,legacy:Option<Arc<crate::legacy_admission::element::ElementGuard>>,
    original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,clock:ClockMutex<StonedunClockScope>,
    options:crate::element::Options,settings_lease:Option<crate::settings::element::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct ElementAdmission(Arc<Held>);
impl ElementAdmission {
    pub(crate) fn full_approval(&self)->bool {self.0.execution.full_approval()}
    pub(crate) fn options(&self)->&crate::element::Options {&self.0.options}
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
        #[cfg(all(test,windows))] let _cost=crate::transport::element_native::cost235("admission.original");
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
            return Err("Original element operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        #[cfg(all(test,windows))] let _cost=crate::transport::element_native::cost235("admission.current");
        #[cfg(all(test,windows))] let element_current_cost_0=crate::transport::element_native::cost235("admission.current.original");
        self.original()?;
        #[cfg(all(test,windows))] drop(element_current_cost_0);
        #[cfg(all(test,windows))] let element_current_cost_1=crate::transport::element_native::cost235("admission.current.live-before");
        self.live()?;
        #[cfg(all(test,windows))] drop(element_current_cost_1);
        #[cfg(all(test,windows))] let element_current_cost_3=crate::transport::element_native::cost235("admission.current.account-custody-before");
        self.0.custody.check_current()?;
        #[cfg(all(test,windows))] drop(element_current_cost_3);
        #[cfg(all(test,windows))] let element_current_cost_4=crate::transport::element_native::cost235("admission.current.settings-source");
        self.0.original.current()?;
        #[cfg(all(test,windows))] drop(element_current_cost_4);
        #[cfg(all(test,windows))] let element_current_cost_5=crate::transport::element_native::cost235("admission.current.legacy");
        if let Some(legacy)=&self.0.legacy{legacy.current(&self.identity()?)?;}
        #[cfg(all(test,windows))] drop(element_current_cost_5);
        #[cfg(all(test,windows))] let element_current_cost_6=crate::transport::element_native::cost235("admission.current.process-inventory");
        super::super::legacy_process::ensure_absent()?;
        #[cfg(all(test,windows))] drop(element_current_cost_6);
        #[cfg(all(test,windows))] let element_current_cost_7=crate::transport::element_native::cost235("admission.current.account-custody-after");
        self.0.custody.check_current()?;
        #[cfg(all(test,windows))] drop(element_current_cost_7);
        #[cfg(all(test,windows))] let element_current_cost_8=crate::transport::element_native::cost235("admission.current.daily-step");
        if let Some(step)=self.daily(){step.read_current(self.nonce())?;}
        #[cfg(all(test,windows))] drop(element_current_cost_8);
        #[cfg(all(test,windows))] let element_current_cost_9=crate::transport::element_native::cost235("admission.current.live-after");
        self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    // Actor brackets this synchronous clock-only step with the original full
    // invocation.current checks. Do not repeat the same I/O inside that bracket.
    pub(crate) fn clock_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause> {
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        if refresh {return held.clock_query_precheck(codec,nonce,role);}
        let now=if control {
            held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?
        }else {
            held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?
        };
        if let Some(step)=self.daily(){step.check_native_time(now).map_err(|_|Cause::ScopeChanged)?;}
        Ok(())
    }
    pub(crate) fn native_now_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64)->Result<i64,Cause> {let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;let now=held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;drop(held);if let Some(step)=self.daily(){step.check_native_time(now).map_err(|_|Cause::ScopeChanged)?;}Ok(now)}
    // The Actor's original full current checks bracket this clock-only work,
    // just as they bracket clock_after_current above.
    pub(crate) fn signing_time_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64,refresh:bool,control:bool)->Result<u32,Cause>{
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        let time=if refresh{held.refresh_signing_time(codec,nonce,role)?}else if control{held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?}else{held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?};
        drop(held);if let Some(step)=self.daily(){step.check_native_time(time).map_err(|_|Cause::ScopeChanged)?;}u32::try_from(time).map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn send_permit(&self)->Result<SendPermit,String> {
        self.current()?;self.0.account.send_permit().map_err(|e|e.to_string())
    }
    pub(crate) fn read_send_permit(&self)->Result<SendPermit,String> {
        // The Actor runs its full read preflight while this lock is held,
        // immediately before recording its outbound frame.
        self.0.account.send_permit().map_err(|e|e.to_string())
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
    pub(super) fn bind_element(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>)->Result<ElementAdmission,String> {
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("陣營秘境 original role missing")?;
        let session=context.session.as_ref().ok_or("陣營秘境 original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("陣營秘境 requires saved account selection")?;
        let original=execution.element_original()?;original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let native=StonedunClockScope::capture(scope,clock,session,role,constraints,if daily.is_some(){180}else{90}).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("陣營秘境 original role lease missing")?;
        let options=if let Some(step)=&daily {if step.key()!="element"||step.original_parameters()?!=original.options(){return Err("Original element DAILY row differs".into());}step.original_for(account,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;crate::element::Options::replay(original.options(),Some(step.parameters()?))?}else{crate::element::Options::parse(Some(original.options()))?};
        if options.writes()&&original.source().is_none() {return Err("Original element mutation source missing".into());}
        let settings_lease=if options.writes() {Some(original.mutation_lease()?)}else{None};
        let legacy=if options.writes(){let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;Some(Arc::new(crate::legacy_admission::element::ElementGuard::capture(&original,&identity)?))}else{None};
        let held=ElementAdmission(Arc::new(Held {execution:execution.clone(),daily,legacy,original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.element_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),options,settings_lease}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
