//! Original saved-account helper task. The main public catalog stays closed.
use super::*;
use crate::{economic_callers::ExecutionAdmission,run_scope::{Constraints,NativeClockUse,RunScope},
    free_rewards::{Kind,Observation,ObservationState,ResultSummary}};
pub(super) struct HelperTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
#[cfg(all(test,windows))]
enum HelperForeignFixture {Bossrealm,Endless2,Pass}
impl HelperTaskRun {
    fn failed(detail:String)->Self {Self {summary:ResultSummary::failure("helper",detail),halt:true,incomplete:true}}
}
impl LoginService {
    #[inline(never)]
    pub(super) fn helper_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=HelperTaskRun>+Send+'a>> {
        Box::pin(self.run_helper_context(context,operation,execution))
    }
    async fn run_helper_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->HelperTaskRun {
        let result=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("小助手原始连接缺失")?;
            let role=context.selected.as_ref().ok_or("小助手原始角色缺失")?;
            let account=context.account_guard.as_ref().ok_or("小助手需要原始已保存账号")?;
            execution.helper_public_preflight(account,&context.account,context.channel.id(),role)?;
            let options=execution.helper_options()?;
            // Both original no-action modes have zero game I/O. They never
            // obtain native clock, Actor mutation state or an economic row.
            if !options.writes() {
                let kind=if options.dry_run(){Kind::Skipped}else{Kind::Ready};
                let detail=if options.dry_run(){"小助手仅预览，未发送执行请求"}else{"小助手未勾选任何执行项，未发送请求"};
                return Ok::<_,String>(HelperTaskRun {summary:ResultSummary {task:"helper",kind,done:0,remaining_rewards:0,detail:detail.into(),
                    evidence:vec![serde_json::json!({"kind":"native-helper","serverResultValidated":false,"categories":[],"options":options.options_evidence(),"grantsReplay":false})],
                    observations:vec![Observation {label:"小助手".into(),state:ObservationState::Info,detail:detail.into()}]},halt:false,incomplete:false});
            }
            let original=execution.helper_original()?;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if journal.helper_pending().map_err(|e|e.to_string())? {
                return Ok(HelperTaskRun {summary:ResultSummary {task:"helper",kind:Kind::Pending,done:0,remaining_rewards:1,
                    detail:"小助手原尝试待核实，未查询或重发".into(),evidence:vec![serde_json::json!({"preexistingFence":true,"grantsReplay":false})],observations:vec![]},halt:true,incomplete:true});
            }
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec{
                command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            self.active(operation)?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            self.active(operation)?;let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let admission=self.bind_helper(context,operation,execution,&scope,&clock,&Constraints::role_day())?;
            let mut report=session.run_helper(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            // A committed terminal result survives a later source refusal.
            if let Err(reason)=admission.original() {report.stopped.get_or_insert(reason);}
            let incomplete=report.pending||report.stopped.is_some()||!report.failed.is_empty();
            let kind=if report.pending {Kind::Pending}else if report.stopped.is_some()||!report.failed.is_empty() {Kind::Failed}
                else if report.used==0 {Kind::Ready}else{Kind::Completed};
            let detail=if report.pending {format!("小助手确认{}类产出；原尝试待核实，未重发",report.used)}
                else if let Some(reason)=&report.stopped {format!("小助手确认{}类产出；{reason}",report.used)}
                else if !report.failed.is_empty() {format!("小助手确认{}类产出；未完成：{}；未重发",report.used,report.failed.join("、"))}
                else {format!("小助手收到11类原生结果，{}类有产出",report.used)};
            let state=if report.pending {ObservationState::Pending}else if incomplete {ObservationState::Failed}else{ObservationState::Info};
            Ok(HelperTaskRun {summary:ResultSummary {task:"helper",kind,done:report.used as usize,remaining_rewards:usize::from(incomplete),detail:detail.clone(),
                evidence:vec![serde_json::json!({"kind":"native-helper","options":options.options_evidence(),"nativeFacts":report.facts,
                    "lastState":report.last,"pending":report.pending,"failedCategories":report.failed,"source":admission.evidence().ok(),"grantsReplay":false})],
                observations:vec![Observation {label:"小助手".into(),state,detail}]},halt:incomplete,incomplete})
        }.await;
        result.unwrap_or_else(HelperTaskRun::failed)
    }
    #[cfg(all(test,windows))]
    pub(crate) async fn helper_original_service_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String> {
        let operation=self.begin()?;
        let work=async {
            self.active(&operation)?;self.check_policy(&operation).await?;
            let held=self.context.lock().await;let context=held.as_ref().ok_or("Original helper fixture Context missing")?;
            let role=context.selected.as_ref().ok_or("Original helper fixture role missing")?;
            self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;
            self.active(&operation)?;Ok(self.helper_task_boxed(context,&operation,&execution).await.summary)
        }.await;
        self.finish(&operation);work
    }
    /// Closed test route to the existing original native producers. It retains
    /// real Context/account/policy/license/Operation and constructs no Entry,
    /// Coverage, Step, owner, permit, native clock or result DTO.
    #[cfg(all(test,windows))]
    async fn helper_foreign_original_fixture(&self,execution:ExecutionAdmission,kind:HelperForeignFixture)->Result<ResultSummary,String> {
        let operation=self.begin()?;
        let work=async {
            self.active(&operation)?;self.check_policy(&operation).await?;
            let held=self.context.lock().await;let context=held.as_ref().ok_or("Original helper foreign fixture Context missing")?;
            let role=context.selected.as_ref().ok_or("Original helper foreign fixture role missing")?;
            self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;self.active(&operation)?;
            Ok(match kind {
                HelperForeignFixture::Bossrealm=>self.bossrealm_task_boxed(context,&operation,&execution).await.summary,
                HelperForeignFixture::Endless2=>self.endless2_task_boxed(context,&operation,&execution).await.summary,
                HelperForeignFixture::Pass=>self.run_battlepass_task(&operation,super::battlepass::TaskContext{session:context.session.as_ref().ok_or("Original Pass Session missing")?,expected:role,original:&execution,account:&context.account,channel:context.channel.id()}).await?,
            })
        }.await;self.finish(&operation);work
    }
    #[cfg(all(test,windows))]
    pub(crate) async fn helper_boss_original_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String> {
        self.helper_foreign_original_fixture(execution,HelperForeignFixture::Bossrealm).await
    }
    #[cfg(all(test,windows))]
    pub(crate) async fn helper_endless_original_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String> {
        self.helper_foreign_original_fixture(execution,HelperForeignFixture::Endless2).await
    }
}

#[cfg(all(test,windows))]
impl LoginService{pub(crate) async fn helper_pass_original_fixture(&self,execution:ExecutionAdmission)->Result<ResultSummary,String>{self.helper_foreign_original_fixture(execution,HelperForeignFixture::Pass).await}}
