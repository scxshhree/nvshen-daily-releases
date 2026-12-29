//! One original V8 reservation may hold only the normalized dispatch→hangji pair.
//! Neither this owner nor its pure Profile creates a native dispatch permit.
use super::*;

pub(crate) struct DailyDispatchJoint{
    dispatch:Arc<DailyStep>,hangji:Option<Arc<DailyStep>>,
    saved_bound:std::sync::atomic::AtomicBool,
    invocation_started:std::sync::atomic::AtomicBool,
    receipts:Arc<crate::settings::daily_complete::FreeJournalCustody>,
    // One original physical pair belongs to this joint invocation. Its held
    // legacy idle lock and both real producers clone this same Arc witness.
    journal:crate::receipts::Journal,
    idle_lock:Mutex<Option<Arc<crate::legacy_idle::Guard>>>,
}
impl DailyDispatchJoint{
    pub(crate) fn dispatch(&self)->&Arc<DailyStep>{&self.dispatch}
    pub(crate) fn receipt_custody(&self)->Result<Arc<crate::settings::daily_complete::FreeJournalCustody>>{self.original()?;Ok(self.receipts.clone())}
    pub(crate) fn receipt_journal(&self)->Result<crate::receipts::Journal>{
        self.original()?;self.receipts.current()?;Ok(self.journal.clone())
    }
    pub(crate) fn hangji_current(&self,nonce:SessionNonce)->Result<()>{
        self.original()?;self.receipts.current()?;let idle=self.hangji.as_ref().ok_or("Original joint has no selected hangji step")?;
        let full=self.dispatch.role.full.as_ref().ok_or_else(error)?;let states=full.states.lock().map_err(|_|error())?;
        if !matches!(states.get("dispatch"),Some(StateV8::Reported{result,..})if !matches!(result.disposition,crate::daily_complete::StepDisposition::HistoricalFence|crate::daily_complete::StepDisposition::NotStarted)){return Err("Original dispatch terminal must be reported before independent hangji".into());}
        drop(states);idle.read_current(nonce)
    }
    // Both methods retain the same OS lock object but perform fresh current
    // checks. Distinct Step and receipt facts still execute independently.
    fn original_idle_lock(&self)->Result<Arc<crate::legacy_idle::Guard>>{
        self.original()?;let execution=&self.dispatch.role.inner.execution;
        let original=execution.daily_complete_original()?;let source=original.source().ok_or_else(error)?;
        let mut held=self.idle_lock.lock().map_err(|_|error())?;
        if let Some(lock)=held.as_ref(){lock.check(self.dispatch.rid(),self.dispatch.server())?;return Ok(lock.clone());}
        let lock=Arc::new(crate::legacy_idle::Guard::acquire(source,self.dispatch.rid(),self.dispatch.server(),self.journal.clone(),self.dispatch.identity())?);
        lock.check(self.dispatch.rid(),self.dispatch.server())?;*held=Some(lock.clone());Ok(lock)
    }
    pub(crate) fn dispatch_idle_lock(&self)->Result<Arc<crate::legacy_idle::Guard>>{
        self.current(self.dispatch.nonce())?;self.original_idle_lock()
    }
    pub(crate) fn independent_idle_lock(&self)->Result<Arc<crate::legacy_idle::Guard>>{
        self.hangji_current(self.dispatch.nonce())?;self.original_idle_lock()
    }
    pub(crate) fn hangji(&self)->Option<&Arc<DailyStep>>{self.hangji.as_ref()}
    pub(crate) fn same(&self,other:&Self)->bool{
        Arc::ptr_eq(&self.dispatch,&other.dispatch)&&match(&self.hangji,&other.hangji){
            (None,None)=>true,(Some(one),Some(two))=>Arc::ptr_eq(one,two),_=>false,
        }
    }
    pub(crate) fn original(&self)->Result<()>{
        if self.dispatch.key!="dispatch"||!self.dispatch.qualified{return Err(error());}
        self.dispatch.read_original(self.dispatch.nonce)?;self.receipts.original()?;
        if self.journal.path_for_daily()!=self.receipts.path(){return Err("Original joint receipt journal path changed".into());}
        let full=self.dispatch.role.full.as_ref().ok_or_else(error)?;
        let position=full.order.iter().position(|key|key=="dispatch").ok_or_else(error)?;
        let adjacent=full.order.get(position+1).is_some_and(|key|key=="hangji");
        if adjacent!=self.hangji.is_some(){return Err("Original joint DAILY range changed".into());}
        if let Some(idle)=&self.hangji{
            if idle.key!="hangji"||!self.dispatch.same_role_step(idle)
                ||idle.nonce!=self.dispatch.nonce||!idle.qualified||!self.dispatch.qualified
            {return Err("Foreign DAILY joint account, role, nonce or qualification".into());}
            idle.read_original(self.dispatch.nonce)?;
        }
        // The same original lock stays held until the real batch settlement
        // releases terminal owners. Its own new Rust pending must not erase a
        // confirmed dispatch prefix, while any old-client receipt/nonce change
        // invalidates this retained joint history before whole-batch reporting.
        if let Some(lock)=self.idle_lock.lock().map_err(|_|error())?.as_ref(){lock.check_ownership(self.dispatch.rid(),self.dispatch.server())?;}
        Ok(())
    }
    pub(crate) fn current(&self,nonce:SessionNonce)->Result<()>{
        self.original()?;self.receipts.current()?;self.dispatch.read_current(nonce)?;
        if let Some(idle)=&self.hangji{idle.read_current(nonce)?;}Ok(())
    }
    pub(crate) fn profile(&self)->Result<&Profile>{self.original()?;Ok(&self.dispatch.role.full.as_ref().ok_or_else(error)?.profile)}
    pub(crate) fn account_send_permit(&self)->Result<crate::accounts::SendPermit>{
        self.current(self.dispatch.nonce)?;self.dispatch.account_send_permit()
    }
    pub(crate) fn bind_saved_once(&self)->Result<()>{
        self.current(self.dispatch.nonce)?;
        self.saved_bound.compare_exchange(false,true,std::sync::atomic::Ordering::SeqCst,std::sync::atomic::Ordering::SeqCst)
            .map_err(|_|"Original DAILY dispatch range already has a saved selection".to_owned())?;Ok(())
    }
    pub(crate) fn check_native_time(&self,at:i64)->Result<()>{
        self.original()?;self.dispatch.check_native_time(at)?;
        if let Some(idle)=&self.hangji{idle.check_native_time(at)?;}Ok(())
    }
    pub(crate) fn start_native_once(&self)->Result<()>{
        self.current(self.dispatch.nonce)?;
        if !self.saved_bound.load(std::sync::atomic::Ordering::SeqCst){return Err("Original joint dispatch has no saved selection".into());}
        self.invocation_started.compare_exchange(false,true,std::sync::atomic::Ordering::SeqCst,std::sync::atomic::Ordering::SeqCst)
            .map_err(|_|"Original joint dispatch native invocation already started".to_owned())?;Ok(())
    }
    pub(crate) fn require_native_started(&self)->Result<()>{
        self.original()?;
        if !self.invocation_started.load(std::sync::atomic::Ordering::SeqCst){return Err("Original joint dispatch native invocation was not started".into());}Ok(())
    }
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<()>{
        self.original()?;
        if !self.dispatch.same(step)&&self.hangji.as_ref().is_none_or(|idle|!idle.same(step)){
            return Err("Native dispatch or idle result belongs to another original DAILY step".into());
        }Ok(())
    }
}

impl DailyStep{
    pub(crate) fn standalone_idle_lock_v8(&self,original_journal:&crate::receipts::Journal)->Result<Arc<crate::legacy_idle::Guard>>{
        self.read_current(self.nonce)?;
        if self.key!="hangji"||!self.qualified{return Err("Only the original qualified hangji Step may acquire its idle lock".into());}
        let execution=&self.role.inner.execution;let original=execution.daily_complete_original()?;
        if original.reward_journal_path()!=execution.reward_admission().journal_path{return Err("Original DAILY reward journal is outside its protected Store directory".into());}
        let source=original.source().ok_or_else(error)?;if original_journal.path_for_daily()!=execution.reward_admission().journal_path{return Err("Original standalone idle journal differs from its producer".into());}let journal=original_journal.clone();
        let lock=Arc::new(crate::legacy_idle::Guard::acquire(source,self.rid(),self.server(),journal,self.identity())?);
        self.read_current(self.nonce)?;lock.check(self.rid(),self.server())?;Ok(lock)
    }

    pub(crate) fn begin_dispatch_joint_v8(self:&Arc<Self>,execution:&ExecutionAdmission,guard:&AccountGuard,
        account:&str,channel:&str,role:&Role,session:&Session,clock:&NativeTime)->Result<Arc<DailyDispatchJoint>>{
        self.original_for(guard,account,channel,role)?;self.require_execution_origin(execution)?;
        self.read_current(session.scope_nonce())?;
        if self.key!="dispatch"||!self.qualified{return Err("Unqualified DAILY step cannot open a joint native range".into());}
        let at=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
        self.check_native_time(at)?;self.account_lease.recheck()?;self.role_lease.recheck()?;
        let full=self.role.full.as_ref().ok_or_else(error)?;
        let position=full.order.iter().position(|key|key=="dispatch").ok_or_else(error)?;
        let adjacent=full.order.get(position+1).is_some_and(|key|key=="hangji");
        if adjacent&&!full.qualified.contains("hangji"){return Err("Unqualified adjacent idle step cannot acquire a sender".into());}
        let idle_legacy=if adjacent{
            // Keep the actual hangji legacy fence separate from the dispatch
            // fence, sharing only the original saved selection and reservation.
            let original=execution.daily_complete_original()?;
            Some(crate::legacy_admission::daily_complete::DailyGuard::capture(
                &original,self.identity(),"hangji")?)
        }else{None};
        self.read_current(session.scope_nonce())?;
        let mut states=full.states.lock().map_err(|_|error())?;
        full.preceding("dispatch",&states)?;
        if !matches!(states.get("dispatch"),Some(StateV8::Started{nonce,id})if *nonce==self.nonce&&*id==self.id)
            ||adjacent&&!matches!(states.get("hangji"),Some(StateV8::Selected)){
            return Err("Original dispatch range was consumed or adjacent idle already started".into());
        }
        if full.dispatch_joint_bound.compare_exchange(false,true,std::sync::atomic::Ordering::SeqCst,std::sync::atomic::Ordering::SeqCst).is_err(){
            return Err("Original DAILY dispatch reservation was already bound to a native invocation".into());
        }
        let hangji=if let Some(legacy)=idle_legacy{
            let id=uuid::Uuid::new_v4();states.insert("hangji".into(),StateV8::Started{nonce:self.nonce,id});
            Some(Arc::new(DailyStep{role:self.role.clone(),key:"hangji".into(),id,nonce:self.nonce,started:at,qualified:true,
                account_source:self.account_source.clone(),legacy,account_lease:self.account_lease.clone(),role_lease:self.role_lease.clone(),
                cancel:self.cancel.clone(),observer:session.observer(),_native:clock.clone()}))
        }else{None};
        drop(states);
        if execution.daily_complete_original()?.reward_journal_path()!=execution.reward_admission().journal_path{return Err("Original DAILY reward journal is outside its protected Store directory".into());}
        let receipts=Arc::new(crate::settings::daily_complete::FreeJournalCustody::capture(&execution.reward_admission().journal_path)?);
        let journal=crate::receipts::Journal::new(&execution.reward_admission().journal_path).with_guildsecret_cross(execution.reward_admission().legacy_source.as_deref())?;
        let joint=Arc::new(DailyDispatchJoint{dispatch:self.clone(),hangji,receipts,journal,idle_lock:Mutex::new(None),saved_bound:std::sync::atomic::AtomicBool::new(false),invocation_started:std::sync::atomic::AtomicBool::new(false)});joint.current(session.scope_nonce())?;Ok(joint)
    }
}
