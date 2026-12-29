//! Direct original free-receipt transitions for complete DAILY. No DTO acceptance.
use super::*;
use crate::daily_complete::{DailyStep,StepDisposition};
use std::sync::{Arc,Mutex};
#[derive(Clone,Debug,PartialEq,Eq)]
struct Entry{id:String,identity:String,action:String,task:String,cycle:String,day:i64,before:String,state:String,after:Option<String>}
#[derive(Clone)]
struct ReadFact{sequence:u64,command:u16,body:Vec<u8>,data:Value}
pub(crate) struct DailyTrack{step:Arc<DailyStep>,path:PathBuf,custody:Arc<crate::settings::daily_complete::FreeJournalCustody>,
    entries:Mutex<std::collections::BTreeMap<String,Entry>>,reads:Mutex<Vec<ReadFact>>,pub(super) historical:std::sync::atomic::AtomicBool,
    controls:Mutex<std::collections::BTreeMap<String,bool>>,remaining:Mutex<std::collections::BTreeMap<String,u32>>,at:Mutex<i64>,poisoned:std::sync::atomic::AtomicBool}
pub(crate) struct DailyReceiptFacts{track:Arc<DailyTrack>,entries:Vec<Entry>,reads:Vec<ReadFact>,at:i64,disposition:StepDisposition,remaining:u32,confirmed:usize}
impl DailyTrack{
    pub(crate) fn capture(step:Arc<DailyStep>,path:&Path)->Result<Arc<Self>,String>{
        step.read_current(step.nonce())?;if !path.is_absolute()||path.file_name().and_then(|n|n.to_str())!=Some("free-rewards-v1.sqlite3"){return Err(error());}
        let custody=Arc::new(crate::settings::daily_complete::FreeJournalCustody::capture(path)?);
        Self::capture_with_original_custody(step,path,custody)
    }
    pub(crate) fn capture_with_original_custody(step:Arc<DailyStep>,path:&Path,custody:Arc<crate::settings::daily_complete::FreeJournalCustody>)->Result<Arc<Self>,String>{
        step.read_current(step.nonce())?;if custody.path()!=path{return Err(error());}custody.current()?;
        let at=step.started_at();let value=Arc::new(Self{step,path:path.into(),custody,entries:Mutex::new(Default::default()),reads:Mutex::new(Vec::new()),historical:std::sync::atomic::AtomicBool::new(false),controls:Mutex::new(Default::default()),remaining:Mutex::new(Default::default()),at:Mutex::new(at),poisoned:std::sync::atomic::AtomicBool::new(false)});value.current()?;Ok(value)
    }
    pub(crate) fn step(&self)->&Arc<DailyStep>{&self.step}
    pub(crate) fn current(&self)->Result<(),String>{self.step.read_current(self.step.nonce())?;self.custody.current()}
    fn original(&self)->Result<(),String>{self.step.read_original(self.step.nonce())?;self.custody.original()}
    pub(super) fn ensure_present(&self)->Result<(),String>{
        // A bound file needs one current check before the transaction.
        // Preserve the original creation bracket for an unbound journal.
        if self.custody.existed_originally(){return self.current();}
        self.current()?;self.custody.ensure_present()?;self.current()
    }
    fn allowed(&self,action:&FreeAction)->Result<(),String>{
        let key=self.step.key();let task=action.task();let allowed=match key{"$finalizer"=>["mainquest","actbox"].contains(&task),_=>task==key};
        if !allowed{return Err("奖励许可不属于原DAILY步骤".into());}Ok(())
    }
    pub(super) fn reserve_committed(&self,id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&str)->Result<(),String>{
        self.original()?;self.allowed(action)?;if identity!=self.step.identity()||day!=self.step.day()?{return Err(error());}
        let entry=Entry{id:id.into(),identity:identity.into(),action:action.key()?,task:action.task().into(),cycle:cycle.into(),day,before:before.into(),state:"reserved".into(),after:None};
        if self.entries.lock().map_err(|_|error())?.insert(id.into(),entry).is_some(){return Err(error());}Ok(())
    }
    pub(super) fn transition_committed(&self,id:&str,from:&str,to:&str,after:Option<String>)->Result<(),String>{
        self.original()?;let mut entries=self.entries.lock().map_err(|_|error())?;let entry=entries.get_mut(id).ok_or_else(error)?;
        if entry.state!=from||!matches!(to,"attempted"|"confirmed"|"rejected"|"not_sent"){return Err(error());}entry.state=to.into();entry.after=after;Ok(())
    }
    pub(crate) fn observe(&self,codec:&Codec,packet:&Packet)->Result<(),String>{
        self.current()?;crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
        let mut reads=self.reads.lock().map_err(|_|error())?;if reads.len()>=8192||reads.iter().any(|old|old.sequence==packet.sequence){return Err(error());}
        reads.push(ReadFact{sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or_else(error)?});Ok(())
    }
    pub(crate) fn observe_time(&self,at:i64)->Result<(),String>{self.current()?;self.step.check_native_time(at)?;let mut old=self.at.lock().map_err(|_|error())?;if at<*old{return Err(error());}*old=at;Ok(())}
    pub(crate) fn end_control(&self,key:&str,success:bool){
        let result=(||{self.original()?;self.controls.lock().map_err(|_|error())?.insert(key.into(),success);Ok::<(),String>(())})();
        if result.is_err(){self.poisoned.store(true,std::sync::atomic::Ordering::SeqCst);}
    }
    pub(crate) fn set_remaining(&self,key:&str,remaining:usize)->Result<(),String>{
        self.original()?;let remaining=u32::try_from(remaining).map_err(|_|error())?;self.remaining.lock().map_err(|_|error())?.insert(key.into(),remaining);Ok(())
    }
    pub(crate) fn close(self:&Arc<Self>,key:&str,preview:bool,configured_no_action:bool)->Result<DailyReceiptFacts,String>{
        if self.poisoned.load(std::sync::atomic::Ordering::SeqCst){return Err(error());}
        let controls=self.controls.lock().map_err(|_|error())?;let success=*controls.get(key).ok_or("原实际DAILY生产者尚未返回封闭终态")?;drop(controls);
        let remaining=*self.remaining.lock().map_err(|_|error())?.get(key).unwrap_or(&0);let at=*self.at.lock().map_err(|_|error())?;
        self.finish(success,preview,configured_no_action,false,remaining,at)
    }
    pub(crate) fn last_data(&self,command:u16)->Result<Value,String>{
        self.original()?;self.reads.lock().map_err(|_|error())?.iter().rev().find(|fact|fact.command==command).map(|fact|fact.data.clone()).ok_or("原DAILY实际生产者缺少最终原生包".into())
    }
    pub(crate) fn control_succeeded(&self,key:&str)->Result<bool,String>{self.original()?;self.controls.lock().map_err(|_|error())?.get(key).copied().ok_or_else(error)}
    fn verify_entries(&self,entries:&[Entry])->Result<(),String>{
        self.original()?;self.custody.current()?;
        if entries.is_empty(){return Ok(());}let db=Connection::open_with_flags(&self.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;
        for expected in entries{
            let row=db.query_row("SELECT identity,action,task,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",[&expected.id],|row|Ok(Entry{id:expected.id.clone(),identity:row.get(0)?,action:row.get(1)?,task:row.get(2)?,cycle:row.get(3)?,day:row.get(4)?,before:row.get(5)?,state:row.get(6)?,after:row.get(7)?})).map_err(|_|error())?;
            if &row!=expected{return Err("原DAILY奖励收据行已变化".into());}
        }drop(db);self.custody.current()?;self.original()
    }
    pub(crate) fn finish(self:&Arc<Self>,work_succeeded:bool,preview:bool,configured_no_action:bool,deferred:bool,remaining:u32,at:i64)->Result<DailyReceiptFacts,String>{
        self.original()?;self.step.check_native_time(at)?;let entries=self.entries.lock().map_err(|_|error())?.values().cloned().collect::<Vec<_>>();self.verify_entries(&entries)?;
        if self.historical.load(std::sync::atomic::Ordering::SeqCst)||entries.iter().any(|row|matches!(row.state.as_str(),"reserved"|"attempted")){return Err("原DAILY奖励写入或旧收据仍待核实".into());}
        let confirmed=entries.iter().filter(|row|row.state=="confirmed").count();let rejected=entries.iter().any(|row|row.state=="rejected");
        let disposition=if !work_succeeded{if rejected{StepDisposition::ExplicitRejection}else{StepDisposition::ReadFailed}}else if preview{StepDisposition::Preview}else if configured_no_action{StepDisposition::ConfiguredNoAction}else if deferred||remaining>0{StepDisposition::Deferred}else if confirmed>0{StepDisposition::Confirmed}else{StepDisposition::AlreadySatisfied};
        Ok(DailyReceiptFacts{track:self.clone(),entries,reads:self.reads.lock().map_err(|_|error())?.clone(),at,disposition,remaining,confirmed})
    }
}
impl DailyReceiptFacts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{
        if !self.track.step.same(step){return Err("Foreign DAILY free-reward facts".into());}self.track.verify_entries(&self.entries)?;
        let codec=Codec::bundled().map_err(|_|error())?;for fact in &self.reads{let packet=Packet{sequence:fact.sequence,command:fact.command,body:fact.body.clone().into(),tail:Vec::new().into(),data:Some(fact.data.clone())};crate::economic_resources::complete_native_packet(codec,&packet).map_err(|error|error.to_string())?;}
        self.track.original()
    }
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn disposition(&self)->StepDisposition{self.disposition}
    pub(crate) fn remaining(&self)->u32{self.remaining}
    pub(crate) fn confirmed_receipts(&self)->usize{self.confirmed}
    pub(crate) fn had_wire_attempt(&self)->bool{self.entries.iter().any(|entry|matches!(entry.state.as_str(),"confirmed"|"rejected"))}
}
impl Journal{
    // Return the already held DAILY custody. Never capture the current file anew.
    pub(crate) fn daily_idle_custody(&self)->Option<Arc<crate::settings::daily_complete::FreeJournalCustody>>{
        self.daily.as_ref().map(|track|track.custody.clone())
    }
    pub(crate) fn with_daily(&self,track:Arc<DailyTrack>)->Result<Self,String>{
        if self.daily.is_some()||self.composite.is_some()||track.path!=self.path{return Err(error());}track.current()?;Ok(Self{path:self.path.clone(),daily:Some(track),composite:None,role_aliases:self.role_aliases.clone(),helper_economic:self.helper_economic.clone(),cross:self.cross.clone()})
    }
}
