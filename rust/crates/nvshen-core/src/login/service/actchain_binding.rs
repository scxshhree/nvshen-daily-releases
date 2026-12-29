//! One saved actchain selection across every child and finalizer socket.
use super::*;use crate::{settings::{festivalclaim::Original,account_source::Custody},accounts::AccountGuard,login::lease::dispatch_read_life::LeaseWitness,assets::SessionNonce,actchain::Options};use std::sync::{Arc,Mutex,Weak};
struct Held{original:Original,options:Options,account:AccountGuard,custody:Custody,role:Role,account_name:String,channel:String,nonce:SessionNonce,generation:Weak<AtomicU64>,operation_generation:u64,live:Weak<AtomicBool>,cancel:CancellationToken,observer:crate::transport::Observer,account_lease:LeaseWitness,role_lease:LeaseWitness,day:i64,started:i64,at:tokio::time::Instant,settings:Option<crate::settings::festivalclaim::MutationSettingsLease>,legacy:Vec<(String,crate::legacy_admission::Guard)>,idle:Mutex<Weak<crate::legacy_idle::Guard>>}
#[derive(Clone)]pub(crate) struct Binding(Arc<Held>);
impl Binding{
 pub(crate) fn current(&self)->Result<(),String>{self.0.original.current()?;self.0.custody.check_current()?;self.0.account.require_original(&self.0.account_name,&self.0.channel,&self.0.role).map_err(|e|e.to_string())?;self.0.account.recheck().map_err(|e|e.to_string())?;self.0.account_lease.recheck()?;self.0.role_lease.recheck()?;if let Some(settings)=&self.0.settings{settings.current()?;}for(identity,guard)in &self.0.legacy{guard.check_task(identity,"actchain")?;}let now=self.0.started.checked_add(i64::try_from(self.0.at.elapsed().as_secs()).map_err(|_|crate::actchain::bad())?).ok_or_else(crate::actchain::bad)?;if self.0.cancel.is_cancelled()||!self.0.observer.is_connected()||self.0.generation.upgrade().is_none_or(|v|v.load(Ordering::SeqCst)!=self.0.operation_generation)||self.0.live.upgrade().is_none_or(|v|!v.load(Ordering::SeqCst))||crate::spending::server_day(now).ok()!=Some(self.0.day){return Err("原活跃一条龙角色、日或调用已结束".into());}super::super::legacy_process::ensure_absent()?;Ok(())}
 pub(crate) fn original(&self)->&Original{&self.0.original}pub(crate) fn options(&self)->&Options{&self.0.options}pub(crate) fn nonce(&self)->SessionNonce{self.0.nonce}
 pub(crate) fn role(&self)->&Role{&self.0.role}pub(crate) fn day(&self)->i64{self.0.day}
 pub(super) fn check_idle_history(&self)->Result<(),String>{
     if !self.options().writes()||self.0.legacy.is_empty()||!self.options().selected.iter().any(|key|key=="hangji"){return Err(crate::actchain::bad());}
     for(identity,guard)in &self.0.legacy{guard.check_task(identity,"hangji")?;}
     Ok(())
 }
 pub(super) fn hold_idle(&self,guard:crate::legacy_idle::Guard)->Result<Arc<crate::legacy_idle::Guard>,String>{
     self.current()?;self.check_idle_history()?;guard.check(self.role().rid,&self.role().server_id)?;
     let mut idle=self.0.idle.lock().map_err(|_|crate::actchain::bad())?;
     if idle.upgrade().is_some(){return Err(crate::actchain::bad());}
     let guard=Arc::new(guard);*idle=Arc::downgrade(&guard);Ok(guard)
 }
 fn check_idle(&self)->Result<(),String>{
     let idle=self.0.idle.lock().map_err(|_|crate::actchain::bad())?.upgrade();
     if let Some(idle)=idle{self.check_idle_history()?;idle.check_ownership(self.role().rid,&self.role().server_id)?;}
     Ok(())
 }
 pub(crate) fn check_actor(&self,nonce:SessionNonce,role:Option<&crate::transport::Packet>,clock:Option<&crate::run_scope::NativeClock>)->Result<(),crate::transport::Cause>{self.current().and_then(|_|self.check_idle()).map_err(|_|crate::transport::Cause::ScopeChanged)?;let packet=role.ok_or(crate::transport::Cause::ScopeChanged)?;let value=crate::economic_resources::complete_native_packet(crate::codec::Codec::bundled().map_err(|_|crate::transport::Cause::ScopeChanged)?,packet).map_err(|_|crate::transport::Cause::ScopeChanged)?;if nonce!=self.nonce()||packet.command!=10301||value["rid"]!=self.role().rid||value["srv_id"]!=self.role().server_id||value["name"]!=self.role().name||clock.is_some_and(|clock|clock.server_time().and_then(|time|crate::spending::server_day(time).ok())!=Some(self.day())){return Err(crate::transport::Cause::ScopeChanged);}Ok(())}
}
impl LoginService {
    pub(super) fn bind_actchain(
        &self, context: &Context, operation: &Operation,
        execution: &crate::economic_callers::ExecutionAdmission, at: i64,
    ) -> Result<Binding, String> {
        self.active(operation)?;
        let original = execution.festivalclaim_aggregate_original()?;
        original.current()?;
        let options = Options::parse(original.tasks())?;
        let role = context.selected.as_ref().ok_or("原一条龙角色缺失")?;
        let session = context.session.as_ref().ok_or("原一条龙连接缺失")?;
        let account = context.account_guard.as_ref().ok_or("一条龙需要原已保存账号")?;
        let custody = account.recruit_source_custody(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let aliases = account.reward_role_aliases(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        let mut legacy = vec![];
        let settings = if options.writes() {
            let runtime = execution.reward_admission().journal_path.with_file_name("caretaker.protected");
            for identity in aliases.identities()? {
                let guard = crate::legacy_admission::Guard::acquire_actchain(&original, identity, &runtime)?;
                legacy.push((identity.clone(), guard));
            }
            Some(original.mutation_lease()?)
        } else {
            None
        };
        let role_lease = context.role_lease.as_ref().ok_or("原一条龙角色租约缺失")?;
        let held = Binding(Arc::new(Held {
            original, options, account: account.clone(), custody, role: role.clone(),
            account_name: context.account.to_string(), channel: context.channel.id().into(),
            nonce: session.scope_nonce(), generation: Arc::downgrade(&self.generation),
            operation_generation: operation.generation, live: Arc::downgrade(&operation.festivalclaim_live),
            cancel: operation.cancel.clone(), observer: session.observer(),
            account_lease: context._account_lease.dispatch_account_witness(&context.account, context.channel)?,
            role_lease: role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            day: crate::spending::server_day(at).map_err(|e| e.to_string())?,
            started: at, at: tokio::time::Instant::now(), settings, legacy, idle: Mutex::new(Weak::new()),
        }));
        held.current()?;
        Ok(held)
    }
}
