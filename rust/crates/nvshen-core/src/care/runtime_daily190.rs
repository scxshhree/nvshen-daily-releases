//! Real DAILY reservation ownership; never reconstructed from UI evidence.
use super::*;
use crate::{accounts::AccountGuard,assets::SessionNonce,economic_callers::ExecutionAdmission,
    login::gateway::Role,login::service::RecruitNativeFacts180};
use std::collections::{BTreeMap,BTreeSet};

#[path="runtime_daily_v8.rs"]
pub(in crate::care) mod complete;
pub(crate) use complete::DailyStep;
pub(crate) use complete::dispatch_joint::DailyDispatchJoint;

struct CaretakerRun {
    store:Store,pending:Pending,digest:String,revision:String,settings_revision:String,
    roles:Mutex<BTreeMap<String,std::sync::Weak<DailyRole190>>>,
    selected:BTreeMap<String,AccountGuard>,
    plan:Box<Plan>,
}
struct ManualRun {
    legacy: crate::legacy_admission::daily_complete::DailyGuard,
    caretaker: Store,
    identity: String,
    at: i64,
    day: i64,
    nonce: SessionNonce,
}
impl ManualRun{
    fn current(&self)->Result<()>{
        self.legacy.current(&self.identity)?;
        if self.caretaker.snapshot()?.has_pending(){
            return Err("有托管预约尚未结清，未启动手动日常操作".into());
        }
        Ok(())
    }
}
enum Source190 {
    Caretaker(Box<CaretakerRun>),
    Manual(Box<ManualRun>),
}
struct Inner190 {
    source: Source190,
    execution:ExecutionAdmission,
    full:Option<complete::FullExecution>,
}
pub(crate) struct DailyExecution190(Arc<Inner190>);
pub(crate) struct DailyRole190 {
    inner:Arc<Inner190>,account:String,channel:String,role:Role,identity:String,guard:AccountGuard,
    keys:Vec<String>,state:Mutex<State190>,
    arena315:Mutex<ArenaState315>,
    guildboss:Mutex<ArenaState315>,
    native_keys315:Vec<String>,
    full:Option<complete::FullRole>,
}
enum ArenaState315 {Selected,Started {nonce:SessionNonce},Reported {nonce:Option<SessionNonce>,at:i64,complete:Option<bool>}}
enum State190 {Selected,Started {nonce:SessionNonce},Reported {nonce:Option<SessionNonce>,result:DailyResult190}}
pub(in crate::care) struct DailyResult190 {
    pub(in crate::care) identity:String,pub(in crate::care) at:i64,
    pub(in crate::care) keys:Vec<String>,pub(in crate::care) recruit_complete:Option<bool>,
    pub(in crate::care) arena_complete315:Option<bool>,
    pub(in crate::care) guildboss_complete:Option<bool>,
    pub(in crate::care) not_started:bool,
    pub(in crate::care) complete_steps:Option<Vec<complete::ReportedStep>>,
}
impl Inner190 {
    fn caretaker(&self)->Result<&CaretakerRun> {
        match &self.source { Source190::Caretaker(run)=>Ok(run), Source190::Manual(_)=>Err(error()) }
    }
    fn original_source(&self)->Result<()> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("daily.plan-original");
        match &self.source {
            Source190::Caretaker(run)=>{run.plan.daily_identities190()?;},
            Source190::Manual(run)=>run.legacy.original(&run.identity)?,
        }
        Ok(())
    }
    fn original(&self)->Result<()> {
        self.original_source()?;
        if let Some(full)=&self.full{full.original()?;}Ok(())
    }
    fn captured_at(&self)->i64{
        match &self.source {Source190::Caretaker(run)=>run.plan.captured_at(),Source190::Manual(run)=>run.at}
    }
    fn check_time(&self,at:i64)->Result<()>{
        match &self.source {
            Source190::Caretaker(run)=>run.plan.daily_time190(at),
            Source190::Manual(run) if at>=run.at&&crate::spending::server_day(at).ok()==Some(run.day)=>Ok(()),
            Source190::Manual(_)=>Err("手动日常已跨服务日或服务时间变化".into()),
        }
    }
    fn current(&self)->Result<()> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("daily.current");
        match &self.source {
            Source190::Caretaker(run)=>{
                let loaded=journal::load(&run.store)?;let pending=loaded.document.pending.as_ref().ok_or_else(error)?;
                if loaded.revision.as_deref()!=Some(&run.revision)||loaded.document.state["enabled"]!=true
                    ||pending.id!=run.pending.id||pending.digest()?!=run.digest {return Err("Original DAILY reservation stopped or changed".into());}
            }
            Source190::Manual(run)=>{
                self.execution.manual_daily_batch_journals_current()?;
                run.current()?;
            }
        }
        self.original_source()?;if let Some(full)=&self.full{full.current()?;}Ok(())
    }
}
impl Store {
    pub(crate) fn reserve_daily190(&self,expected:Option<&str>,plan:&Plan,execution:&ExecutionAdmission,
        selection:&crate::accounts::BatchSelection,check:&dyn Fn()->Result<()>,
    )->Result<(Reservation,DailyExecution190)> {
        // Keep the original source lease across commit and execution binding.
        let full=complete::FullExecution::capture(plan,execution)?;
        let reservation=self.reserve_selected_guarded(expected,plan,selection,&||{
            check()?;
            if let Some(full)=&full {full.current()?;}
            Ok(())
        })?;
        let bound=self.bind_reserved_daily190(&reservation,plan,execution,selection,full)?;
        Ok((reservation,bound))
    }

    #[cfg(test)]
    pub(crate) fn bind_daily190(&self,reservation:&Reservation,plan:&Plan,execution:&ExecutionAdmission,
        selection:&crate::accounts::BatchSelection)
        ->Result<DailyExecution190> {
        let full=complete::FullExecution::capture(plan,execution)?;
        self.bind_reserved_daily190(reservation,plan,execution,selection,full)
    }

    fn bind_reserved_daily190(&self,reservation:&Reservation,plan:&Plan,execution:&ExecutionAdmission,
        selection:&crate::accounts::BatchSelection,full:Option<complete::FullExecution>,
    )->Result<DailyExecution190> {
        if !Arc::ptr_eq(&self.owner,&reservation.owner) {return Err(error());}
        let mut bound=reservation.execution_bound.lock().map_err(|_|error())?;
        if *bound {return Err("Original DAILY reservation was already bound".into());}
        let loaded=journal::load(self)?;let pending=loaded.document.pending.as_ref().ok_or_else(error)?;
        if loaded.revision.as_deref()!=Some(reservation.revision())||loaded.document.state["enabled"]!=true
            ||pending.id!=reservation.id||pending.digest()?!=reservation.pending_digest
            ||serde_json::to_value(&pending.witness).map_err(|_|error())?!=serde_json::to_value(plan.witness()?).map_err(|_|error())? {
            return Err(error());
        }
        let (_,recomputed)=pending.plan()?;if recomputed.evidence()!=plan.evidence() {return Err(error());}
        let revision=execution.settings_revision().ok_or("Original DAILY settings revision missing")?.to_owned();
        if plan.native_complete_v8()?{plan.complete_original_v8(&execution.daily_complete_original()?)?;}
        else if plan.native_guildboss()? {execution.guildboss_caretaker_profile(&pending.witness.settings)?;}
        else if plan.native_arena315()? {execution.arena315_caretaker_profile(&pending.witness.settings)?;}
        else{execution.recruit_caretaker_profile190(&pending.witness.settings)?;}
        selection.recheck().map_err(|error|error.to_string())?;
        plan.daily_accounts190(&selection.iter().map(|(summary,_)|summary.clone()).collect::<Vec<_>>())?;
        let mut selected=BTreeMap::new();
        for (summary,account) in selection.iter() {
            let binding=account.binding.as_ref().ok_or_else(error)?;
            let identity=crate::spending::identity(&account.account,account.channel.id(),binding.rid,&binding.server_id)
                .map_err(|_|error())?;
            let guard=selection.guard_for(&summary.id).map_err(|error|error.to_string())?.ok_or_else(error)?;
            if selected.insert(identity,guard).is_some() {return Err(error());}
        }
        plan.daily_identities190()?;
        for identity in plan.daily_identities190()? {plan.daily_profile190(&identity,&pending.witness.settings)?;}
        let source=Source190::Caretaker(Box::new(CaretakerRun {store:self.clone(),pending:pending.clone(),
            digest:reservation.pending_digest.clone(),revision:reservation.revision.clone(),settings_revision:revision,
            roles:Mutex::new(BTreeMap::new()),selected,plan:Box::new(recomputed)}));
        let bound190=DailyExecution190(Arc::new(Inner190 {source,execution:execution.clone(),full}));
        bound190.0.current()?;*bound=true;Ok(bound190)
    }
}
impl DailyExecution190 {
    pub(crate) fn select(&self,guard:AccountGuard,account:&str,channel:&str,role:&Role)->Result<Arc<DailyRole190>> {
        self.0.current()?;guard.recheck().map_err(|error|error.to_string())?;
        let run=self.0.caretaker()?;
        guard.require_original(account,channel,role).map_err(|error|error.to_string())?;
        let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|error|error.to_string())?;
        if run.selected.get(&identity).is_none_or(|original|!original.same(&guard)) {
            return Err("DAILY account guard differs from the reservation selection".into());
        }
        let plan=&run.plan;
        let original=run.pending.witness.accounts.iter().find(|row|row.account==account&&row.channel.id()==channel
            && row.primary_role.as_ref().is_some_and(|binding|binding.rid==role.rid&&binding.server_id==role.server_id
                &&binding.name==role.name)).ok_or_else(error)?;
        if !original.enabled||!original.has_password {return Err(error());}
        let keys=plan.daily_keys190(&identity)?;
        let native_keys315=plan.daily_native_keys315(&identity)?;
        if native_keys315.iter().any(|key|key=="recruit") {self.0.execution.recruit_public_preflight180(&guard,account,channel,role)?;}
        if native_keys315.iter().any(|key|key=="arena") {self.0.execution.arena315_public_preflight(&guard,account,channel,role)?;}
        if native_keys315.iter().any(|key|key=="guildboss") {self.0.execution.guildboss_daily_preflight(&guard,account,channel,role)?;}
        let full=complete::FullRole::capture(plan,&identity)?;
        let owner=Arc::new(DailyRole190 {inner:self.0.clone(),account:account.into(),channel:channel.into(),role:role.clone(),
            identity:identity.clone(),guard,keys,state:Mutex::new(State190::Selected),arena315:Mutex::new(ArenaState315::Selected),guildboss:Mutex::new(ArenaState315::Selected),native_keys315,full});
        let mut roles=run.roles.lock().map_err(|_|error())?;
        if roles.contains_key(&identity) {return Err("Original DAILY role already selected".into());}
        roles.insert(identity,Arc::downgrade(&owner));Ok(owner)
    }
    pub(crate) fn settle(&self,reservation:&Reservation)->Result<Snapshot> {
        let run=self.0.caretaker()?;
        if !Arc::ptr_eq(&run.store.owner,&reservation.owner)||reservation.id!=run.pending.id
            ||reservation.pending_digest!=run.digest {return Err(error());}
        self.0.original()?;let plan=&run.plan;let roles=run.roles.lock().map_err(|_|error())?;
        let expected=plan.daily_identities190()?.into_iter().collect::<BTreeSet<_>>();
        if roles.keys().cloned().collect::<BTreeSet<_>>()!=expected {return Err("DAILY roles have not all returned original results".into());}
        let mut rows=Vec::with_capacity(roles.len());
        for weak in roles.values() {
            let role=weak.upgrade().ok_or("Original DAILY role owner ended before settlement")?;
            role.original()?;
            if let Some(full)=&role.full{
                let reports=full.reports()?;let at=reports.iter().map(|fact|fact.at).max().unwrap_or(plan.captured_at());
                rows.push(DailyResult190{identity:role.identity.clone(),at,keys:role.keys.clone(),recruit_complete:None,arena_complete315:None,guildboss_complete:None,not_started:false,complete_steps:Some(reports)});continue;
            }
            let state=role.state.lock().map_err(|_|error())?;
            let State190::Reported {result,..}=&*state else {return Err("Original DAILY result unresolved; reservation retained".into());};
            let arena=role.arena315.lock().map_err(|_|error())?;
            let (at,complete)=match &*arena {
                ArenaState315::Reported {at,complete,..}=>(*at,*complete),
                ArenaState315::Selected if !role.native_keys315.iter().any(|key|key=="arena")=>(result.at,None),
                _=>return Err("Original DAILY arena result unresolved; reservation retained".into()),
            };
            let guild=role.guildboss.lock().map_err(|_|error())?;
            let (guild_at,guild_complete)=match &*guild {
                ArenaState315::Reported {at,complete,..}=>(*at,*complete),
                ArenaState315::Selected if !role.native_keys315.iter().any(|key|key=="guildboss")=>(result.at,None),
                _=>return Err("Original DAILY guildboss result unresolved; reservation retained".into()),
            };
            rows.push(DailyResult190 {identity:result.identity.clone(),at:result.at.max(at).max(guild_at),keys:result.keys.clone(),
                recruit_complete:result.recruit_complete,arena_complete315:complete,guildboss_complete:guild_complete,
                not_started:result.not_started&&complete.is_none()&&guild_complete.is_none(),complete_steps:None});
        }
        let completion=Completion::from_native_daily190(&plan,&rows)?;
        let current=run.store.snapshot()?;
        let settled=run.store.finish_tracked(current.revision.as_deref(),reservation,completion,&run.settings_revision)?;
        for weak in roles.values(){if let Some(role)=weak.upgrade(){if let Some(full)=&role.full{full.release_terminal_owners()?;}}}
        Ok(settled)
    }
}
impl DailyRole190 {
    pub(crate) fn manual(
        execution:&ExecutionAdmission,guard:AccountGuard,account:&str,channel:&str,
        role:&Role,nonce:SessionNonce,at:i64,dispatch_refresh_diamonds:bool,
    )->Result<Arc<Self>>{
        Self::manual_remaining(execution,guard,account,channel,role,nonce,at,dispatch_refresh_diamonds,None)
    }
    pub(crate) fn manual_remaining(
        execution:&ExecutionAdmission,guard:AccountGuard,account:&str,channel:&str,
        role:&Role,nonce:SessionNonce,at:i64,dispatch_refresh_diamonds:bool,retry:Option<&[String]>,
    )->Result<Arc<Self>>{
        guard.recheck().map_err(|e|e.to_string())?;
        guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
        let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|e|e.to_string())?;
        let full_execution=complete::FullExecution::manual(execution)?;
        let legacy=crate::legacy_admission::daily_complete::DailyGuard::capture_manual(full_execution.settings(),&identity)?;
        let caretaker=Store::new(execution.reward_admission().journal_path.with_file_name("caretaker.protected"))?;
        let snapshot=caretaker.snapshot()?;
        if snapshot.has_pending(){return Err("有托管预约尚未结清，未启动手动日常操作".into());}
        let (mut fences,mut finalization_blocked)=legacy.manual_fences(&identity)?;
        let row=&snapshot.ledger.value()["roles"][&identity];
        if let Some(blocked)=row.get("daily_blocked"){
            let original=BTreeMap::<String,String>::deserialize(blocked).map_err(|_|error())?;
            fences.extend(original.into_iter().filter(|(key,_)|crate::daily_complete::profile::KEYS.contains(&key.as_str())));
        }
        finalization_blocked|=row["daily_finalization_blocked"]==true;
        let profile=crate::daily_complete::profile::Profile::manual(
            full_execution.tasks(),dispatch_refresh_diamonds,&fences,retry,finalization_blocked,
        )?;
        let keys=profile.keys().iter().chain(profile.tail()).cloned().collect::<Vec<_>>();
        if !crate::tasks::ENABLED.contains(&"actdaily")||keys.iter().any(|key|
            !crate::tasks::ENABLED.contains(&key.as_str())
            ||key!="goldtouch"&&!crate::daily_complete::BRIDGED_PRODUCERS.contains(&key.as_str())){
            return Err("手动日常有未接通的原生步骤，未启动".into());
        }
        let full=complete::FullRole::with_profile(profile,keys.iter().cloned().collect());
        let day=crate::spending::server_day(at).map_err(|e|e.to_string())?;
        let inner=Arc::new(Inner190{
            source:Source190::Manual(Box::new(ManualRun{legacy,caretaker,identity:identity.clone(),nonce,at,day})),
            execution:execution.clone(),full:Some(full_execution),
        });
        let owner=Arc::new(Self{inner,account:account.into(),channel:channel.into(),role:role.clone(),identity,
            guard,native_keys315:keys.clone(),keys,full:Some(full),state:Mutex::new(State190::Selected),
            arena315:Mutex::new(ArenaState315::Selected),guildboss:Mutex::new(ArenaState315::Selected)});
        owner.inner.current()?;owner.original()?;Ok(owner)
    }
    fn original(&self)->Result<()> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("daily.role-original");
        self.inner.original()?;
        self.original_selection()
    }
    fn original_selection(&self)->Result<()> {
        if crate::spending::identity(&self.account,&self.channel,self.role.rid,&self.role.server_id)
            .map_err(|_|error())?!=self.identity {return Err(error());}
        match &self.inner.source {
            Source190::Caretaker(run) if !run.plan.daily_role_keys_match190(&self.identity,&self.keys,&self.native_keys315)?=>return Err(error()),
            Source190::Manual(run) if run.identity!=self.identity||self.full.is_none()=>return Err(error()),
            _=>{},
        }
        self.guard.require_original(&self.account,&self.channel,&self.role).map_err(|error|error.to_string())?;
        Ok(())
    }
    pub(crate) fn keys(&self)->&[String] {&self.keys}
    pub(crate) fn native_keys315(&self)->&[String] {&self.native_keys315}
    pub(crate) fn account190(&self)->&str {&self.account}
    pub(crate) fn channel190(&self)->&str {&self.channel}
    pub(crate) fn same(&self,other:&Self)->bool {std::ptr::eq(self,other)}
    pub(crate) fn original_for(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role)
        ->Result<()> {
        self.original()?;
        if self.full.is_some(){
            self.inner.execution.daily_complete_same_origin(execution)?;
            if !self.guard.same(guard)||self.account!=account||self.channel!=channel||self.role.rid!=role.rid||self.role.server_id!=role.server_id||self.role.name!=role.name{return Err("Foreign complete DAILY original role selection".into());}return Ok(());
        }
        if self.native_keys315.iter().any(|key|key=="guildboss") {self.inner.execution.guildboss_same_origin(execution)?;}
        if self.native_keys315.iter().any(|key|key=="arena")&&!self.native_keys315.iter().any(|key|key=="recruit") {
            self.inner.execution.arena315_same_origin(execution)?;
        }else if !self.native_keys315.iter().any(|key|key=="recruit")&&self.native_keys315.iter().any(|key|key=="guildboss") {
            self.inner.execution.guildboss_same_origin(execution)?;
        }else{self.inner.execution.recruit_same_origin180(execution)?;}
        if !self.guard.same(guard)||self.account!=account||self.channel!=channel||self.role.rid!=role.rid
            ||self.role.server_id!=role.server_id||self.role.name!=role.name {return Err("Foreign DAILY original role selection".into());}
        Ok(())
    }
    pub(crate) fn current_for(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role)
        ->Result<()> {
        self.original_for(execution,guard,account,channel,role)?;self.inner.current()?;
        self.guard.recheck().map_err(|error|error.to_string())?;
        if !self.native_keys315.iter().any(|key|key=="recruit") {return Err("Original DAILY selection does not admit recruit".into());}
        execution.recruit_public_preflight180(guard,account,channel,role)
    }
    pub(crate) fn start_for(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role,
        nonce:SessionNonce,server_now:i64)->Result<()> {
        self.current_for(execution,guard,account,channel,role)?;
        self.check_native_time190(server_now)?;
        if !self.keys.iter().any(|key|key=="recruit") {return Err("Original DAILY selection does not include recruit".into());}
        let mut state=self.state.lock().map_err(|_|error())?;
        if !matches!(*state,State190::Selected) {return Err("Original DAILY role already started".into());}
        *state=State190::Started {nonce};Ok(())
    }
    pub(crate) fn read_current(&self,nonce:SessionNonce)->Result<()> {
        self.check_recruit_life(nonce)?;
        self.inner.current()?;self.guard.recheck().map_err(|error|error.to_string())?;
        self.check_recruit_life(nonce)?;
        self.read_original(nonce)
    }
    pub(crate) fn check_recruit_life(&self,nonce:SessionNonce)->Result<()> {
        self.require_complete_native_v8("recruit",nonce,false)?;
        if !matches!(*self.state.lock().map_err(|_|error())?,State190::Started {nonce:original} if original==nonce) {
            return Err("Original DAILY result consumed; no new sends".into());
        }
        Ok(())
    }
    pub(crate) fn check_native_time190(&self,server_now:i64)->Result<()> {self.original()?;self.inner.check_time(server_now)}
    pub(crate) fn read_original(&self,nonce:SessionNonce)->Result<()> {
        self.require_complete_native_v8("recruit",nonce,true)?;
        self.original()?;
        let state=self.state.lock().map_err(|_|error())?;
        if !matches!(&*state,State190::Started {nonce:original} if *original==nonce)
            && !matches!(&*state,State190::Reported {nonce:Some(original),..} if *original==nonce) {
            return Err("Original DAILY Session changed or result already consumed".into());
        }
        Ok(())
    }
    pub(crate) fn report(&self,facts:&RecruitNativeFacts180)->Result<()> {
        facts.require_daily_owner190(self)?;
        if facts.pending() {return Err("Original recruit write unresolved; DAILY reservation retained".into());}
        let at=facts.recorded_at190()?;self.check_native_time190(at)?;
        let mut state=self.state.lock().map_err(|_|error())?;
        let nonce=match *state {State190::Started {nonce}=>nonce,_=>return Err("Original DAILY result already returned or never started".into())};
        let complete=facts.completed()&&facts.daily_quest_complete();
        *state=State190::Reported {nonce:Some(nonce),result:DailyResult190 {identity:self.identity.clone(),at,keys:self.keys.clone(),
            recruit_complete:Some(complete),arena_complete315:None,guildboss_complete:None,not_started:false,complete_steps:None}};Ok(())
    }
    pub(crate) fn not_started(&self)->Result<()> {
        self.original()?;let mut state=self.state.lock().map_err(|_|error())?;
        if !matches!(*state,State190::Selected) {return Err("Started DAILY role cannot become unstarted".into());}
        *state=State190::Reported {nonce:None,result:DailyResult190 {identity:self.identity.clone(),at:self.inner.captured_at(),keys:self.keys.clone(),
            recruit_complete:None,arena_complete315:None,guildboss_complete:None,not_started:true,complete_steps:None}};Ok(())
    }
    pub(crate) fn finish_unstarted315(&self)->Result<()> {
        self.original()?;self.finish_unstarted_complete_v8()?;
        let mut state=self.state.lock().map_err(|_|error())?;
        let mut arena=self.arena315.lock().map_err(|_|error())?;
        let mut guild=self.guildboss.lock().map_err(|_|error())?;
        if matches!(*state,State190::Started {..})||matches!(*arena,ArenaState315::Started {..})||matches!(*guild,ArenaState315::Started {..}) {
            return Err("Started DAILY operation remains unresolved".into());
        }
        let at=self.inner.captured_at();
        if matches!(*state,State190::Selected) {
            *state=State190::Reported {nonce:None,result:DailyResult190 {identity:self.identity.clone(),at,keys:self.keys.clone(),
                recruit_complete:None,arena_complete315:None,guildboss_complete:None,not_started:true,complete_steps:None}};
        }
        if matches!(*arena,ArenaState315::Selected) {*arena=ArenaState315::Reported {nonce:None,at,complete:None};}
        if matches!(*guild,ArenaState315::Selected) {*guild=ArenaState315::Reported {nonce:None,at,complete:None};}
        Ok(())
    }
    pub(crate) fn current_for_guildboss(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role)->Result<()> {
        self.original_for(execution,guard,account,channel,role)?;self.inner.current()?;
        self.guard.recheck().map_err(|error|error.to_string())?;
        if !self.native_keys315.iter().any(|key|key=="guildboss") {return Err("Original DAILY selection does not admit arena".into());}
        execution.guildboss_daily_preflight(guard,account,channel,role)
    }
    pub(crate) fn start_guildboss(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role,
        nonce:SessionNonce,at:i64)->Result<()> {
        self.current_for_guildboss(execution,guard,account,channel,role)?;self.check_native_time190(at)?;
        let mut state=self.guildboss.lock().map_err(|_|error())?;
        if !matches!(*state,ArenaState315::Selected) {return Err("Original DAILY guildboss step already started".into());}
        *state=ArenaState315::Started {nonce};Ok(())
    }
    pub(crate) fn read_original_guildboss(&self,nonce:SessionNonce)->Result<()> {
        self.require_complete_native_v8("guildboss",nonce,true)?;
        self.original()?;
        let state=self.guildboss.lock().map_err(|_|error())?;
        if !matches!(&*state,ArenaState315::Started {nonce:original} if *original==nonce)
            &&!matches!(&*state,ArenaState315::Reported {nonce:Some(original),..} if *original==nonce) {
            return Err("Original DAILY guildboss Session changed or step unstarted".into());
        }
        Ok(())
    }
    pub(crate) fn read_current_guildboss(&self,nonce:SessionNonce)->Result<()> {
        self.require_complete_native_v8("guildboss",nonce,false)?;
        self.inner.current()?;self.guard.recheck().map_err(|error|error.to_string())?;
        if !matches!(*self.guildboss.lock().map_err(|_|error())?,ArenaState315::Started {nonce:original} if original==nonce) {
            return Err("Original DAILY guildboss result consumed; no new sends".into());
        }
        self.read_original_guildboss(nonce)
    }
    pub(crate) fn report_guildboss(&self,facts:&crate::login::service::GuildbossNativeFacts)->Result<()> {
        facts.require_daily_owner(self)?;
        if facts.pending() {return Err("Original guildboss write unresolved; DAILY reservation retained".into());}
        let at=facts.recorded_at();self.check_native_time190(at)?;
        let mut state=self.guildboss.lock().map_err(|_|error())?;
        let nonce=match *state {ArenaState315::Started {nonce}=>nonce,_=>return Err("Original DAILY guildboss result already returned or unstarted".into())};
        *state=ArenaState315::Reported {nonce:Some(nonce),at,complete:Some(facts.daily_complete())};Ok(())
    }
    pub(crate) fn current_for_arena315(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role)->Result<()> {
        self.original_for(execution,guard,account,channel,role)?;self.inner.current()?;
        self.guard.recheck().map_err(|error|error.to_string())?;
        if !self.native_keys315.iter().any(|key|key=="arena") {return Err("Original DAILY selection does not admit arena".into());}
        execution.arena315_public_preflight(guard,account,channel,role)
    }
    pub(crate) fn start_arena315(&self,execution:&ExecutionAdmission,guard:&AccountGuard,account:&str,channel:&str,role:&Role,
        nonce:SessionNonce,at:i64)->Result<()> {
        self.current_for_arena315(execution,guard,account,channel,role)?;self.check_native_time190(at)?;
        let mut state=self.arena315.lock().map_err(|_|error())?;
        if !matches!(*state,ArenaState315::Selected) {return Err("Original DAILY arena step already started".into());}
        *state=ArenaState315::Started {nonce};Ok(())
    }
    pub(crate) fn read_original_arena315(&self,nonce:SessionNonce)->Result<()> {
        self.require_complete_native_v8("arena",nonce,true)?;
        self.original()?;
        let state=self.arena315.lock().map_err(|_|error())?;
        if !matches!(&*state,ArenaState315::Started {nonce:original} if *original==nonce)
            &&!matches!(&*state,ArenaState315::Reported {nonce:Some(original),..} if *original==nonce) {
            return Err("Original DAILY arena Session changed or step unstarted".into());
        }
        Ok(())
    }
    pub(crate) fn read_current_arena315(&self,nonce:SessionNonce)->Result<()> {
        self.require_complete_native_v8("arena",nonce,false)?;
        self.inner.current()?;self.guard.recheck().map_err(|error|error.to_string())?;
        if !matches!(*self.arena315.lock().map_err(|_|error())?,ArenaState315::Started {nonce:original} if original==nonce) {
            return Err("Original DAILY arena result consumed; no new sends".into());
        }
        self.read_original_arena315(nonce)
    }
    pub(crate) fn report_arena315(&self,facts:&crate::login::service::ArenaNativeFacts315)->Result<()> {
        facts.require_daily_owner(self)?;
        if facts.pending() {return Err("Original arena write unresolved; DAILY reservation retained".into());}
        let at=facts.recorded_at();self.check_native_time190(at)?;
        let mut state=self.arena315.lock().map_err(|_|error())?;
        let nonce=match *state {ArenaState315::Started {nonce}=>nonce,_=>return Err("Original DAILY arena result already returned or unstarted".into())};
        *state=ArenaState315::Reported {nonce:Some(nonce),at,complete:Some(facts.daily_complete())};Ok(())
    }
}
