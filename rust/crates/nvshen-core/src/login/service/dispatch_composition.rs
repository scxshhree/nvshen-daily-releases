//! Original service Context owns all reward phases and the same consuming invocation.
use super::*;
use crate::{
    dispatch_execute::ActionKind,
    dispatch_plan::{rules::Rules, Entry, Mode},
    economic_callers::dispatch_plan::SavedDispatchPlan,
    free_rewards::phase_facts::{PhaseFacts, PhaseOutcome},
    free_rewards::{Engine, Kind, ResultSummary},
    receipts::Journal,
    run_scope::{NativeClockUse, RunScope},
    transport::dispatch_actor_read::{ActionObserver, ActionProgress, Invocation, LoopFacts},
};
use serde_json::json;
use std::sync::Arc;

pub(crate) struct DispatchRun {
    pub(crate) summary: ResultSummary,
    pub(crate) facts: DispatchFacts,
    pub(crate) caretaker_result:
        Option<Result<crate::care::runtime_store::execution::results::RoleResult, String>>,
    #[cfg(all(test, windows))]
    pub(crate) steps: Vec<crate::history::ManualDailyHistoryStep>,
}
/// Only the original service can construct these facts; display JSON is not an input.
pub(crate) struct DispatchFacts {
    saved: Option<Arc<SavedDispatchPlan>>,
    rewards: Vec<(u16, PhaseFacts)>,
    loops: Vec<LoopFacts>,
    observation: Option<crate::care::planner::finish::Observation>,
    native_failure: Option<crate::transport::Error>,
    completed: bool,
    no_phases: bool,
    dry: bool,
    recorded_at: Option<i64>,
    monitor_failed: bool,
    phase_started: bool,
}
impl DispatchFacts {
    fn new() -> Self {
        Self {
            saved: None,
            rewards: Vec::new(),
            loops: Vec::new(),
            observation: None,
            native_failure: None,
            completed: false,
            no_phases: false,
            dry: false,
            recorded_at: None,
            monitor_failed: false,
            phase_started: false,
        }
    }
    fn native_error(&mut self, error: crate::transport::Error) -> String {
        let detail = error.to_string();
        self.native_failure = Some(error);
        detail
    }
    fn retain_loop(&mut self, facts: LoopFacts) -> Result<(), String> {
        if !self
            .saved
            .as_ref()
            .is_some_and(|saved| facts.belongs_to(saved))
        {
            return Err("派遣执行结果不属于原始方案".into());
        }
        self.loops.push(facts);
        Ok(())
    }
    pub(crate) fn require_original_terminals(&self)->Result<(),String>{
        let saved=self.saved.as_ref().ok_or("Dispatch result has no original saved plan")?;saved.check_result_custody()?;
        for facts in &self.loops{facts.require_confirmed_terminals(saved)?;}
        if let Some(joint)=saved.complete_daily_owner_v8(){let step=joint.dispatch();for(command,phase)in &self.rewards{phase.require_original_terminal(*command,step.identity(),step.nonce())?;}}
        Ok(())
    }
    pub(crate) fn saved(&self) -> Option<&SavedDispatchPlan> {
        self.saved.as_deref()
    }
    pub(crate) fn recorded_at(&self) -> Option<i64> {
        self.recorded_at
    }
    pub(crate) fn monitor_failed(&self) -> bool {
        self.monitor_failed
    }
    pub(crate) fn phase_started(&self) -> bool {
        self.phase_started
    }
    pub(crate) fn confirmed_quantities(&self) -> Result<(u64, u64, u64), String> {
        self.loops
            .iter()
            .try_fold((0u64, 0u64, 0u64), |sum, facts| {
                let (assignments, refreshes, diamonds) = facts.quantities();
                Ok((
                    sum.0
                        .checked_add(u64::from(assignments))
                        .ok_or("派单数量溢出")?,
                    sum.1
                        .checked_add(u64::from(refreshes))
                        .ok_or("刷新数量溢出")?,
                    sum.2
                        .checked_add(u64::from(diamonds))
                        .ok_or("已确认消耗溢出")?,
                ))
            })
    }
    pub(crate) fn rewards(&self) -> &[(u16, PhaseFacts)] {
        &self.rewards
    }
    pub(crate) fn no_phases(&self) -> bool {
        self.no_phases
    }
    pub(crate) fn dry(&self) -> bool {
        self.dry
    }
    pub(crate) fn observation(&self) -> Option<&crate::care::planner::finish::Observation> {
        self.observation.as_ref()
    }
    pub(crate) fn native_failure(&self) -> Option<&crate::transport::Error> {
        self.native_failure
            .as_ref()
            .or_else(|| self.loops.iter().find_map(LoopFacts::failure))
    }
    pub(crate) fn unresolved(&self) -> bool {
        self.native_failure
            .as_ref()
            .is_some_and(|error| error.outcome == crate::transport::Outcome::UnknownWrite)
            || self.loops.iter().any(LoopFacts::unresolved_receipt)
            || self
                .rewards
                .iter()
                .any(|(_, facts)| facts.outcome() == PhaseOutcome::Unresolved)
    }
    pub(crate) fn completed(&self) -> bool {
        self.completed && !self.unresolved()
    }
}
fn initial() -> ResultSummary {
    ResultSummary {
        task: "dispatch",
        kind: Kind::Ready,
        done: 0,
        remaining_rewards: 0,
        detail: String::new(),
        evidence: vec![],
        observations: vec![],
    }
}

fn reward_step(summary: &ResultSummary, facts: &PhaseFacts) -> ManualDailyPhase {
    match facts.outcome() {
        PhaseOutcome::Complete => (&summary.kind).into(),
        PhaseOutcome::Deferred => ManualDailyPhase::Deferred,
        PhaseOutcome::Unresolved => ManualDailyPhase::Pending,
        PhaseOutcome::FailedWithoutNewWrite | PhaseOutcome::StoppedAfterConfirmation => ManualDailyPhase::Failed,
    }
}

fn action_label(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Assignment => "派单",
        ActionKind::FreeRefresh => "免费刷新",
        ActionKind::TicketRefresh => "刷新券刷新",
        ActionKind::DiamondRefresh30 => "钻石刷新",
    }
}

impl LoginService {
    fn composition_check(
        &self,
        operation: &Operation,
        invocation: &Invocation,
        session: &Session,
    ) -> Result<(), String> {
        self.active(operation)?;
        invocation.check_new_work(session)?;
        crate::login::legacy_process::ensure_absent()
    }

    async fn composed_claim(
        &self,
        context: &Context,
        operation: &Operation,
        original: &crate::economic_callers::ExecutionAdmission,
        invocation: &Invocation,
        scope: &RunScope,
        engine: &Engine<'_>,
    ) -> Result<(ResultSummary, PhaseFacts), String> {
        let session = context
            .session
            .as_ref()
            .ok_or("Original dispatch session is missing")?;
        self.composition_check(operation, invocation, session)?;
        let clock = session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|error| error.to_string())?;
        let caller = original.dispatch_claim_saved_origin(
            invocation.saved(),
            &context.account,
            context.channel.id(),
            context
                .selected
                .as_ref()
                .ok_or("Original role is missing")?,
            session,
            scope,
            &clock,
        )?;
        self.composition_check(operation, invocation, session)?;
        Ok(Box::pin(engine.dispatch_claim_observed(&caller)).await)
    }

    #[inline(never)]
    fn dispatch_invocation_boxed<'a>(
        &'a self,
        context: &'a Context,
        operation: &'a Operation,
        prepared: &'a crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        facts: &'a mut DispatchFacts,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(Box<Invocation>, RunScope), String>> + Send + 'a>> {
        Box::pin(async move {
            let role = context.selected.as_ref().ok_or("Original selected dispatch role is missing")?;
            let session = context.session.as_ref().ok_or("Original selected dispatch session is missing")?;
            // Binding the original DAILY step and saved plan can take several disk reads.
            let clock = session.observe_clock_for(&operation.cancel, NativeClockUse::JournalMutationPreparation)
                .await.map_err(|error| facts.native_error(error))?;
            let now = clock.server_time_for(session, NativeClockUse::MutationPreparation)
                .map_err(|error| error.to_string())?;
            facts.recorded_at = Some(now);
            let scope = RunScope::from_native(session, role, now, &clock)?;
            let admission = self.bind_dispatch_read_in_context(context, operation, prepared, &scope, &clock)?;
            let rules = Arc::new(Rules::from_pinned(include_bytes!("../../../../../bot/dispatch_cfg.json"))?);
            let invocation = Box::pin(session.begin_dispatch_invocation(admission, rules, &operation.cancel))
                .await.map_err(|error| facts.native_error(error))?;
            let invocation = tokio::task::spawn_blocking(move || invocation.hold_legacy().map(Box::new))
                .await.map_err(|_| "派遣旧版执行锁核查未完成")??;
            Ok((invocation, scope))
        })
    }

    #[inline(never)]
    fn dispatch_loop_boxed<'a>(
        session: &'a Session,
        operation: &'a Operation,
        invocation: Box<Invocation>,
        observed: Option<ActionObserver>,
        facts: &'a mut DispatchFacts,
        result: &'a mut ResultSummary,
        evidence_phase: &'static str,
        failed: &'static str,
        missing: &'static str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Box<Invocation>, String>> + Send + 'a>> {
        Box::pin(async move {
            let mut report = Box::pin(session.continue_dispatch_invocation_observed(*invocation, &operation.cancel, observed))
                .await.map_err(|error| facts.native_error(error))?;
            facts.retain_loop(report.facts())?;
            result.done += report.assignment_count() as usize;
            let failure = report.failure().map(|e|e.to_string());
            result.evidence.push(json!({"phase": evidence_phase, "result": report.evidence()}));
            if let Some(reason)=failure {
                return Err(format!("{failed}：{reason}"));
            }
            report.take_continuation().map(Box::new).ok_or_else(|| missing.into())
        })
    }

    pub(super) async fn run_dispatch_composed_in_context(
        &self,
        context: &Context,
        operation: &Operation,
        original: &crate::economic_callers::ExecutionAdmission,
        entry: Entry,
    ) -> ResultSummary {
        Box::pin(self.run_dispatch_observed_in_context(context, operation, original, entry))
            .await
            .summary
    }

    pub(super) async fn run_dispatch_observed_in_context(
        &self,
        context: &Context,
        operation: &Operation,
        original: &crate::economic_callers::ExecutionAdmission,
        entry: Entry,
    ) -> DispatchRun {
        Box::pin(self.run_dispatch_prepared_in_context(context, operation, original, entry, None))
            .await
    }
    pub(super) async fn run_dispatch_prepared_in_context(
        &self,
        context: &Context,
        operation: &Operation,
        original: &crate::economic_callers::ExecutionAdmission,
        entry: Entry,
        prepared: Option<Box<crate::economic_callers::dispatch_plan::read_admission::PreparedRead>>,
    ) -> DispatchRun {
        #[cfg(all(test, windows))]
        let steps = crate::history::ExecutionSteps::default();
        #[cfg(all(test, windows))]
        let observed_execution = steps.observe(original.clone());
        #[cfg(all(test, windows))]
        let original = &observed_execution;
        let mut facts = DispatchFacts::new();
        if let Some(prepared) = &prepared {
            facts.saved = Some(Arc::new(prepared.retained_plan().clone()));
        }
        let result_owner = facts.saved().and_then(SavedDispatchPlan::caretaker_owner);
        let mut result = initial();
        let work=Box::pin(async {
            self.active(operation)?;
            let role=context.selected.as_ref().ok_or("Original selected dispatch role is missing")?;
            let session=context.session.as_ref().ok_or("Original selected dispatch session is missing")?;
            let visible=matches!(entry,Entry::Manual|Entry::ManualDaily|Entry::Maintenance);
            let report_step=|phase,detail:&str| {
                if visible { original.report_manual_daily(role,"dispatch",phase,detail); }
            };
            let action_observer = || -> Option<ActionObserver> {
                visible.then(|| {
                    let original = original.clone();
                    let role = role.clone();
                    Arc::new(move |progress| {
                        let (phase, detail) = match progress {
                            ActionProgress::Started(kind) => (ManualDailyPhase::Started, format!("开始{}", action_label(kind))),
                            ActionProgress::Confirmed {kind,assignments,refreshes,diamonds} =>
                                (ManualDailyPhase::Completed, format!("派遣已确认：派单 {assignments} 单，刷新 {refreshes} 次，消耗 {diamonds} 钻石（{}）", action_label(kind))),
                            ActionProgress::Pending(kind) => (ManualDailyPhase::Pending, format!("{}结果待核实，原记录保留", action_label(kind))),
                            ActionProgress::Failed(kind) => (ManualDailyPhase::Failed, format!("{}未完成", action_label(kind))),
                        };
                        original.report_manual_daily(&role, "dispatch", phase, &detail);
                    }) as ActionObserver
                })
            };
            let prepared=match prepared {
                Some(prepared) => {
                    if entry != prepared.entry() || !matches!(entry,Entry::Maintenance|Entry::ManualDaily|Entry::CompleteDailyV8) {
                        return Err("派遣执行入口不符".into());
                    }
                    prepared.recheck_for(original,&context.account,context.channel.id(),role)?;
                    if matches!(entry, Entry::ManualDaily | Entry::CompleteDailyV8) {
                        prepared.start_complete_daily_v8()?;
                    } else {
                        prepared.start_caretaker()?;
                    }
                    *prepared
                },
                None => original.preflight_dispatch_read(&context.account,context.channel.id(),role,entry)?
                    .bind_account_guard(context.account_guard.clone())?,
            };
            let preflight=prepared.preflight_plan();
            let no_phases= !preflight.phases().prepare_idle && !preflight.phases().claim
                && !preflight.phases().assign && !preflight.phases().maintenance_idle;
            if no_phases {
                facts.no_phases=true;
                result.kind=Kind::Skipped;
                result.detail="派遣本轮没有启用的阶段，未查询或操作".into();
                return Ok::<(),String>(());
            }
            report_step(ManualDailyPhase::Started,"开始核对派遣状态");
            let (mut invocation, scope)=self.dispatch_invocation_boxed(context,operation,&prepared,&mut facts).await?;
            self.composition_check(operation,&invocation,session)?;
            let plan=invocation.saved().plan().clone();
            facts.saved=Some(Arc::new(invocation.saved().clone()));
            facts.dry=plan.options().dry;
            let identity=invocation.saved().identity().to_owned();
            let journal=if let Some(joint)=invocation.saved().complete_daily_owner_v8(){joint.receipt_journal()?}else{Journal::new(&original.reward_admission().journal_path).with_guildsecret_cross(original.reward_admission().legacy_source.as_deref())?};
            let journal=if let Some(account)=context.account_guard.as_ref(){journal.with_role_aliases(account.reward_role_aliases(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?)?.with_helper_source(original.reward_admission().legacy_source.as_deref())?}else{journal.with_helper_original_role(original.reward_admission().legacy_source.as_deref(),&identity,role)?};
            let engine=Engine::new(session,&journal,&identity,&operation.cancel)?
                .with_dispatch_guard(invocation.phase_guard()?);
            let engine=if let Some(joint)=invocation.saved().complete_daily_owner_v8(){engine.with_dispatch_receipts(joint.receipt_custody()?)?}else{engine};
            result.evidence.push(json!({"kind":"dispatch-original-service-composition",
                "entry":entry,"savedPlan":plan.evidence(),
                "sameOriginalContext":true,"claimPhaseIncluded":plan.phases().claim,
                "idlePhaseIncluded":plan.phases().prepare_idle||plan.phases().maintenance_idle,
                "configuredRewardsAreWalletIncome":false}));
            if plan.phases().prepare_idle {
                self.composition_check(operation,&invocation,session)?;
                facts.phase_started=true;
                report_step(ManualDailyPhase::Started,"开始检查挂机奖励");
                let (idle,phase)=Box::pin(engine.idle_observed(plan.options().dry,true,plan.options().idle_headroom,role)).await;
                let ok=phase.can_continue();
                report_step(reward_step(&idle,&phase),&format!("派遣挂机：{}",idle.detail));
                facts.rewards.push((13018,phase));
                result.evidence.push(json!({"phase":"idle-preparation","result":idle}));
                if !ok { return Err("派遣挂机准备未确认，未继续领奖或派单".into()); }
            }
            let mut claimed_total: usize = 0;
            if plan.phases().claim {
                facts.phase_started=true;
                report_step(ManualDailyPhase::Started,"开始领取派遣奖励");
                let (claim,phase)=Box::pin(self.composed_claim(context,operation,original,&invocation,&scope,&engine)).await?;
                let ok=phase.can_continue();
                claimed_total += claim.done;
                report_step(reward_step(&claim,&phase),&format!("派遣领奖：{}",claim.detail));
                facts.rewards.push((23806,phase));
                result.remaining_rewards=claim.remaining_rewards;
                result.evidence.push(json!({"phase":"claim-first","result":claim}));
                if !ok { return Err("派遣领奖未完整确认，未继续派单".into()); }
            }
            if plan.options().dry {
                self.composition_check(operation,&invocation,session)?;
                result.kind=Kind::Queried;
                result.detail="派遣方案及原生状态已查询，未领取、派单或刷新".into();
                return Ok(());
            }
            if plan.phases().assign || plan.phases().refresh {
                self.composition_check(operation,&invocation,session)?;
                facts.phase_started=true;
                report_step(ManualDailyPhase::Started,"开始派单与刷新");
                invocation=Self::dispatch_loop_boxed(session,operation,invocation,action_observer(),&mut facts,&mut result,
                    "assignment-refresh","派遣动作未确认，已确认结果保留，未重发","Original dispatch continuation was lost").await?;
            }
            if plan.mode()==Mode::Maintenance && plan.phases().maintenance_idle {
                self.composition_check(operation,&invocation,session)?;
                facts.phase_started=true;
                report_step(ManualDailyPhase::Started,"开始检查托管挂机奖励");
                let (idle,phase)=Box::pin(engine.idle_observed(false,true,plan.care().idle_headroom,role)).await;
                let ok=phase.can_continue();
                let deferred=phase.outcome()==PhaseOutcome::Deferred;
                report_step(reward_step(&idle,&phase),&format!("托管挂机：{}",idle.detail));
                facts.rewards.push((13018,phase));
                result.evidence.push(json!({"phase":"maintenance-idle","result":idle}));
                if !ok { return Err("托管挂机领取未确认，未继续派单".into()); }
                if !deferred && plan.phases().assign {
                    report_step(ManualDailyPhase::Started,"开始核对托管后续派遣奖励");
                    let (claim,phase)=Box::pin(self.composed_claim(context,operation,original,&invocation,&scope,&engine)).await?;
                    let ok=phase.can_continue();
                    claimed_total += claim.done;
                    report_step(reward_step(&claim,&phase),&format!("托管后续领奖：{}",claim.detail));
                    facts.rewards.push((23806,phase));
                    result.remaining_rewards=claim.remaining_rewards;
                    result.evidence.push(json!({"phase":"maintenance-claim","result":claim}));
                    if !ok { return Err("托管后续领奖未完整确认，未继续派单".into()); }
                    self.composition_check(operation,&invocation,session)?;
                    invocation=Self::dispatch_loop_boxed(session,operation,invocation,action_observer(),&mut facts,&mut result,
                        "maintenance-assignment-refresh","托管后续派遣未确认，未重发","Original remaining budget was lost").await?;
                }
            }
            self.composition_check(operation,&invocation,session)?;
            if plan.mode()==Mode::Maintenance {
                report_step(ManualDailyPhase::Started,"开始只读核对托管派遣末态");
                let snapshot=Box::pin(invocation.monitor(session,&operation.cancel)).await
                    .map_err(|error|{
                        facts.monitor_failed=true;
                        format!("托管派遣已确认结果保留，末态查询未完成：{}",facts.native_error(error))
                    })?;
                self.composition_check(operation,&invocation,session)?;
                snapshot.check_current(session)?;
                facts.observation=Some(crate::care::planner::finish::Observation::from_monitor(&snapshot,session)?);
                facts.recorded_at=facts.observation.as_ref().and_then(|observation|observation.recorded_at());
                result.evidence.push(json!({"phase":"maintenance-monitor","result":snapshot.evidence()}));
                report_step(ManualDailyPhase::Completed,"托管派遣末态已核对");
            }
            result.kind=Kind::Completed;
            result.detail=if claimed_total > 0 {
                format!("派遣流程已确认，已领取 {} 单、本轮派出 {} 单",claimed_total,result.done)
            } else {
                format!("派遣流程已确认，本轮派出 {} 单",result.done)
            };
            Ok(())
        }).await;
        facts.completed = work.is_ok();
        if let Err(detail) = work {
            result.kind = if entry == Entry::ManualDaily && facts.unresolved() {
                result.remaining_rewards = result.remaining_rewards.max(1);
                Kind::Pending
            } else {
                Kind::Failed
            };
            result.detail = detail;
        }
        if result.kind==Kind::Failed && !facts.unresolved() && facts.confirmed_quantities()==Ok((0,0,0))
            && facts.native_failure().is_some_and(|error|error.outcome!=crate::transport::Outcome::UnknownWrite) {
            result.evidence.push(json!({"dispatchNoAssignmentsOrRefresh":true}));
        }
        if facts.rewards.iter().any(|(_, phase)| phase.outcome() == PhaseOutcome::Unresolved)
            || facts.loops.iter().any(|run| run.failure().is_some_and(|error| error.outcome == crate::transport::Outcome::UnknownWrite))
            || facts.native_failure.as_ref().is_some_and(|error| error.outcome == crate::transport::Outcome::UnknownWrite)
        {
            result.evidence.push(json!({"unknownWrite":true}));
        }
        if entry == Entry::Maintenance {
            if let Some(role) = context.selected.as_ref() {
                let phase = if facts.unresolved() { ManualDailyPhase::Pending } else { (&result.kind).into() };
                original.report_manual_daily(role, "dispatch", phase, &result.detail);
            }
        }
        let caretaker_result = result_owner.map(|owner| owner.report_dispatch(&facts));
        DispatchRun {
            summary: result,
            facts,
            caretaker_result,
            #[cfg(all(test, windows))]
            steps: steps.take(),
        }
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_composition_fixture.rs"]
mod fixture;
