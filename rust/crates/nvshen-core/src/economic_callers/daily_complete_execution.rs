//! Full original settings bound before actual DAILY invocation.
use super::*;
impl ExecutionAdmission {
 pub fn observe_manual_daily(mut self, observer:impl Fn(crate::login::service::ManualDailyStep) + Send + Sync + 'static)->Self{
  self.manual_daily_observer=Some(Arc::new(observer));
  self
 }
 pub(crate) fn observe_manual_daily_row(mut self, observer:impl Fn(&crate::login::service::ManualDailyStep) + Send + Sync + 'static)->Self{
  let previous=self.manual_daily_observer.take();
  self.observe_manual_daily(move|step|{
   observer(&step);
   if let Some(previous)=&previous{previous(step);}
  })
 }
 pub(crate) fn report_manual_daily(&self, role:&crate::login::gateway::Role, task:&str,
  phase:crate::login::service::ManualDailyPhase, detail:&str){
  self.report_task_step(role,task,phase,detail,None);
 }
 pub(crate) fn report_task_step(&self, role:&crate::login::gateway::Role, task:&str,
  phase:crate::login::service::ManualDailyPhase, detail:&str,task_index:Option<usize>){
  if let Some(observer)=&self.manual_daily_observer{
   observer(crate::login::service::ManualDailyStep{
    rid:role.rid,server_id:role.server_id.clone(),role_name:role.name.clone(),
    task:task.into(),phase,detail:detail.into(),task_index,
   });
  }
 }
 pub(crate) fn prepare_manual_daily_batch(mut self)->Result<Self,String>{
  crate::login::legacy_process::ensure_absent()?;
  let original=self.daily_complete_original()?;
  let source=original.source().ok_or("请先建立本机工作区，或导入旧版设置以保留原日常和交易记录")?;
  if original.reward_journal_path()!=self.reward.journal_path{return Err("手动日常奖励凭据路径无效".into());}
  let _settings=original.mutation_lease()?;
  original.current()?;
  let journal=crate::receipts::Journal::new(&self.reward.journal_path).with_guildsecret_cross(Some(source))?;
  self.manual_daily_batch_journals=Some(journal.prepare_batch_journals()?);
  original.current()?;
  Ok(self)
 }
 pub(crate) fn manual_daily_batch_journals_current(&self)->Result<(),String>{
  if let Some(origin)=&self.manual_daily_batch_journals{origin.current()?;}
  Ok(())
 }
 pub(crate) fn daily_complete_original(&self)->Result<crate::settings::daily_complete::Original,String>{self.origin.daily_complete.as_ref().map(Clone::clone).map_err(Clone::clone)}
 pub(crate) fn daily_complete_same_origin(&self,other:&Self)->Result<(),String>{
  if !self.daily_complete_original()?.same(&other.daily_complete_original()?)||self.revision!=other.revision||self.reward.legacy_source!=other.reward.legacy_source{return Err("Foreign complete DAILY execution".into());}Ok(())
 }
}
