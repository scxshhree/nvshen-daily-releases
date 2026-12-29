//! Normal foreground operation: same Context/session/account and lifecycle owner.
use super::*;
use crate::holy_refine::{self,admission::{Admission,Original},engine::Engine,public::{Catalog,EquipmentCatalog,ResultSummary},receipts};
use std::sync::Arc;
struct Finish<'a>{service:&'a LoginService,operation:&'a Operation}
impl Drop for Finish<'_>{fn drop(&mut self){self.service.finish(self.operation);}}
enum Action{Partners,Equipment(u32),Execute{partner:u32,ident:u32,original:Value}}
enum Output{Partners(Catalog),Equipment(EquipmentCatalog),Executed(ResultSummary)}
impl LoginService{
 pub fn stop_holy_refine(&self)->Result<(),String>{let held=self.operation.lock().map_err(|_|"洗練停止状态不可用")?;if let Some(operation)=held.as_ref().filter(|o|o.holy_refine){operation.cancel.cancel();}Ok(())}
 pub async fn holy_refine_partners(&self,generation:u64,store:&crate::settings::Store,revision:Option<&str>)->Result<Catalog,String>{
  match self.holy_refine_owned(generation,store,revision,Action::Partners).await?{Output::Partners(value)=>Ok(value),_=>Err("洗練读取类型不符".into())}
 }
 pub async fn holy_refine_equipment(&self,generation:u64,store:&crate::settings::Store,revision:Option<&str>,partner:u32)->Result<EquipmentCatalog,String>{
  match self.holy_refine_owned(generation,store,revision,Action::Equipment(partner)).await?{Output::Equipment(value)=>Ok(value),_=>Err("洗練读取类型不符".into())}
 }
 pub async fn holy_refine_execute(&self,generation:u64,store:&crate::settings::Store,revision:Option<&str>,partner:u32,ident:u32,original:Value)->Result<ResultSummary,String>{
  if partner==0||ident==0||original["id"].as_u64()!=Some(u64::from(ident))||serde_json::to_vec(&original).map_or(true,|raw|raw.len()>1024*1024){return Err("洗練伙伴或原戰體快照无效".into());}
  match self.holy_refine_owned(generation,store,revision,Action::Execute{partner,ident,original}).await?{Output::Executed(value)=>Ok(value),_=>Err("洗練执行类型不符".into())}
 }
 #[inline(never)]
 fn holy_refine_owned<'a>(&'a self,generation:u64,store:&'a crate::settings::Store,revision:Option<&'a str>,action:Action)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<Output,String>>+Send+'a>>{
  Box::pin(self.holy_refine_owned_inner(generation,store,revision,action))
 }
 async fn holy_refine_owned_inner(&self,generation:u64,store:&crate::settings::Store,revision:Option<&str>,action:Action)->Result<Output,String>{
  let saved=store.holy_refine_options(revision)?;let(settings,source,history_path)=store.holy_refine_paths(revision)?;
  let writes=matches!(&action,Action::Execute{..});if writes{saved.options.validate()?;}
  let operation=self.begin()?;let _finish=Finish{service:self,operation:&operation};
  {let mut held=self.operation.lock().map_err(|_|"洗練运行状态不可用")?;let current=held.as_mut().filter(|o|o.generation==operation.generation).ok_or("洗練操作已变化")?;current.holy_refine=true;}self.phase("holyRefine");
  let mut held=self.context.lock().await;let context=held.as_mut().filter(|c|c.generation==generation).ok_or("洗練连接已变化，请重新读取")?;
  self.active(&operation)?;super::super::legacy_process::ensure_absent()?;self.check_policy_for(&operation,context.account_guard.as_ref()).await?;
  let role=context.selected.clone().ok_or("洗練需要进入当前保存角色")?;let session=context.session.as_ref().filter(|s|s.is_connected()).ok_or("洗練连接已关闭")?;
  self.license.lock().await.check(&context.account,&role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;
  let account=context.account_guard.as_ref().ok_or("洗練需要原始保存账号")?;account.require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
  let aliases=account.reward_role_aliases(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
  let mut legacy=Vec::new();if writes{for identity in aliases.identities()?{legacy.push((identity.clone(),crate::legacy_admission::PreflightGuard::capture(&source,identity,"goldtouch")?));}}
  let receipts=if writes{Some(receipts::Store::acquire(&source,role.rid,&role.server_id)?)}else{None};
  let admission=Admission::capture(Original{account:account.clone(),aliases,settings:store.holy_refine_custody(revision)?,settings_store:store.clone(),settings_revision:revision.map(str::to_owned),role:role.clone(),account_name:context.account.to_string(),channel:context.channel.id().into(),
   account_lease:context._account_lease.dispatch_account_witness(&context.account,context.channel)?,role_lease:context.role_lease.as_ref().ok_or("洗練原角色锁缺失")?.dispatch_role_witness(role.rid,&role.server_id)?,
   nonce:session.scope_nonce(),observer:session.observer(),generation:Arc::downgrade(&self.generation),operation_generation:operation.generation,operation_live:Arc::downgrade(&operation.dispatch_read_live),cancel:operation.cancel.clone(),legacy,budget_path:source.join("diamond_spending.sqlite3")},receipts.clone())?;
  let engine=Engine{session,codec:crate::codec::Codec::bundled().map_err(|_|"洗練协议缺失")?,admission,role:role.clone(),cancel:operation.cancel.clone(),rules:holy_refine::Rules::bundled()?};
  engine.verify_protocols()?;
  match action{
   Action::Partners=>{let partners=engine.partners().await?;let rules=serde_json::to_value(&engine.rules).map_err(|_|"洗練规则无效")?;Ok(Output::Partners(Catalog{partners,rules,saved}))},
   Action::Equipment(partner)=>Ok(Output::Equipment(EquipmentCatalog{partner,items:engine.equipment(partner).await?})),
   Action::Execute{partner,ident,original}=>{
    let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
    let profile=settings.care["roles"].get(&identity).unwrap_or(&settings.care);
    let policy:crate::spending::Policy=serde_json::from_value(profile["spending"].clone()).map_err(|_|"原保存钻石预算缺失")?;
    let gate=crate::spending::Gate::new(&source.join("diamond_spending.sqlite3"),&context.account,context.channel.id(),role.rid,&role.server_id,policy).map_err(|e|e.to_string())?.with_full_approval(settings.workspace.full_approval);
    let mut result=engine.execute(receipts.ok_or("洗練原收据锁缺失")?,&gate,&saved.options,partner,ident,original).await;
    context.assets=None;context.activities=None;context.activity_details.clear();
    let summary=crate::free_rewards::ResultSummary{task:"holy_refine",kind:if result.pending{crate::free_rewards::Kind::Pending}else if result.success{if result.rolls+result.saves>0{crate::free_rewards::Kind::Completed}else{crate::free_rewards::Kind::Ready}}else{crate::free_rewards::Kind::Failed},done:usize::from(result.rolls)+usize::from(result.saves),detail:result.detail.clone(),remaining_rewards:usize::from(result.pending),evidence:vec![serde_json::json!({"receipts":result.receipts,"diamonds":result.spent})],observations:vec![]};
    let batch=crate::tasks::Batch{role,generation,resources:None,results:vec![summary],remaining:if result.pending{vec!["holy_refine".into()]}else{vec![]},stop_reason:if result.success{None}else{Some(result.detail.clone())},history_error:None,history_id:None,inventory:None,recruit180:vec![]};
    let record=crate::history::Record::from_batch(&batch);let id=record.id.clone();
    match crate::history::Store::new(&history_path).append(&record){Ok(())=>result.history_id=Some(id),Err(cause)=>result.history_error=Some(cause)}
    Ok(Output::Executed(result))
   }
  }
 }
}
