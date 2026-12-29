//! 無盡試煉-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        endless_clock::EndlessClockScope},settings::{endless2::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

pub(crate) const LOBBY_ORIGIN: &str = "daily_dungeon_lobby";

struct Held {
    execution:ExecutionAdmission,daily:Option<Arc<crate::daily_complete::DailyStep>>,legacy:Option<Arc<crate::legacy_admission::endless2::EndlessGuard>>,
    original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,clock:ClockMutex<EndlessClockScope>,
    options:crate::endless2::Options,settings_lease:Option<crate::settings::endless2::MutationSettingsLease>,
}
#[derive(Clone)]
pub(crate) struct EndlessAdmission(Arc<Held>);
impl EndlessAdmission {
    pub(crate) fn full_approval(&self)->bool {self.0.execution.full_approval()}
    pub(crate) fn options(&self)->&crate::endless2::Options {&self.0.options}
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
        self.0.original.original()?;self.0.custody.check_result_custody()?;
        self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|e|e.to_string())?;
        if let Some(legacy)=&self.0.legacy{legacy.original(&self.identity()?)?;}
        if let Some(step)=self.daily(){if !step.native_qualified()?{return Err("Original endless2 DAILY producer is not qualified".into());}step.original_for(&self.0.account,&self.0.account_name,&self.0.channel,self.role())?;step.read_original(self.nonce())?;}Ok(())
    }
    pub(crate) fn live(&self)->Result<(),String> {
        if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)) {
            return Err("Original endless2 operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        self.original()?;self.live()?;self.0.account.recheck().map_err(|e|e.to_string())?;
        self.0.custody.check_current()?;self.0.original.current()?;if let Some(legacy)=&self.0.legacy{legacy.current(&self.identity()?)?;}super::super::legacy_process::ensure_absent()?;self.0.custody.check_current()?;if let Some(step)=self.daily(){step.read_current(self.nonce())?;}self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    // Called only inside the owning Actor current-check bracket; synchronous clock work performs no source I/O.
    pub(crate) fn clock_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause> {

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
        let mut evidence=json!({"daily":daily,"sessionNonce":format!("{:?}",self.nonce()),"source":self.0.original.evidence(),"accountSource":self.0.custody.path(),
            "accountRevision":self.0.custody.sha256(),"identity":self.identity()?,
            "rid":self.role().rid,"server":self.role().server_id,"grantsWire":false});
        let scheduler=self.0.execution.endless2_schedule_evidence(&self.0.account,self.role())?;
        if self.0.execution.endless2_is_lobby(){
            if self.daily().is_some()||scheduler.is_some(){return Err("无尽试炼副本大厅与定时预约或托管步骤冲突".into());}
            evidence["origin"]=json!(LOBBY_ORIGIN);
        }else if let Some(scheduler)=scheduler{
            if self.daily().is_some(){return Err("无尽试炼定时预约与托管步骤冲突".into());}
            evidence["scheduler"]=scheduler;
        }
        Ok(evidence)
    }
}
impl LoginService {
    pub(super) fn bind_endless2(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>,
        legacy:Option<Arc<crate::legacy_admission::endless2::EndlessGuard>>)->Result<EndlessAdmission,String> {
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("無盡試煉 original role missing")?;
        let session=context.session.as_ref().ok_or("無盡試煉 original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("無盡試煉 requires saved account selection")?;
        let original=execution.endless2_original()?;original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("無盡試煉 original role lease missing")?;
        let scheduled=execution.endless2_schedule_evidence(account,role)?;
        let options=if let Some(step)=&daily {if scheduled.is_some()||execution.endless2_is_lobby()||!step.native_qualified()?{return Err("Original endless2 DAILY producer is not qualified".into());}if step.key()!="endless2"||step.original_parameters()?!=original.options(){return Err("Original endless2 DAILY row differs".into());}step.original_for(account,&context.account,context.channel.id(),role)?;step.read_current(session.scope_nonce())?;crate::endless2::Options::replay(original.options(),Some(step.parameters()?))?}else{execution.endless2_options()?};
        if options.writes()&&original.source().is_none() {return Err("Original endless2 mutation source missing".into());}
        let native=EndlessClockScope::capture(scope,clock,session,role,constraints,options.lifetime()).map_err(|e|e.to_string())?;
        let settings_lease=if options.writes() {Some(original.mutation_lease()?)}else{None};
        if legacy.is_some()!=options.writes(){return Err("Original Endless pre-read legacy owner missing or foreign".into());}
        if let Some(legacy)=&legacy{let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;legacy.current(&identity)?;}
        let held=EndlessAdmission(Arc::new(Held {execution:execution.clone(),daily,legacy,original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.endless2_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,clock:ClockMutex::new(native),options,settings_lease}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
