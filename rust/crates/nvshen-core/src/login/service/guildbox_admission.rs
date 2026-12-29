//! 公會寶箱-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        stonedun_clock::StonedunClockScope},settings::{guildbox::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

struct Held {
    execution:ExecutionAdmission,legacy:Option<Arc<crate::legacy_admission::guildbox::GuildboxGuard>>,
    original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,clock:ClockMutex<StonedunClockScope>,
    options:crate::guildbox::Options,settings_lease:Option<crate::settings::guildbox::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct GuildboxAdmission(Arc<Held>);
impl GuildboxAdmission {
    pub(crate) fn full_approval(&self)->bool {self.0.execution.full_approval()}
    pub(crate) fn options(&self)->&crate::guildbox::Options {&self.0.options}
    pub(crate) fn policy(&self)->Result<crate::spending::Policy,String> {
        self.current()?;
        let identity=self.identity()?;
        if self.0.original.is_local_workspace() {
            self.0.original.workspace_spending_policy(&identity)
        } else {
            self.0.execution.guildboss_policy(&identity)
        }
    }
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
        self.0.original.original()?;self.0.custody.check_result_custody()?;
        self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|e|e.to_string())
    }
    pub(crate) fn live(&self)->Result<(),String> {
        if tokio::time::Instant::now()>=self.deadline().map_err(|e|e.to_string())?||self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)) {
            return Err("Original guildbox operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        self.original()?;self.live()?;super::super::legacy_process::ensure_absent()?;self.0.account.recheck().map_err(|e|e.to_string())?;
        self.0.custody.check_current()?;self.0.original.current()?;
        if let Some(legacy)=&self.0.legacy {legacy.current(&self.identity()?)?;}
        self.0.custody.check_current()?;self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    pub(crate) fn check_actor(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause> {
        self.current().map_err(|_|Cause::ScopeChanged)?;
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        if refresh {held.clock_query_precheck(codec,nonce,role)?;}
        else if control {
            held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;
            }
        else {
            held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;
            }
        drop(held);self.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn native_now(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64)->Result<i64,Cause> {
        self.current().map_err(|_|Cause::ScopeChanged)?;let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        let now=held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;drop(held);self.current().map_err(|_|Cause::ScopeChanged)?;Ok(now)
    }
    pub(crate) fn send_permit(&self)->Result<SendPermit,String> {
        self.current()?;self.0.account.send_permit().map_err(|e|e.to_string())
    }
    pub(crate) fn evidence(&self)->Result<Value,String> {
        self.original()?;
        let evidence=json!({"source":self.0.original.evidence(),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_guildbox(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints)->Result<GuildboxAdmission,String> {
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("公會寶箱 original role missing")?;
        let session=context.session.as_ref().ok_or("公會寶箱 original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("公會寶箱 requires saved account selection")?;
        let original=execution.guildbox_original()?;original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let native=StonedunClockScope::capture(scope,clock,session,role,constraints,90).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("公會寶箱 original role lease missing")?;
        let options=crate::guildbox::Options::parse(Some(original.options()))?;
        if options.writes()&&original.source().is_none() {return Err("Original guildbox mutation source missing".into());}
        let settings_lease=if options.writes() {Some(original.mutation_lease()?)}else{None};
        let legacy=if options.writes() {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            Some(Arc::new(crate::legacy_admission::guildbox::GuildboxGuard::capture(&original,&identity,role.rid,&role.server_id)?))}else{None};
        let held=GuildboxAdmission(Arc::new(Held {execution:execution.clone(),legacy,original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.guildbox_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),options,settings_lease}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
