//! Every step calls the original native producer inside the retained Operation.
use super::*;use crate::{economic_callers::ExecutionAdmission,free_rewards::{Engine,Kind,ResultSummary},receipts::Journal};use serde_json::json;
impl LoginService{
 #[inline(never)]pub(super) fn actchain_child_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,key:&'a str,restricted_stonedun:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<ResultSummary,String>>+Send+'a>>{Box::pin(self.actchain_child(context,operation,execution,key,restricted_stonedun))}
 async fn actchain_child(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,key:&str,restricted_stonedun:bool)->Result<ResultSummary,String>{
  self.active(operation)?;execution.actchain_current()?;let role=context.selected.as_ref().ok_or("原一条龙角色缺失")?;let session=context.session.as_ref().ok_or("原一条龙连接缺失")?;let account=context.account_guard.as_ref().ok_or("原一条龙账号缺失")?;let aliases=account.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;let journal=Journal::new(&execution.reward_admission().journal_path).with_role_aliases(aliases)?.with_helper_source(execution.reward_admission().legacy_source.as_deref())?.with_guildsecret_cross(execution.reward_admission().legacy_source.as_deref())?;let engine=Engine::new(session,&journal,&identity,&operation.cancel)?;let parent=execution.actchain_parent().ok_or_else(crate::actchain::bad)?;let row=parent.options().tasks.get(key).cloned().unwrap_or_else(||json!({}));let flag=|name,default|row.get(name).map_or(Ok(default),|v|v.as_bool().ok_or_else(crate::actchain::bad));let number=|name,default,max|row.get(name).map_or(Ok(default),|v|v.as_u64().filter(|v|*v<=max).ok_or_else(crate::actchain::bad));
  let mut result=match key{
   "guildboss"=>self.guildboss_task_boxed(context,operation,execution,None).await.summary,
   "arena"=>self.arena315_task_boxed(context,operation,execution,None).await.summary,
   "recruit"=>self.run_recruit_task_in_context180(context,operation,execution,recruit_read_admission::Purpose::Daily).await.summary,
   "endless2"=>self.endless2_task_boxed(context,operation,execution).await.summary,
   "stonedun"=>{let narrowed=if restricted_stonedun{Some(execution.actchain_stonedun_rewards_only()?)}else{None};self.run_stonedun_task_in_context(context,operation,narrowed.as_ref().unwrap_or(execution)).await.summary},
   "dispatch"=>self.run_dispatch_composed_in_context(context,operation,execution,crate::dispatch_plan::Entry::Daily).await,
   "festivalclaim"=>self.festivalclaim_task_boxed(context,operation,execution).await.summary,
   "actclaim"=>self.activity_entry_boxed(context,operation,execution,"actclaim").await.summary,
   "battlepass"=>self.run_battlepass_task(operation,battlepass::TaskContext{session,expected:role,original:execution,account:&context.account,channel:context.channel.id()}).await?,
   "fastcombat"=>self.run_quickbattle_task(operation,quickbattle::TaskContext{session,expected:role,original:execution,account:&context.account,channel:context.channel.id(),account_guard:Some(account)}).await?,
   "tower"=>{let selected=execution.select(&["tower".into()])?;self.run_tower_task(operation,tower::TaskContext{session,expected:role,admission:execution,selected:&selected,account:&context.account,channel:context.channel.id()}).await?},
   "equipmake"=>{let selected=execution.select(&["equipmake".into()])?;self.run_selected_equipment_daily_task(operation,equipment_daily_selected::TaskContext{session,expected:role,original:execution,selected:&selected,account:&context.account,channel:context.channel.id()}).await?},
   "donate"=>{let selected=execution.select(&["donate".into()])?;self.run_donation_task(operation,session,role,execution,&selected,&identity).await?},
   "date"=>self.run_hotel_date_public_task(operation,hotel_date_public38::Context{session,journal:&journal,original:execution,account:&context.account,channel:context.channel.id(),role}).await?,
   "$finalizer"=>engine.daily_activity(false,true,role).await,
   "sign"=>engine.sign(flag("dry_run",false)?,role).await,"dailygift"=>engine.daily_gift(flag("dry_run",false)?,role).await,"7day"=>engine.login_rewards(flag("dry_run",false)?,role).await,"yueka"=>engine.month_cards(flag("dry_run",false)?,role).await,"online"=>engine.online(flag("dry_run",false)?,role).await,"mail"=>engine.mail(flag("dry_run",false)?,role).await,
   "friendenergy"=>engine.friends(crate::free_rewards::FriendOptions{dry:flag("dry_run",false)?,onekey:flag("onekey",true)?,agree:flag("agree",true)?},role).await,"goldtouch"=>engine.point_gold(flag("dry_run",false)?,flag("do_base",true)?,role).await,
   "hangji"=>{
       let headroom=u32::try_from(number("idle_headroom",2000,100000)?).map_err(|_|crate::actchain::bad())?;
       let dry=flag("dry_run",false)?;
       let _idle=if dry{None}else{
           parent.check_idle_history()?;
           let source=parent.original().source().ok_or("原挂机来源缺失")?.to_path_buf();
           let role=role.clone();
           let journal=journal.clone();
           let identity=identity.clone();
           let guard=tokio::task::spawn_blocking(move||crate::legacy_idle::Guard::acquire(
               &source,role.rid,&role.server_id,journal,&identity,
           )).await.map_err(|_|"原挂机锁核验未结束")??;
           Some(parent.hold_idle(guard)?)
       };
       parent.current()?;
       engine.idle(dry,true,headroom,role).await
   },
   "feat"=>engine.task_rewards(flag("dry_run",false)?,u8::try_from(number("max_claim",50,50)?).map_err(|_|crate::actchain::bad())?,true,role).await,
   "orderact"=>engine.new_order(crate::free_rewards::NewOrderOptions::from_saved(&json!({"claim":flag("claim",true)?,"submit_tasks":flag("submit_tasks",true)?,"max_claim":number("max_claim",50,50)?,"dry_run":flag("dry_run",false)?}))?,role).await,
   "festival"=>engine.festival(crate::free_rewards::FestivalOptions::from_saved(&json!({"max_claim":number("max_claim",60,200)?,"dry_run":flag("dry_run",false)?}))?,role).await,
   _=>return Err("原一条龙任务尚未接通".into()),
  };
  if let Err(reason)=execution.actchain_current().and_then(|_|self.active(operation)){
      if result.done==0&&!matches!(result.kind,Kind::Failed|Kind::Pending){return Err(reason);}
      // A lost scope prevents further work, not reporting an already observed prefix.
      if result.kind!=Kind::Pending{result.kind=Kind::Failed;}
      if !result.detail.is_empty(){result.detail.push('；');}
      result.detail.push_str(&reason);
  }
  Ok(result)
 }
}
