//! 天界副本-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        stonedun_clock::StonedunClockScope},settings::{heaven::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

struct Held {
    execution:ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>,legacy:Option<Arc<crate::legacy_admission::heaven::HeavenGuard>>,
    original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,clock:ClockMutex<StonedunClockScope>,
    options:crate::heaven::Options,settings_lease:Option<crate::settings::heaven::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct HeavenAdmission(Arc<Held>);
impl HeavenAdmission {
    pub(crate) fn full_approval(&self)->bool {self.0.execution.full_approval()}
    pub(crate) fn route(&self)->crate::heaven::Route{self.0.original.route()}
    pub(crate) fn options(&self)->&crate::heaven::Options {&self.0.options}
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
        if let Some(lease)=&self.0.settings_lease {lease.current()?;}
        self.0.original.original()?;if self.route()!=self.options().route(){return Err("Original Heaven route/options mismatch".into());}self.0.custody.check_result_custody()?;
        self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|e|e.to_string())?;
        if let Some(legacy)=&self.0.legacy{legacy.original(&self.identity()?)?;}
        if let Some(step)=self.daily(){step.original_for(&self.0.account,&self.0.account_name,&self.0.channel,self.role())?;step.read_original(self.nonce())?;}Ok(())
    }
    pub(crate) fn live(&self)->Result<(),String> {
        if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)) {
            return Err("Original heaven operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        self.original()?;self.live()?;
        self.0.original.current()?;
        if let Some(legacy)=&self.0.legacy{legacy.current(&self.identity()?)?;}
        super::super::legacy_process::ensure_absent()?;
        // The typed daily step rechecks the same original account capture
        // (path, file identity and full bytes) alongside its parent run.
        if let Some(step)=self.daily(){step.read_current(self.nonce())?;}
        else {self.0.custody.check_current()?;}
        self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    // The sole Actor checks native time at each boundary on the same clock lineage.
    pub(crate) fn clock_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<Option<i64>,Cause> {
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        if refresh {held.clock_query_precheck(codec,nonce,role)?;return Ok(None);}
        let now=if control {held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?}
            else {held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?};
        drop(held);
        if let Some(step)=self.daily(){step.check_native_time(now).map_err(|_|Cause::ScopeChanged)?;}
        Ok(Some(now))
    }
    pub(crate) fn account_send_permit(&self)->Result<SendPermit,String> {
        // The Actor runs its complete scope checks with this lock held.
        self.0.account.send_permit().map_err(|e|e.to_string())
    }
    pub(crate) fn evidence(&self)->Result<Value,String> {
        self.original()?;
        let daily=self.daily().map(|step|Ok::<Value,String>(json!({"key":step.key(),"identity":step.identity(),"rid":step.rid(),"server":step.server(),"day":step.day()?,"nonce":format!("{:?}",step.nonce()),"derived":self.options().derived()}))).transpose()?;
        let evidence=json!({"daily":daily,"sessionNonce":format!("{:?}",self.nonce()),"source":self.0.original.evidence(),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        let mut evidence=evidence;if self.route()==crate::heaven::Route::Ruins{evidence["route"]=json!(self.route().key());}Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_heaven(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>)->Result<HeavenAdmission,String> {
        self.bind_heaven_route(context,operation,execution,scope,clock,constraints,daily,crate::heaven::Route::Heaven)
    }
    pub(super) fn bind_heaven_route(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>,route:crate::heaven::Route)->Result<HeavenAdmission,String>{
        if route==crate::heaven::Route::Ruins&&daily.is_some(){return Err("Ruins has no original DAILY route".into());}
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("天界副本 original role missing")?;
        let session=context.session.as_ref().ok_or("天界副本 original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("天界副本 requires saved account selection")?;
        let original=execution.heaven_original_for(route)?;original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let native=StonedunClockScope::capture(scope,clock,session,role,constraints,if daily.is_some(){180}else{90}).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("天界副本 original role lease missing")?;
        let options=if let Some(step)=&daily {if route!=crate::heaven::Route::Heaven||!step.native_qualified()?{return Err("Original Heaven DAILY route not qualified".into());}if step.key()!="heaven"||step.original_parameters()?!=original.options(){return Err("Original heaven DAILY row differs".into());}step.original_for(account,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;crate::heaven::Options::replay(original.options(),Some(step.parameters()?))?}else{crate::heaven::Options::parse_for_route(Some(original.options()),route)?};
        if options.writes()&&original.source().is_none() {return Err("Original heaven mutation source missing".into());}
        let settings_lease=if options.writes() {Some(original.mutation_lease()?)}else{None};
        let legacy=if options.writes(){let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;Some(Arc::new(crate::legacy_admission::heaven::HeavenGuard::capture(&original,&identity)?))}else{None};
        let held=HeavenAdmission(Arc::new(Held {execution:execution.clone(),daily,legacy,original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.heaven_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),options,settings_lease}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
