//! Same original canonical receipt; no parallel history or settlement table.
use super::*;
use std::sync::{Arc,atomic::{AtomicU8,Ordering}};
pub(crate) const ORIGIN_KEY:&str="festivalclaim_origin_v2";
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CompositeOrigin{
    schema:u8,entry:String,identity:String,account:String,channel:String,rid:u32,server:String,
    stage:crate::festivalclaim::Stage,ordinal:usize,action:String,cycle:String,day:i64,
    source:Value,catalog:Option<Value>,overview:Option<Value>,producer_before_sha256:String,
}
impl CompositeOrigin{
    pub(in crate::receipts) fn capture(scope:&crate::login::service::festivalclaim_scope::StageScope,id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&Value)->Result<Self,String>{
        scope.current_owner()?;let(account,channel,role,ordinal)=scope.receipt_origin_identity()?;let(source,catalog,overview)=scope.receipt_origin_source()?;
        let value=Self{schema:2,entry:id.into(),identity:identity.into(),account,channel,rid:role.rid,server:role.server_id,stage:scope.stage().clone(),ordinal,action:action.key()?,cycle:cycle.into(),day,source,catalog,overview,producer_before_sha256:format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(proof(before)?.as_bytes()))};
        value.require(id,identity,action,cycle,day,before)?;Ok(value)
    }
    fn require(&self,id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&Value)->Result<(),String>{
        if self.schema!=2||self.entry!=id||self.identity!=identity||self.action!=action.key()?||self.cycle!=cycle||self.day!=day||self.ordinal>10000
            ||crate::spending::identity(&self.account,&self.channel,self.rid,&self.server).map_err(|_|error())?!=identity
            ||uuid::Uuid::parse_str(id).map_or(true,|id|id.is_nil()||id.simple().to_string()!=self.entry)
            ||self.producer_before_sha256!=format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(proof(before)?.as_bytes()))||before.get(ORIGIN_KEY).is_some(){return Err(error());}
        let options=crate::festivalclaim::Options::from_source(&self.source)?;
        if options.dry{return Err(error());}
        let phase=match self.stage.route{crate::festivalclaim::Route::Festival=>0,crate::festivalclaim::Route::Idle=>2,_=>1};
        let catalog=self.catalog.as_ref().map(crate::festivalclaim::Catalog::parse).transpose()?;
        let stages=crate::festivalclaim::Rules::bundled()?.stages(&options.phase(phase)?,catalog.as_ref(),self.overview.as_ref())?;
        if !stages.iter().any(|stage|stage==&self.stage){return Err("活动持久来源不属于原保存stage目录".into());}
        let valid=match action{
            FreeAction::FestivalClaim(target)=>target.require_stage(&self.stage).is_ok(),
            FreeAction::FestivalQuest(target)=>self.stage.route==crate::festivalclaim::Route::Festival&&before["target"]==serde_json::to_value(target).map_err(|_|error())?&&self.stage.event.as_ref().is_some_and(|event|before["target"]["camp"]==event.camp),
            FreeAction::ThemeStar(group,_)=>matches!((self.stage.route,self.stage.phase),(crate::festivalclaim::Route::Theme{group:held},crate::festivalclaim::Phase::ThemeStar)if u32::from(held)==*group),
            FreeAction::ThemeGift(group)=>matches!((self.stage.route,self.stage.phase),(crate::festivalclaim::Route::Theme{group:held},crate::festivalclaim::Phase::ThemeGift)if u32::from(held)==*group),
            FreeAction::IdleReward=>self.stage.route==crate::festivalclaim::Route::Idle,_=>false,
        };
        if !valid{return Err("活动持久来源与原typed action不符".into());}proof(before)?;Ok(())
    }
}
pub(in crate::receipts) fn verify_origin(id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&Value)->Result<bool,String>{
    let Some(raw)=before.get(ORIGIN_KEY)else{return Ok(false);};
    let origin:CompositeOrigin=serde_json::from_value(raw.clone()).map_err(|_|error())?;
    if serde_json::to_value(&origin).map_err(|_|error())?!=*raw{return Err(error());}
    let mut producer=before.clone();producer.as_object_mut().ok_or_else(error)?.remove(ORIGIN_KEY);
    origin.require(id,identity,action,cycle,day,&producer)?;Ok(true)
}
pub(crate) struct OrdinaryWriteOwner{
    journal:Journal,id:String,identity:String,action:FreeAction,day:i64,cycle:String,before:String,
    custody:crate::settings::daily_complete::ReceiptJournalCustody,wire:AtomicU8,role:std::sync::Mutex<Option<(u32,String)>>,
}
pub(crate) struct OrdinarySendLease{owner:Arc<OrdinaryWriteOwner>,db:Connection,pair:Option<crate::settings::GuildsecretCrossLock>,economic_attached:bool,helper:Option<super::helper_boundary::EconomicLease>}
impl OrdinaryWriteOwner{
    pub(in crate::receipts) fn capture(permit:&Permit)->Result<Arc<Self>,String>{
        if permit.journal.composite.is_some()||!permit.attempted||permit.finished||permit.handed_to_transport{return Err(error());}
        if let Some(aliases)=&permit.journal.role_aliases{aliases.current()?;
            let legacy_gift=if matches!(permit.action,FreeAction::GiftCode(_)){let(rid,server)=aliases.receipt_role()?;crate::legacy_giftcode::role_digest(rid,server)?==permit.identity}else{false};
            if !aliases.identities()?.contains(&permit.identity)&&!legacy_gift{return Err(error());}
        }
        let value=Arc::new(Self{journal:permit.journal.clone(),id:permit.id.clone(),identity:permit.identity.clone(),action:permit.action.clone(),day:permit.day,cycle:permit.cycle.clone(),before:permit.before.clone(),custody:crate::settings::daily_complete::ReceiptJournalCustody::capture_existing(&permit.journal.path)?,wire:AtomicU8::new(0),role:std::sync::Mutex::new(None)});
        value.current()?;Ok(value)
    }
    fn independent_reward_day(&self)->Option<i64>{
        let step=self.journal.daily.as_ref()?.step();
        let independent=match step.key() {
            "$finalizer"=>matches!(self.action,FreeAction::DailyTask(_)|FreeAction::ActivityChest(_)),
            "friendenergy"=>matches!(self.action,FreeAction::FriendGive(_)|FreeAction::FriendDraw(_)),
            _=>false,
        };
        (independent && step.identity()==self.identity && step.day().ok()==Some(self.day)
            && self.journal.helper_economic.is_some() && crate::spending::is_full_approval_active()).then_some(self.day)
    }
    fn current(&self)->Result<(),String>{
        if let Some(fence)=&self.journal.helper_economic{fence.reward_current(self.independent_reward_day())?;}
        self.current_physical()
    }
    fn current_physical(&self)->Result<(),String>{self.custody.current()?;if let Some(aliases)=&self.journal.role_aliases{aliases.current()?;}if let Some(daily)=&self.journal.daily{daily.current()?;}Ok(())}
    pub(crate) fn require_guard(&self,guard:&crate::run_scope::SendGuard)->Result<(),String>{
        let(rid,server)=guard.free_receipt_role();if rid==0||server.is_empty(){return Err(error());}let value=(rid,server.to_owned());let mut held=self.role.lock().map_err(|_|error())?;if held.as_ref().is_some_and(|old|old!=&value){return Err(error());}*held=Some(value);drop(held);
        self.current()?;if guard.service_day()!=self.day||crate::spending::server_day(guard.server_time()).map_err(|_|error())?!=self.day{return Err(error());}
        if let Some(aliases)=&self.journal.role_aliases{let(rid,server)=aliases.receipt_role()?;let(guard_rid,guard_server)=guard.free_receipt_role();if rid!=guard_rid||server!=guard_server{return Err(error());}}Ok(())
    }
    pub(crate) fn require_boundary(&self,guard:&crate::run_scope::SendGuard,codec:&Codec,command:u16,body:&[u8])->Result<(),String>{
        self.require_guard(guard)?;
        if self.wire.load(Ordering::SeqCst)!=0||command!=self.action.command()||body!=codec.encode(command,&self.action.values()?).map_err(|_|error())?{return Err(error());}
        Ok(())
    }
    pub(in crate::receipts) fn skip_receipt(&self,identity:&str,task:&str)->Option<&str>{(self.identity==identity&&self.action.task()==task).then_some(self.id.as_str())}
    pub(in crate::receipts) fn sign_day(&self)->Option<i64>{
        (self.action == FreeAction::Sign && self.cycle == "daily").then_some(self.day)
    }
    fn verify(&self,db:&Connection)->Result<(),String>{self.verify_canonical_row(db)?;self.current_physical()}
    fn verify_canonical_row(&self,db:&Connection)->Result<(),String>{
        Journal::validate_composite_schema(db)?;let actual:(String,String,String,String,i64,String,String,Option<String>)=db.query_row("SELECT identity,task,action,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",[&self.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).map_err(|_|error())?;
        if actual!=(self.identity.clone(),self.action.task().into(),self.action.key()?,self.cycle.clone(),self.day,self.before.clone(),"attempted".into(),None){return Err("普通奖励实际许可原canonical行已变化".into());}
        let before:Value=serde_json::from_str(&self.before).map_err(|_|error())?;if proof(&before)?!=self.before||verify_origin(&self.id,&self.identity,&self.action,&self.cycle,self.day,&before)?{return Err(error());}
        Ok(())
    }
    fn not_sent_result_custody(&self)->Result<(),String>{
        // A failed foreign exclusion can end the sender while its own original
        // free receipt remains writable. This proves custody, never permission
        // to send, adopt the foreign database, or confirm an unknown write.
        if self.journal.composite.is_some()||self.journal.daily.is_some()||!self.proven_not_sent(){return Err(error());}
        self.custody.current()?;
        if let Some(aliases)=&self.journal.role_aliases{
            aliases.original()?;
            let legacy_gift=if matches!(self.action,FreeAction::GiftCode(_)){let(rid,server)=aliases.receipt_role()?;crate::legacy_giftcode::role_digest(rid,server)?==self.identity}else{false};
            if !aliases.identities()?.contains(&self.identity)&&!legacy_gift{return Err(error());}
        }
        self.custody.current()
    }
    pub(in crate::receipts) fn transport_not_sent_database<T>(&self,permit:&Permit,operation:impl FnOnce(&Transaction<'_>)->Result<T,String>)->Result<T,String>{
        if !permit.attempted||!permit.handed_to_transport||permit.finished
            ||permit.journal.path!=self.journal.path||permit.id!=self.id||permit.identity!=self.identity
            ||permit.action!=self.action||permit.day!=self.day||permit.cycle!=self.cycle||permit.before!=self.before{return Err(error());}
        self.not_sent_result_custody()?;
        let mut db=Connection::open_with_flags(&self.journal.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;db.pragma_update(None,"synchronous","FULL").map_err(|_|error())?;
        self.custody.require_same_file(std::path::Path::new(db.path().ok_or_else(error)?))?;
        let tx=db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_|error())?;
        self.not_sent_result_custody()?;self.verify_canonical_row(&tx)?;Journal::validate_result_history_rows(&tx,&self.identity)?;
        let result=operation(&tx)?;self.not_sent_result_custody()?;
        tx.commit().map_err(|_|error())?;self.not_sent_result_custody()?;Ok(result)
    }
    pub(crate) fn send_lease(self:&Arc<Self>)->Result<OrdinarySendLease,String>{
        self.current()?;
        #[cfg(all(test,windows))]test_point("ordinary-before-sql",&self.journal.path);
        let pair=self.journal.cross.as_ref().map(|origin|origin.lock()).transpose()?;
        let db=Connection::open_with_flags(&self.journal.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE|rusqlite::OpenFlags::SQLITE_OPEN_URI).map_err(|_|error())?;
        db.busy_timeout(pair.as_ref().map(|pair|pair.remaining_sql()).transpose()?.unwrap_or(Duration::from_secs(5))).map_err(|_|error())?;
        if let(Some(pair),Some(fence))=(&pair,&self.journal.helper_economic){fence.prepare_guildsecret_economic(pair)?;}
        let economic_attached=pair.as_ref().map(|pair|pair.attach(&db,false)).transpose()?.unwrap_or(false);
        #[cfg(all(test,windows))]if economic_attached{if let Some(fence)=&self.journal.helper_economic{fence.guildsecret_final_sql_point();}}
        db.busy_timeout(pair.as_ref().map(|pair|pair.remaining_sql()).transpose()?.unwrap_or(Duration::from_secs(5))).map_err(|_|error())?;
        #[cfg(all(test,windows))]let guildsecret_busy=crate::economic::guildsecret_helper_sql_observer::before_begin(&db,pair.as_ref().map(|pair|pair.remaining_sql()).transpose()?.unwrap_or(Duration::from_secs(5)));
        db.execute_batch("BEGIN IMMEDIATE").map_err(|_|error())?;
        #[cfg(all(test,windows))]let _=guildsecret_busy.map(|observation|observation.acquired());
        let helper=if economic_attached{None}else{self.journal.helper_economic.as_ref().map(|fence|fence.lease()).transpose()?};
        // The actor validates under this same write transaction after draining
        // input. Scanning the immutable SQL snapshot here would repeat that work.
        Ok(OrdinarySendLease{owner:self.clone(),db,pair,economic_attached,helper})
    }
    pub(crate) fn proven_not_sent(&self)->bool{self.wire.load(Ordering::SeqCst)==0}
    pub(crate) fn enter_socket(&self,guard:&crate::run_scope::SendGuard,codec:&Codec,command:u16,body:&[u8])->Result<(),String>{
        self.require_boundary(guard,codec,command,body)?;
        self.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|error())?;
        Ok(())
    }
}
impl OrdinarySendLease{
    pub(crate) fn current(&self)->Result<(),String>{
        let result = self.validate_current();
        #[cfg(all(test,windows))]
        {
            let owner = &self.owner;
            super::blackshop_r3_sql_observer::observe("ordinary",&self.db,&owner.id,&owner.identity,&owner.action,&owner.cycle,owner.day,&owner.before,result.as_ref().err().map(String::as_str));
        }
        result
    }
    fn validate_current(&self)->Result<(),String>{if let Some(pair)=&self.pair{pair.current()?;}self.owner.verify(&self.db)?;
        if self.economic_attached{let role=self.owner.role.lock().map_err(|_|error())?.clone().ok_or("原免费发送缺少实际SendGuard角色绑定")?;crate::economic::guildsecret::check_receipt_role_pending_at(&self.db,role.0,&role.1).map_err(|e|e.to_string())?;if self.owner.independent_reward_day().is_none(){crate::economic::interstellar::check_receipt_role_pending_at(&self.db,role.0,&role.1).map_err(|e|e.to_string())?;}
            if let Some(fence)=&self.owner.journal.helper_economic{fence.reward_attached_current(&self.db,self.pair.as_ref().ok_or_else(error)?,self.owner.independent_reward_day())?;}
            else{crate::economic::helper::check_receipt_role_pending_at(&self.db,role.0,&role.1).map_err(|e|e.to_string())?;crate::economic::blackshop::check_receipt_role_pending_at(&self.db,role.0,&role.1).map_err(|e|e.to_string())?;}
        }else if let Some(lease)=&self.helper{lease.current()?;lease.blackshop_current()?;}
        let mut aliases=std::collections::BTreeSet::from([self.owner.identity.clone()]);if let Some(original)=&self.owner.journal.role_aliases{original.current()?;aliases.extend(original.identities()?.iter().cloned());}
        for identity in aliases{Journal::check_for_sender(&self.db,&identity,self.owner.action.task(),None,Some(&self.owner))?;}if let Some(pair)=&self.pair{pair.current()?;}self.owner.current_physical()
    }
}
impl Drop for OrdinarySendLease{fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}
#[cfg(all(test,windows))]thread_local!{static PARTIAL:std::cell::RefCell<Option<(u16,Box<dyn FnOnce()>)>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn partial_next(command:u16,check:Box<dyn FnOnce()>){PARTIAL.with(|slot|assert!(slot.borrow_mut().replace((command,check)).is_none()));}
#[cfg(all(test,windows))]pub(crate) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{let value=PARTIAL.with(|slot|{let mut value=slot.borrow_mut();if value.as_ref().is_some_and(|(held,_)|*held==command){value.take()}else{None}});value.map(|(_,check)|{check();bytes.len()-1})}
#[cfg(all(test,windows))]type Hook=(&'static str,Box<dyn FnOnce(&Path)>);
#[cfg(all(test,windows))]thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(&Path)>){HOOK.with(|s|assert!(s.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]pub(crate) fn test_point(point:&'static str,path:&Path){let hook=HOOK.with(|s|{let mut held=s.borrow_mut();if held.as_ref().is_some_and(|(p,_)|*p==point){held.take()}else{None}});if let Some((_,hook))=hook{hook(path);}}
