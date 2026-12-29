//! Original saved settings/account route, shared by manual, batch and DAILY callers.
use super::*;
use crate::{
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, ResultSummary},
    run_scope::{Constraints, NativeClockUse, RunScope},
};
use serde_json::json;
pub(super) struct ShopPurchaseRun {
    pub(super) summary: ResultSummary,
    pub(super) halt: bool,
    pub(super) incomplete: bool,
}
impl LoginService {
    #[inline(never)]
    pub(super) fn shop_purchase_task_boxed<'a>(
        &'a self,
        context: &'a Context,
        operation: &'a Operation,
        execution: &'a ExecutionAdmission,
        task: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ShopPurchaseRun> + Send + 'a>> {
        Box::pin(self.shop_purchase_context(context, operation, execution, task))
    }
    async fn shop_purchase_context(
        &self,
        context: &Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        task: &str,
    ) -> ShopPurchaseRun {
        let key = match task {
            "exchange" => "exchange",
            "mallbuy" => "mallbuy",
            _ => "mallbuy_daily",
        };
        let work=async{
   self.active(operation)?;let options=execution.shop_purchase_options(task)?;let role=context.selected.as_ref().ok_or("商店原角色缺失")?;let account=context.account_guard.as_ref().ok_or("商店需要原已保存账号")?;
   execution.shop_purchase_public_preflight(account,&context.account,context.channel.id(),role,task)?;super::super::legacy_process::ensure_absent()?;
   if options.no_query(){return Ok(ShopPurchaseRun{summary:ResultSummary{task:key,kind:Kind::Skipped,done:0,remaining_rewards:0,detail:"兌換商店未配置执行项，未购买".into(),evidence:vec![json!({"writes":0})],observations:vec![]},halt:false,incomplete:false});}
   let session=context.session.as_ref().ok_or("商店原Session缺失")?;
   session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
   let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;let scope=RunScope::from_native(session,role,now,&sampled)?;
   let admission=self.bind_shop_purchase(context,operation,execution,&scope,&sampled,&Constraints::role_day(),task)?;
   let report=Box::pin(session.run_shop_purchase(admission,&operation.cancel)).await.map_err(|e|e.to_string())?;let incomplete=report.pending||report.stopped.is_some()||!report.failed.is_empty();let kind=if report.pending{Kind::Pending}else if report.stopped.is_some(){Kind::Failed}else if options.dry||report.preview{Kind::Queried}else if !report.failed.is_empty(){Kind::Deferred}else if report.used==0{Kind::Skipped}else{Kind::Completed};
   let detail=format!("{}已独立确认{}项；未满足{}项{}",match task{"exchange"=>"兌換商店","mallbuy"=>"商城買物（周常）",_=>"商城買物（每日）"},report.used,report.failed.len(),report.stopped.as_ref().map_or(String::new(),|s|format!("；{s}；不明尝试保留，未重发")));
   Ok::<_,String>(ShopPurchaseRun{summary:ResultSummary{task:key,kind,done:report.used as usize,remaining_rewards:usize::from(incomplete),detail,evidence:vec![json!({"nativeFacts":report.facts,"planned":report.planned,"last":report.last,"progress":report.progress,"pending":report.pending,"unknownWrite":report.unknown_write,"unmet":report.failed,"grantsReplay":false})],observations:vec![]},halt:report.pending||report.stopped.is_some(),incomplete})
  }.await;
        work.unwrap_or_else(|detail| ShopPurchaseRun {
            summary: ResultSummary::failure(key, detail),
            halt: true,
            incomplete: true,
        })
    }
    #[cfg(all(test, windows))]
    pub(crate) async fn shop_purchase_original_service_fixture(
        &self,
        execution: ExecutionAdmission,
        task: &str,
    ) -> Result<ResultSummary, String> {
        let operation = self.begin()?;
        let work = async {
            self.active(&operation)?;
            self.check_policy(&operation).await?;
            let held = self.context.lock().await;
            let context = held.as_ref().ok_or("Original shop Context missing")?;
            let role = context
                .selected
                .as_ref()
                .ok_or("Original shop role missing")?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.active(&operation)?;
            Ok(self
                .shop_purchase_task_boxed(context, &operation, &execution, task)
                .await
                .summary)
        }
        .await;
        self.finish(&operation);
        work
    }
}
