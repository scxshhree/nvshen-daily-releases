//! The same original Context and Operation own the full Actor/SQL future.
use super::*;
use std::sync::Arc;
use crate::{
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, Observation, ObservationState, ResultSummary},
    transport::stonedun_native_read::action::looping::{InvocationEnd, InvocationReport},
};

pub(super) struct StonedunTaskRun {
    pub(super) native:Option<Arc<InvocationReport>>,
    pub(super) summary: ResultSummary,
    pub(super) halt: bool,
    pub(super) incomplete: bool,
}

impl StonedunTaskRun {
    fn failed(detail: String) -> Self {
        Self {
            native:None,summary:ResultSummary::failure("stonedun", detail),
            halt:true, incomplete:true,
        }
    }

    pub(crate) fn original(report: InvocationReport) -> Self {
        let halt = report.halts_batch_tail();
        let incomplete = halt;
        let already_used = report.daily_quota_satisfied();
        let kind = match report.end() {
            InvocationEnd::Preview => Kind::Queried,
            InvocationEnd::NoWork if already_used => Kind::Completed,
            InvocationEnd::NoWork => Kind::Skipped,
            InvocationEnd::ConfiguredLimit | InvocationEnd::NativeQuotaUsed
                if !report.unresolved() && !report.has_remaining() && report.confirmed_count() > 0 =>
                Kind::Completed,
            InvocationEnd::ConfiguredLimit | InvocationEnd::NativeQuotaUsed
                | InvocationEnd::Blocked | InvocationEnd::ReservationBlocked =>
                Kind::Deferred,
            InvocationEnd::Pending => Kind::Pending,
            InvocationEnd::Loss0 | InvocationEnd::Loss2 | InvocationEnd::Refused
                | InvocationEnd::Cancelled | InvocationEnd::Failed => Kind::Failed,
        };
        let state = if matches!(kind, Kind::Failed) { ObservationState::Failed }
            else if matches!(kind, Kind::Pending | Kind::Deferred | Kind::Skipped) {
                ObservationState::Pending
            } else { ObservationState::Info };
        let detail = match report.end() {
            InvocationEnd::Preview => "日常副本已查询，未挑战、扫荡或购买".into(),
            InvocationEnd::NoWork if already_used => "今日已达标，所选已开放副本次数已用完，本轮新增 0 次".into(),
            InvocationEnd::NoWork => "日常副本本轮没有可执行次数，未挑战或扫荡".into(),
            InvocationEnd::ConfiguredLimit => format!(
                "日常副本已确认{}次，达到已保存的轮数上限", report.confirmed_count(),
            ),
            InvocationEnd::NativeQuotaUsed => format!(
                "日常副本已确认{}次，所选已开启类型次数已用完", report.confirmed_count(),
            ),
            InvocationEnd::Loss0 | InvocationEnd::Loss2 => format!(
                "日常副本已确认{}次，本场未通关，未追加挑战", report.confirmed_count(),
            ),
            InvocationEnd::Blocked => format!(
                "日常副本已确认{}次，仍有阻断项，未标记全部完成", report.confirmed_count(),
            ),
            InvocationEnd::ReservationBlocked => format!(
                "日常副本已确认{}次，原预算或预留条件不满足，未追加消耗", report.confirmed_count(),
            ),
            InvocationEnd::Pending => format!(
                "日常副本已确认{}次，后续结果待核对：{}", report.confirmed_count(),report.detail(),
            ),
            InvocationEnd::Refused | InvocationEnd::Cancelled | InvocationEnd::Failed =>
                format!("日常副本已确认{}次；{}", report.confirmed_count(), report.detail()),
        };
        let summary = ResultSummary {
            task:"stonedun", kind, done:report.confirmed_count() as usize,
            remaining_rewards:usize::from(incomplete), detail:detail.clone(),
            evidence:vec![report.evidence()],
            observations:vec![Observation {
                label:"日常副本".into(), state, detail,
            }],
        };
        Self { native:Some(Arc::new(report)),summary, halt, incomplete }
    }
}

impl LoginService {
    #[cfg(all(test, windows))]
    pub(crate) fn stonedun_report_fixture(
        report: InvocationReport,
    ) -> (ResultSummary, bool, bool) {
        let run = StonedunTaskRun::original(report);
        (run.summary,run.halt,run.incomplete)
    }

    pub(super) async fn run_stonedun_task_in_context(
        &self, context: &Context, operation: &Operation, execution: &ExecutionAdmission,
    ) -> StonedunTaskRun {
        let work = async {
            self.active(operation)?;
            super::super::legacy_process::ensure_absent()?;
            let role = context.selected.as_ref().ok_or("Original daily-dungeon role is missing")?;
            let session = context.session.as_ref().ok_or("Original daily-dungeon session is missing")?;
            let account = context.account_guard.as_ref()
                .ok_or("日常副本需要原始已保存账号及绑定角色，临时登录未自动保存")?;
            let preflight=||execution.stonedun_public_preflight(account,&context.account,context.channel.id(),role);
            if let Err(reason)=preflight() {
                if !execution.full_approval() || execution.complete_four_step().is_none() {return Err(reason);}
                let saved=execution.stonedun_admission(account,&context.account,context.channel.id(),role)?;
                let source=execution.stonedun_source_context(&saved,account)?;
                let journal=crate::economic::Journal::for_role(&source.journal_path(),source.identity(),role.rid,&role.server_id)
                    .map_err(|e|e.to_string())?;
                journal.recheck_free_sweep(&source,session,&operation.cancel).await?;
                preflight()?;
            }
            let admission = self.bind_stonedun_read_in_context(
                context, operation, execution,
            ).await?;
            let invocation = session.begin_stonedun_invocation(admission, &operation.cancel)
                .map_err(|error| error.to_string())?;
            let report = session.run_stonedun_invocation(invocation, &operation.cancel)
                .await.map_err(|error| error.to_string())?;
            // Preserve the original report even when stop/source changes at return.
            Ok::<_, String>(StonedunTaskRun::original(report))
        }.await;
        work.unwrap_or_else(StonedunTaskRun::failed)
    }
}

#[cfg(all(test, windows))]
#[path = "stonedun_service_tests.rs"]
mod tests;
