//! 首次免费祈願-only original Context/Operation/role/source native admission.
use super::*;
use crate::{accounts::{AccountGuard,SendPermit},assets::SessionNonce,
    economic_callers::ExecutionAdmission,login::lease::dispatch_read_life::LeaseWitness,
    run_scope::{Constraints,NativeClock,NativeTime,RunScope,
        stonedun_clock::StonedunClockScope},settings::{pyramid::Original,account_source::Custody},
    codec::Codec,transport::{Cause,Packet}};
use serde_json::{json,Value};
use std::sync::{Arc,Weak,Mutex as ClockMutex};

struct Held {
    original:Original,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,
    nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,
    cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,
    role_lease:LeaseWitness,daily:Option<Arc<crate::daily_complete::DailyStep>>,clock:ClockMutex<StonedunClockScope>,
    options:crate::pyramid::Options,started:i64,settings_lease:Option<crate::settings::pyramid::MutationLease>,composite:Option<super::festivalclaim_scope::StageScope>,
    composite_receipt_source:Option<(Value,Option<Value>,Option<Value>)>,
}
#[derive(Clone)]
pub(crate) struct PyramidAdmission(Arc<Held>);
impl PyramidAdmission {
    pub(crate) fn composite(&self)->Option<&super::festivalclaim_scope::StageScope>{self.0.composite.as_ref()}
    pub(crate) fn composite_receipt_source_original(&self)->Result<Option<(Value,Option<Value>,Option<Value>)>,String>{
        self.original()?;
        if self.0.composite_receipt_source.is_some()!=self.composite().is_some(){return Err("Original pyramid composite receipt origin missing".into());}
        Ok(self.0.composite_receipt_source.clone())
    }
    pub(crate) fn require_composite_event(&self,event:&Value)->Result<(),String>{
        if let Some(scope)=self.composite(){scope.current_owner()?;let expected=scope.stage().event.as_ref().ok_or("原复合祈願活动缺失")?;
            if !crate::pyramid::event_same(&expected.raw,event)||event["remain_sec"].as_u64().is_none_or(|remain|remain>u64::from(expected.remain)){return Err("原复合祈願批次已经变化".into());}}Ok(())
    }
    pub(crate) fn daily(&self)->Option<&Arc<crate::daily_complete::DailyStep>> {self.0.daily.as_ref()}
    pub(crate) fn original_options(&self)->&Value {self.0.original.options()}
    pub(crate) fn started(&self)->i64 {self.0.started}
    pub(crate) fn options(&self)->&crate::pyramid::Options {&self.0.options}
    pub(crate) fn same(&self,other:&Self)->bool {Arc::ptr_eq(&self.0,&other.0)}
    pub(crate) fn role(&self)->&Role {&self.0.role}
    pub(crate) fn account(&self)->&str {&self.0.account_name}
    pub(crate) fn channel(&self)->&str {&self.0.channel}
    pub(crate) fn nonce(&self)->SessionNonce {self.0.nonce}
    pub(crate) fn cancel(&self)->&CancellationToken {&self.0.cancel}
    pub(crate) fn journal_path(&self)->std::path::PathBuf {self.0.original.journal_path()}
    pub(crate) fn source_folder(&self)->Option<&std::path::Path> {self.0.original.source()}
    pub(crate) fn legacy_guard(&self)->Result<crate::legacy_admission::pyramid::PyramidGuard,String>{
        crate::legacy_admission::pyramid::PyramidGuard::capture(&self.0.original,&self.identity()?)
    }
    pub(crate) fn identity(&self)->Result<String,String> {
        crate::spending::identity(&self.0.account_name,&self.0.channel,self.role().rid,&self.role().server_id).map_err(|e|e.to_string())
    }
    pub(crate) fn original(&self)->Result<(),String> {
        if let Some(lease)=&self.0.settings_lease {lease.current()?;}
        self.0.original.original()?;self.0.custody.check_result_custody()?;
        if let Some(scope)=self.composite(){scope.original()?;
            if scope.stage().pyramid_options()?!=*self.options()||self.original_options()!=scope.admission().options().original_tasks().get("actclaim").unwrap_or(&Value::Null){return Err("原复合祈願设置来源变化".into());}}
        if let Some(step)=&self.0.daily {step.read_original(self.0.nonce)?;step.original_for(&self.0.account,&self.0.account_name,&self.0.channel,self.role())?;
            if step.key()!="actclaim"||step.original_parameters()?!=self.original_options()||step.parameters()?!=self.options().saved()
                ||crate::pyramid::daily_options(self.original_options())?!=*self.options().saved(){return Err("Foreign pyramid DAILY parameters".into());}}
        self.0.account.require_original(&self.0.account_name,&self.0.channel,self.role()).map_err(|e|e.to_string())
    }
    pub(crate) fn live(&self)->Result<(),String> {
        if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()
            ||self.0.generation.upgrade().is_none_or(|value|value.load(Ordering::SeqCst)!=self.0.operation_generation)
            ||self.0.live.upgrade().is_none_or(|value|!value.load(Ordering::SeqCst)) {
            return Err("Original pyramid operation ended".into());
        }
        self.0.account_lease.recheck()?;self.0.role_lease.recheck()
    }
    pub(crate) fn current(&self)->Result<(),String> {
        if let Some(scope)=self.composite(){
            if self.0.daily.is_some(){return Err("Composite Pyramid cannot borrow DAILY authority".into());}
            self.original()?;self.live()?;
            // The full parent current checks these exact protected/config bytes,
            // FileIDs, account guard/custody, aliases, source and live operation.
            // Every Actor/SQL/socket edge calls it afresh; only duplicate child
            // reads in this same synchronous invocation are removed.
            scope.current_pyramid_owner(&self.0.original,&self.0.account,&self.0.custody)?;
            return self.live();
        }
        self.original()?;if let Some(step)=&self.0.daily {step.read_current(self.0.nonce)?;}self.live()?;self.0.account.recheck().map_err(|e|e.to_string())?;
        self.0.custody.check_current()?;self.0.original.current()?;self.0.custody.check_current()?;self.live()
    }
    pub(crate) fn deadline(&self)->Result<tokio::time::Instant,Cause> {
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.deadline()
    }
    pub(crate) fn day(&self)->Result<i64,Cause> {
        Ok(self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.day())
    }
    // Called only inside the Actor's complete invocation.current bracket.
    // Keep the same native scope/role/day/nonce/epoch/deadline checks while
    // avoiding nested duplicate protected/source/account filesystem reads.
    pub(crate) fn clock_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64,control:bool,refresh:bool)->Result<(),Cause> {
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        let mut at=None;if refresh {held.clock_query_precheck(codec,nonce,role)?;}
        else if control {
            at=Some(held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?);
            }
        else {
            at=Some(held.check_result_actor(codec,nonce,role,clock,epoch)?.0.server_time()?);
            }
        if let(Some(step),Some(at))=(&self.0.daily,at){step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;}drop(held);Ok(())
    }
    /// Same scope/sample lineage, inside final's owner.current before/after.
    /// SQL and socket edges still independently call that full final check.
    pub(crate) fn control_time_after_current(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,
        clock:Option<&NativeClock>,epoch:u64)->Result<i64,Cause> {
        let mut held=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?;
        let at=held.check_control_actor(codec,nonce,role,clock,epoch)?.0.server_time()?;
        if let Some(step)=&self.0.daily {step.check_native_time(at).map_err(|_|Cause::ScopeChanged)?;}
        drop(held);Ok(at)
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
    pub(super) fn bind_pyramid(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>)->Result<PyramidAdmission,String> {
        self.bind_pyramid_owned(context,operation,execution,scope,clock,constraints,daily,None)
    }
    pub(super) fn bind_pyramid_composite(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,stage:super::festivalclaim_scope::StageScope)->Result<PyramidAdmission,String>{
        self.bind_pyramid_owned(context,operation,execution,scope,clock,constraints,None,Some(stage))
    }
    fn bind_pyramid_owned(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,
        scope:&RunScope,clock:&NativeTime,constraints:&Constraints,daily:Option<Arc<crate::daily_complete::DailyStep>>,composite:Option<super::festivalclaim_scope::StageScope>)->Result<PyramidAdmission,String>{
        self.active(operation)?;
        let role=context.selected.as_ref().ok_or("首次免费祈願 original role missing")?;
        let session=context.session.as_ref().ok_or("首次免费祈願 original Session missing")?;
        let account=context.account_guard.as_ref().ok_or("首次免费祈願 requires saved account selection")?;
        let original=match (composite.as_ref().and_then(|stage|stage.admission().workspace_source()),daily.as_ref()){
            (Some(parent),None)=>parent.capture_workspace_pyramid()?,
            (None,Some(step))=>execution.pyramid_daily_original(step)?,
            (None,None)=>execution.pyramid_original()?,
            (Some(_),Some(_))=>return Err("Composite Pyramid cannot borrow DAILY authority".into()),
        };original.current()?;
        account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let custody=account.recruit_source_custody(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
        let native=StonedunClockScope::capture(scope,clock,session,role,constraints,90).map_err(|e|e.to_string())?;
        let role_lease=context.role_lease.as_ref().ok_or("首次免费祈願 original role lease missing")?;
        let options=if let Some(stage)=&composite{stage.current(session)?;stage.require_execution(execution)?;stage.require_account(&context.account,context.channel.id(),role)?;
            if daily.is_some()||original.options()!=stage.admission().options().original_tasks().get("actclaim").unwrap_or(&Value::Null){return Err("复合祈願原始设置不符".into());}stage.stage().pyramid_options()?}
        else if let Some(step)=&daily {step.read_current(session.scope_nonce())?;step.original_for(account,&context.account,context.channel.id(),role)?;
            crate::pyramid::Options::parse(Some(step.parameters()?))?}else{crate::pyramid::Options::parse(Some(original.options()))?};
        if options.writes()&&original.source().is_none() {return Err("Original pyramid mutation source missing".into());}
        let settings_lease=if options.writes() {Some(original.mutation_lease()?)}else{None};
        // Capture these immutable inputs while the actual selected StageScope
        // is current. A later result may need to close a definitely-unsent row
        // after cancellation; it must not mint a new current source owner.
        let composite_receipt_source=composite.as_ref().map(|stage|stage.receipt_origin_source()).transpose()?;
        let held=PyramidAdmission(Arc::new(Held {original,account:account.clone(),custody,role:role.clone(),
            account_name:context.account.to_string(),channel:context.channel.id().into(),nonce:session.scope_nonce(),
            generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,
            live:Arc::downgrade(&operation.pyramid_live),cancel:operation.cancel.clone(),observer:session.observer(),
            account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,
            role_lease:role_lease.dispatch_role_witness(role.rid,&role.server_id)?,daily,clock:ClockMutex::new(native),options,started:clock.server_time_for(session,crate::run_scope::NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?,settings_lease,composite,composite_receipt_source}));
        held.current()?;self.active(operation)?;Ok(held)
    }
}
