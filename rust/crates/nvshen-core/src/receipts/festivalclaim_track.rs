//! Canonical free-receipt transitions of one real saved-account composite stage.
//! The track cannot authorize a sender. Completion never comes from a Summary.
use super::*;
use crate::login::service::festivalclaim_scope::StageScope;
use std::sync::{Arc,Mutex};
#[derive(Clone,Debug,PartialEq,Eq)]
struct Entry{id:String,identity:String,action:String,task:String,cycle:String,day:i64,before:String,state:String,after:Option<String>,counted:bool}
#[derive(Clone)]struct NativeRead{sequence:u64,command:u16,body:Vec<u8>,data:Value,at:std::time::Instant}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum CompositeOutcome{Complete,Preview,ConfiguredNoAction,Deferred,ReadFailed,ExplicitRejection}
pub(crate) struct CompositeTrack{
    cross:Mutex<Option<Arc<crate::settings::GuildsecretCrossOrigin>>>,scope:StageScope,path:PathBuf,custody:crate::settings::daily_complete::FreeJournalCustody,
    helper_economic:Option<Arc<super::helper_boundary::EconomicFence>>,
    entries:Mutex<std::collections::BTreeMap<String,Entry>>,reads:Mutex<Vec<NativeRead>>,at:Mutex<i64>,
    historical:std::sync::atomic::AtomicBool,poisoned:std::sync::atomic::AtomicBool,
    control:Mutex<Option<bool>>,remaining:Mutex<u32>,
    owners:Mutex<std::collections::BTreeMap<String,Arc<CompositeWriteOwner>>>,selected:Mutex<Option<crate::festivalclaim::ClaimTarget>>,inventory:Mutex<Option<crate::festivalclaim::Inventory>>,
}
pub(crate) struct CompositeReceiptFacts{track:Arc<CompositeTrack>,entries:Vec<Entry>,reads:Vec<NativeRead>,at:i64,outcome:CompositeOutcome,remaining:u32,confirmed:usize}
pub(crate) struct CompositePrefix{track:Arc<CompositeTrack>,entries:Vec<Entry>}
impl CompositePrefix{
    pub(crate) fn count(&self,scope:&StageScope)->Result<usize,String>{
        if !self.track.scope.same(scope){return Err("外来活动已确认前缀".into());}self.track.verify_entries(&self.entries)?;
        if self.entries.iter().any(|row|row.state!="confirmed"){return Err(error());}Ok(self.entries.iter().filter(|row|row.counted).count())
    }
}
impl CompositeTrack{
    pub(crate) fn work_succeeded(&self)->Result<bool,String>{self.original()?;self.control.lock().map_err(|_|error())?.ok_or("原实际producer未返回封闭状态".into())}
    pub(crate) fn fail_closed(&self){match self.control.lock(){Ok(mut value)=>*value=Some(false),Err(_)=>{self.poisoned.store(true,std::sync::atomic::Ordering::SeqCst);}}}
    pub(crate) fn confirmed_prefix(self:&Arc<Self>)->Result<CompositePrefix,String>{
        self.original()?;let entries=self.entries.lock().map_err(|_|error())?.values().filter(|row|row.state=="confirmed").cloned().collect::<Vec<_>>();
        self.verify_entries(&entries)?;Ok(CompositePrefix{track:self.clone(),entries})
    }
    pub(crate) fn capture(scope:StageScope,path:&Path,session:&Session,at:i64)->Result<Arc<Self>,String>{
        scope.current(session)?;if !path.is_absolute()||path.file_name().and_then(|name|name.to_str())!=Some("free-rewards-v1.sqlite3"){return Err(error());}
        crate::spending::server_day(at).map_err(|cause|cause.to_string())?;
        let custody=crate::settings::daily_complete::FreeJournalCustody::capture(path)?;
        let helper_economic=scope.admission().source().map(|source|super::helper_boundary::EconomicFence::capture(source,scope.admission().aliases().clone())).transpose()?;
        let value=Arc::new(Self{cross:Mutex::new(None),scope,path:path.into(),custody,helper_economic,entries:Mutex::new(Default::default()),reads:Mutex::new(Vec::new()),at:Mutex::new(at),historical:std::sync::atomic::AtomicBool::new(false),poisoned:std::sync::atomic::AtomicBool::new(false),control:Mutex::new(None),remaining:Mutex::new(0),owners:Mutex::new(Default::default()),selected:Mutex::new(None),inventory:Mutex::new(None)});
        value.current()?;Ok(value)
    }
    pub(crate) fn scope(&self)->&StageScope{&self.scope}
    pub(crate) fn current(&self)->Result<(),String>{self.current_physical()?;
        if let Some(fence)=&self.helper_economic{fence.blackshop_current()?;}self.custody.current()}
    pub(super) fn current_physical(&self)->Result<(),String>{self.scope.current_owner()?;self.custody.current()}
    pub(crate) fn original(&self)->Result<(),String>{self.scope.original()?;self.custody.original()}
    pub(super) fn ensure_present(&self)->Result<(),String>{self.current()?;self.custody.ensure_present()?;self.current()}
    pub(super) fn historical_failure(&self){self.historical.store(true,std::sync::atomic::Ordering::SeqCst);}
    fn allowed(&self,action:&FreeAction)->Result<bool,String>{
        if action.task()!=self.scope.canonical_task(){return Err("奖励收据不属于原活动总领奖步骤".into());}
        match action{
            FreeAction::FestivalClaim(target)=>{target.require_stage(self.scope.stage())?;Ok(!target.setup())},
            FreeAction::FestivalQuest(_)=>{if self.scope.canonical_task()!="festival"{return Err(error());}Ok(true)},
            FreeAction::ThemeStar(group,_)|FreeAction::ThemeGift(group)=>{if !matches!(self.scope.stage().route,crate::festivalclaim::Route::Theme{group:held}if u32::from(held)==*group){return Err(error());}
                let correct=matches!((action,self.scope.stage().phase),(FreeAction::ThemeStar(..),crate::festivalclaim::Phase::ThemeStar)|(FreeAction::ThemeGift(..),crate::festivalclaim::Phase::ThemeGift));if !correct{return Err(error());}Ok(true)},
            FreeAction::IdleReward=>Ok(true),_=>Err("非复合活动的真实奖励许可".into()),
        }
    }
    pub(super) fn reserve_committed(self:&Arc<Self>,id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&str)->Result<(),String>{
        self.original()?;let counted=self.allowed(action)?;
        if identity!=self.scope.identity()?||crate::spending::server_day(*self.at.lock().map_err(|_|error())?).map_err(|cause|cause.to_string())?!=day{return Err(error());}
        let entry=Entry{id:id.into(),identity:identity.into(),action:action.key()?,task:action.task().into(),cycle:cycle.into(),day,before:before.into(),state:"reserved".into(),after:None,counted};
        if self.entries.lock().map_err(|_|error())?.insert(id.into(),entry.clone()).is_some(){return Err(error());}
        self.make_owner(&entry,action)?;Ok(())
    }
    pub(super) fn transition_committed(&self,id:&str,from:&str,to:&str,after:Option<String>)->Result<(),String>{
        self.original()?;let mut entries=self.entries.lock().map_err(|_|error())?;let entry=entries.get_mut(id).ok_or_else(error)?;
        if entry.state!=from||!matches!(to,"attempted"|"confirmed"|"not_sent"|"rejected"){return Err(error());}entry.state=to.into();entry.after=after;
        if to!="attempted"{let owner=self.owner_for_entry(id)?;self.scope.release_owner(&owner)?;}Ok(())
    }
    pub(crate) fn observe(&self,codec:&Codec,packet:&Packet)->Result<(),String>{
        self.current()?;
        let mut reads=self.reads.lock().map_err(|_|error())?;
        Self::record_packet(codec,&mut reads,packet)
    }
    pub(crate) fn observe_collection(&self,codec:&Codec,window:&crate::transport::festivalclaim_read::CompletedReadWindow)->Result<(),String>{
        self.current()?;
        window.require_scope(&self.scope)?;
        if !matches!(window.command(),10500..=10503|10300){return Err(error());}
        // These packets already belong to one closed read on this Actor.
        // Recheck live custody on both sides of the whole synchronous window.
        {
            let mut reads=self.reads.lock().map_err(|_|error())?;
            for packet in window.packets(){Self::record_packet(codec,&mut reads,packet)?;}
        }
        self.current()
    }
    fn record_packet(codec:&Codec,reads:&mut Vec<NativeRead>,packet:&Packet)->Result<(),String>{
        crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
        if let Some(old)=reads.iter().find(|read|read.sequence==packet.sequence){return if old.command==packet.command&&old.body==packet.body.as_ref()&&packet.data.as_ref()==Some(&old.data){Ok(())}else{Err(error())};}
        if reads.len()>=8192{return Err(error());}
        reads.push(NativeRead{sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or_else(error)?,at:std::time::Instant::now()});Ok(())
    }
    pub(crate) fn observe_time(&self,at:i64)->Result<(),String>{
        self.current()?;let mut previous=self.at.lock().map_err(|_|error())?;
        if at<*previous||crate::spending::server_day(at).ok()!=crate::spending::server_day(*previous).ok(){return Err(error());}*previous=at;Ok(())
    }
    /// Called only from the actual producer's private Rust work exit.
    pub(crate) fn end_control(&self,key:&str,succeeded:bool){
        let result=(||{self.original()?;if key!=self.scope.canonical_task(){return Err(error());}
            let mut control=self.control.lock().map_err(|_|error())?;if control.is_some(){return Err(error());}*control=Some(succeeded);Ok::<_,String>(())})();
        if result.is_err(){self.poisoned.store(true,std::sync::atomic::Ordering::SeqCst);}
    }
    pub(crate) fn set_remaining(&self,key:&str,count:usize)->Result<(),String>{
        self.original()?;if key!=self.scope.canonical_task(){return Err(error());}*self.remaining.lock().map_err(|_|error())?=u32::try_from(count).map_err(|_|error())?;Ok(())
    }
    fn verify_entries(&self,entries:&[Entry])->Result<(),String>{
        self.original()?;self.custody.current()?;if entries.is_empty(){return Ok(());}
        let db=Connection::open_with_flags(&self.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;
        for expected in entries{
            let actual=db.query_row("SELECT identity,action,task,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",[&expected.id],|row|Ok(Entry{id:expected.id.clone(),identity:row.get(0)?,action:row.get(1)?,task:row.get(2)?,cycle:row.get(3)?,day:row.get(4)?,before:row.get(5)?,state:row.get(6)?,after:row.get(7)?,counted:expected.counted})).map_err(|_|error())?;
            if &actual!=expected{return Err("原活动总领奖canonical收据行变化".into());}
        }drop(db);self.custody.current()?;self.original()
    }
    pub(crate) fn close(self:&Arc<Self>,preview:bool,configured_no_action:bool,deferred:bool)->Result<CompositeReceiptFacts,String>{
        self.original()?;if self.poisoned.load(std::sync::atomic::Ordering::SeqCst){return Err(error());}
        let success=self.control.lock().map_err(|_|error())?.ok_or("原实际活动生产者未返回封闭终态")?;
        let entries=self.entries.lock().map_err(|_|error())?.values().cloned().collect::<Vec<_>>();self.verify_entries(&entries)?;
        if self.historical.load(std::sync::atomic::Ordering::SeqCst)||entries.iter().any(|row|matches!(row.state.as_str(),"reserved"|"attempted")){return Err("原活动总领奖存在未确认结果，保持原待核实收据".into());}
        let remaining=*self.remaining.lock().map_err(|_|error())?;let confirmed=entries.iter().filter(|row|row.state=="confirmed"&&row.counted).count();
        let outcome=if !success{if entries.iter().any(|row|row.state=="rejected"){CompositeOutcome::ExplicitRejection}else{CompositeOutcome::ReadFailed}}
            else if preview{CompositeOutcome::Preview}else if configured_no_action{CompositeOutcome::ConfiguredNoAction}else if deferred||remaining>0{CompositeOutcome::Deferred}else{CompositeOutcome::Complete};
        Ok(CompositeReceiptFacts{track:self.clone(),entries,reads:self.reads.lock().map_err(|_|error())?.clone(),at:*self.at.lock().map_err(|_|error())?,outcome,remaining,confirmed})
    }
}
#[path="festivalclaim_owner.rs"]
mod owner;
pub(crate) use owner::{CompositeWriteOwner,CompositeSendLease};
#[cfg(all(test,windows))]
#[path="festivalclaim_test_hooks.rs"]
pub(crate) mod test_hooks;
impl CompositeReceiptFacts{
    pub(crate) fn may_finish_dynamic(&self)->bool{
        self.track.scope.stage().event.is_some()&&self.track.scope.stage().route!=crate::festivalclaim::Route::Festival
            &&self.track.scope.stage().route!=crate::festivalclaim::Route::Pyramid
            &&matches!(self.outcome,CompositeOutcome::ReadFailed|CompositeOutcome::ExplicitRejection)
    }
    pub(crate) fn require_scope(&self,scope:&StageScope)->Result<(),String>{
        if !self.track.scope.same(scope){return Err("外来活动总领奖实际事实".into());}self.track.verify_entries(&self.entries)?;
        let codec=Codec::bundled().map_err(|_|error())?;for read in &self.reads{let packet=Packet{sequence:read.sequence,command:read.command,body:read.body.clone().into(),tail:Vec::new().into(),data:Some(read.data.clone())};crate::economic_resources::complete_native_packet(codec,&packet).map_err(|error|error.to_string())?;}self.track.original()
    }
    pub(crate) fn confirmed_count(&self)->usize{self.confirmed}
    pub(crate) fn may_continue(&self)->bool{matches!(self.outcome,CompositeOutcome::Complete|CompositeOutcome::Preview|CompositeOutcome::ConfiguredNoAction|CompositeOutcome::Deferred)}
    pub(crate) fn outcome(&self)->CompositeOutcome{self.outcome}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn remaining(&self)->u32{self.remaining}
}

impl CompositeTrack{
    pub(in crate::receipts) fn bind_origin(&self,id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&Value)->Result<Value,String>{
        self.current()?;self.allowed(action)?;if before.get(super::ordinary::ORIGIN_KEY).is_some(){return Err(error());}
        let origin=super::ordinary::CompositeOrigin::capture(&self.scope,id,identity,action,cycle,day,before)?;
        let mut value=before.clone();value.as_object_mut().ok_or_else(error)?.insert(super::ordinary::ORIGIN_KEY.into(),serde_json::to_value(origin).map_err(|_|error())?);proof(&value)?;Ok(value)
    }
}

impl CompositeTrack{
 pub(super) fn bind_cross(&self,cross:Option<Arc<crate::settings::GuildsecretCrossOrigin>>)->Result<(),String>{if let Some(cross)=cross{cross.current()?;if cross.receipts_path()!=self.path{return Err(error());}let mut held=self.cross.lock().map_err(|_|error())?;if held.is_some(){return Err(error());}*held=Some(cross);}Ok(())}
 pub(super) fn cross(&self)->Result<Option<Arc<crate::settings::GuildsecretCrossOrigin>>,String>{self.current()?;let value=self.cross.lock().map_err(|_|error())?.clone();if let Some(original)=&value{original.current()?;}Ok(value)}
}
