//! Complete DAILY service retains original Context and reports direct native facts.
use super::*;
use crate::daily_complete::profile::{display_key, FINALIZER};
use crate::{
    care::runtime_store::daily190::DailyRole190,
    daily_complete::StepDisposition,
    economic_callers::ExecutionAdmission,
    free_rewards::{Engine, Kind, ResultSummary},
    history::ExecutionSteps,
    run_scope::NativeClockUse,
    tasks::Batch,
};
use std::sync::Arc;
pub(crate) struct CompleteDailyStepRun {
    pub(crate) summary: ResultSummary,
    pub(crate) pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ManualDailyPhase {
    Started,
    Completed,
    Deferred,
    Pending,
    Skipped,
    Failed,
}

impl From<&Kind> for ManualDailyPhase {
    fn from(kind: &Kind) -> Self {
        match kind {
            Kind::Completed | Kind::Queried => Self::Completed,
            Kind::Ready | Kind::Deferred => Self::Deferred,
            Kind::Pending => Self::Pending,
            Kind::Skipped => Self::Skipped,
            Kind::Failed => Self::Failed,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualDailyStep {
    pub rid: u32,
    pub server_id: String,
    pub role_name: String,
    pub task: String,
    pub phase: ManualDailyPhase,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_index: Option<usize>,
}

/// A single decision feeds the progress event, history and remaining list.
/// Only a verified native report can remove a step from that list.
struct ManualOutcome {
    row: ResultSummary,
    settled: bool,
}

impl ManualOutcome {
    fn pending(mut row: ResultSummary) -> Self {
        row.kind = Kind::Pending;
        row.remaining_rewards = row.remaining_rewards.max(1);
        Self {
            row,
            settled: false,
        }
    }

    fn skipped(task: &'static str, reason: &str) -> Self {
        let mut row = ResultSummary::failure(task, reason.to_owned());
        row.kind = Kind::Skipped;
        Self {
            row,
            settled: false,
        }
    }

    fn interrupted(task: &'static str, reason: String, entered: bool) -> Self {
        let row = ResultSummary::failure(task, reason);
        if entered {
            Self::pending(row)
        } else {
            Self {
                row,
                settled: false,
            }
        }
    }

    fn verified(mut row: ResultSummary, disposition: StepDisposition, remaining: u32) -> Self {
        use StepDisposition::*;
        if disposition == HistoricalFence
            || row.kind == Kind::Pending
            || crate::history::Verification::from_summary(&row).is_some()
        {
            return Self::pending(row);
        }
        let settled = remaining == 0
            && matches!(
                disposition,
                Confirmed | AlreadySatisfied | ConfiguredNoAction
            );
        row.kind = match disposition {
            ConfiguredNoAction | NotStarted | Preview => Kind::Skipped,
            ExplicitRejection | ReadFailed => Kind::Failed,
            _ if settled => Kind::Completed,
            _ => Kind::Deferred,
        };
        Self { row, settled }
    }

    fn missing(mut row: ResultSummary, reason: &str) -> Self {
        if !row.detail.is_empty() {
            row.detail.push('；');
        }
        row.detail.push_str(reason);
        Self::pending(row)
    }

    fn publish(self, batch: &mut Batch, execution: &ExecutionAdmission) {
        let row = self.row;
        execution.report_manual_daily(&batch.role, row.task, (&row.kind).into(), &row.detail);
        if self.settled {
            batch.remaining.retain(|key| key != row.task);
        }
        batch.results.push(row);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DailyRecheck {
    Donation,
    DispatchRecorded,
    StoneSweep,
    Draw,
    Cleanup,
    Arena,
    Guild,
    Endless,
    ElementFight,
    HeavenDraw,
    HeavenSweep,
    BossFight,
    BossClaim,
}

impl DailyRecheck {
    fn donation_attempt(row:&ResultSummary)->Option<uuid::Uuid>{
        let evidence=row.evidence.last()?;
        if row.task!="donate" || evidence["unknown"]!=true || evidence["unknownWrite"]!=true
            || evidence["unknownEvidenceSaved"]!=true || evidence["confirmed"]!=false
            || evidence["wireCursor"].as_u64()?==0 || evidence["ackCursor"].as_u64()?<=evidence["wireCursor"].as_u64()? {return None;}
        uuid::Uuid::parse_str(evidence["permit"].as_str()?).ok().filter(|id|!id.is_nil())
    }
    fn dispatch_attempt(row:&ResultSummary)->Option<uuid::Uuid> {
        if row.task!="dispatch" || row.evidence.last()?["unknownWrite"]!=true {return None;}
        let phase=row.evidence.iter().rev().nth(1)?;
        if !matches!(phase["phase"].as_str(),Some("assignment-refresh"|"maintenance-assignment-refresh")) {return None;}
        let action=phase["result"]["actions"].as_array()?.last()?;
        if action["kind"]!="dispatch-original-actor-single-action"
            || action["receiptPending"]!=true || action["wireStarted"]!=true
            || action["operationConfirmed"]!=false || action["grantsReplay"]!=false
            || action["draft"]["configuredDiamonds"]!=0
            || !matches!(action["draft"]["action"].as_str(),Some("TicketRefresh"|"FreeRefresh"|"Assignment")) {return None;}
        uuid::Uuid::parse_str(action["receiptId"].as_str()?).ok()
    }
    fn stone_attempt(row:&ResultSummary)->Option<uuid::Uuid> {
        let report=row.evidence.last()?;
        let step=report["steps"].as_array()?.last()?;
        if row.task!="stonedun" || report["kind"]!="stonedun-original-full-invocation"
            || report["unresolved"]!=true || report["paid"]!=0 || report["spentGold"]!=0
            || step["receiptPending"]!=true || step["requiredGold"]!=0 || step["wireStarted"]!=true
            || step["attempt"]["command"]!=13032 || step["grantsReplay"]!=false {return None;}
        uuid::Uuid::parse_str(step["attempt"]["attemptOwner"].as_str()?).ok()
    }
    fn pending(batch: &Batch) -> Option<Self> {
        let row = batch.results.last()?;
        if row.kind != Kind::Pending || batch.remaining.first()?.as_str() != row.task
            || !batch.remaining.iter().any(|k| k == "actdaily")
            || batch.results[..batch.results.len()-1].iter().any(|r| r.kind == Kind::Pending)
        {
            return None;
        }
        if Self::donation_attempt(row).is_some(){return Some(Self::Donation);}
        if Self::dispatch_attempt(row).is_some(){return Some(Self::DispatchRecorded);}
        if Self::stone_attempt(row).is_some(){return Some(Self::StoneSweep);}
        // After a reconnect the evidence includes prior actions in order.
        // Only the last native attempt can identify the required recheck.
        let fact = row.evidence.iter().rev().find(|v| v.get("pending").is_some())?;
        if fact["pending"] != true { return None; }
        if row.task=="recruit" && fact["kind"]=="original-configured-native-invocation"
            && fact["dailyMode"]==true && fact["grantsReplay"]==false &&
            fact["attemptObservationUncertain"]==false && fact["cleanupSinkPoisoned"]==false {
            let attempt=fact["nativeAttemptStates"].as_array()?.last()?;
            if attempt["pending"]!=true || attempt["observationUncertain"]!=false ||
                attempt["grantsReplay"]!=false || attempt["wireMayHaveEntered"]!=true {return None;}
            uuid::Uuid::parse_str(attempt["attempt"].as_str()?).ok()?;
            return match (attempt["family"].as_str()?,attempt["state"].as_str()?) {
                ("draw","wire_entered"|"ack"|"known")=>Some(Self::Draw),
                ("cleanup","wire_entered"|"ack")=>Some(Self::Cleanup),
                _=>None,
            };
        }
        let profile=&fact["source"]["executionProfile"];
        if fact["grantsReplay"]==false && fact["source"]["grantsWire"]==false {
            match row.task {
                "arena" if profile["kind"]=="simple_daily_arena_v1"=>{
                    if fact["nativeFacts"].as_array().is_some_and(|rows|rows.len()==1 && rows[0]["status"]=="previous-arena-unresolved") {return None;}
                    return Some(Self::Arena);
                },
                "guildboss" if profile["mode"]=="DAILY_V8" && profile["task"]=="guildboss"=>return Some(Self::Guild),
                "endless2" if fact["source"]["daily"]["key"]=="endless2" && fact["kind"]=="endless2-native-full-owner-v1"=>return Some(Self::Endless),
                _=>{}
            }
        }
        let last = |v: &serde_json::Value| v.as_array()?.last()?.as_u64();
        match (row.task, fact["kind"].as_str()?) {
            ("element","element-native-full-owner-v1")
                if last(&fact["modeResult"]["attemptedCommands"]) == Some(25001) => Some(Self::ElementFight),
            ("heaven","heaven-native-full-owner-v1") => match fact["interruptedCommand"].as_u64()? {
                25217 => Some(Self::HeavenDraw),
                25208 => Some(Self::HeavenSweep),
                _ => None,
            },
            ("bossrealm","bossrealm-native-full-owner-v1") => match last(&fact["attemptedCommands"])? {
                31001 => Some(Self::BossFight),
                31004 => Some(Self::BossClaim),
                _ => None,
            },
            _ => None,
        }
    }

    fn limit(self) -> u8 {
        match self {
            Self::StoneSweep => 2,
            Self::DispatchRecorded => 3,
            Self::ElementFight => 10,
            Self::HeavenDraw => 1,
            Self::HeavenSweep => 4,
            Self::BossFight => 2,
            Self::BossClaim => 3,
            Self::Arena=>10,
            Self::Guild=>3,
            Self::Endless|Self::Donation=>1,
            Self::Draw|Self::Cleanup=>3,
        }
    }
}

impl LoginService {
    pub(crate) async fn run_daily_complete_step_v8(
        &self,
        generation: u64,
        execution: ExecutionAdmission,
        owner: Arc<DailyRole190>,
        key: String,
    ) -> Result<CompleteDailyStepRun, String> {
        let operation = self.begin()?;
        let work = async {
            let mut held = self.context.lock().await;
            let context = held
                .as_mut()
                .filter(|context| context.generation == generation)
                .ok_or("Original complete DAILY Context changed")?;
            self.complete_daily_step_boxed(context, &operation, &execution, &owner, &key)
                .await
        }
        .await;
        #[cfg(all(test, windows))]
        if let Err(error) = &work {
            eprintln!("[daily-v8-service-refusal] key={key} error={error}");
        }
        self.finish(&operation);
        work
    }

    #[inline(never)]
    fn complete_daily_step_boxed<'a>(
        &'a self,
        context: &'a mut Context,
        operation: &'a Operation,
        execution: &'a ExecutionAdmission,
        owner: &'a Arc<DailyRole190>,
        key: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<CompleteDailyStepRun, String>> + Send + 'a>,
    > {
        Box::pin(self.complete_daily_step(context, operation, execution, owner, key))
    }

    async fn complete_daily_step(
        &self,
        context: &mut Context,
        operation: &Operation,
        execution: &ExecutionAdmission,
        owner: &Arc<DailyRole190>,
        key: &str,
    ) -> Result<CompleteDailyStepRun, String> {
        let role = context
            .selected
            .clone()
            .ok_or("Original complete DAILY role missing")?;
        let guard = context
            .account_guard
            .clone()
            .ok_or("Original complete DAILY saved account missing")?;
        owner.original_for(
            &execution,
            &guard,
            &context.account,
            context.channel.id(),
            &role,
        )?;
        if key == "hangji" {
            if let Some(summary) = owner.take_reported_joint_hangji_display_v8()? {
                return Ok(CompleteDailyStepRun {
                    summary,
                    pending: false,
                });
            }
        }
        self.active(&operation)?;
        self.check_policy(&operation).await?;
        self.license
            .lock()
            .await
            .check(&context.account, &role, chrono::Utc::now().timestamp())
            .map_err(|e| e.to_string())?;
        self.active(&operation)?;
        let session = context
            .session
            .as_ref()
            .filter(|session| session.is_connected())
            .ok_or("Original complete DAILY Session ended")?;
        if key=="recruit" && execution.full_approval() {
            self.check_daily_recruit(context,operation,execution).await?;
        }
        // The original step checks its saved account and source before using the sample.
        let clock = session
            .observe_daily_step_clock(&operation.cancel)
            .await
            .map_err(|e| format!("日常步骤读取服务器时间失败：{e}"))?;
        self.active(&operation)?;
        let role_lease = context
            .role_lease
            .as_ref()
            .ok_or("Original complete DAILY role lease missing")?;
        let step = owner.begin_complete_step_v8(
            &key,
            &execution,
            &guard,
            &context.account,
            context.channel.id(),
            &role,
            session,
            &clock,
            &operation.cancel,
            context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
        )?;
        let initial = match step.initial_progress(session, &operation.cancel).await? {
            crate::daily_complete::progress::InitialRead::Observed(initial) => initial,
            crate::daily_complete::progress::InitialRead::Failed(facts) => {
                let summary = facts.summary();
                step.report_initial_failure_v8(facts)?;
                return Ok(CompleteDailyStepRun {
                    summary,
                    pending: false,
                });
            }
        };
        if let Some(facts) =
            crate::daily_complete::progress::DailyProgressFacts::choose(step.clone(), initial)?
        {
            let summary = facts.summary();
            step.report_progress_v8(facts)?;
            return Ok(CompleteDailyStepRun {
                summary,
                pending: false,
            });
        }
        if !step.native_qualified()? {
            return Err("Original complete DAILY observation grants no native sender".into());
        }
        if crate::daily_four::KEYS.contains(&key) {
            let run = self
                .run_complete_four_boxed(context, &operation, &execution, step.clone())
                .await?;
            context.assets = None;
            context.activities = None;
            context.activity_details.clear();
            return Ok(run);
        }
        let identity = crate::spending::identity(
            &context.account,
            context.channel.id(),
            role.rid,
            &role.server_id,
        )
        .map_err(|e| e.to_string())?;
        let (mut summary, reported) = match key {
            "bossrealm" => {
                let run = self
                    .bossrealm_task_daily_boxed(context, &operation, &execution, step.clone())
                    .await;
                let reported = run
                    .facts
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|facts| step.report_bossrealm(Arc::new(facts)));
                (run.summary, reported)
            }
            "arena" => {
                let run = self
                    .arena315_task_boxed(context, &operation, &execution, Some(owner.clone()))
                    .await;
                let native = run
                    .native
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|native| native.into_complete_v8(step.clone()))
                    .and_then(|facts| step.report_arena_v8(facts));
                (run.summary, native)
            }
            "guildboss" => {
                let run = self
                    .guildboss_task_boxed(context, &operation, &execution, Some(owner.clone()))
                    .await;
                let native = run
                    .native
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|native| native.into_complete_v8(step.clone()))
                    .and_then(|facts| step.report_guildboss_v8(facts));
                (run.summary, native)
            }
            "recruit" => {
                let run = self
                    .run_recruit_task_in_context190(
                        context,
                        &operation,
                        &execution,
                        recruit_read_admission::Purpose::Daily,
                        Some(owner.clone()),
                    )
                    .await;
                let native = run
                    .native
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|native| native.into_complete_v8(step.clone()))
                    .and_then(|facts| step.report_recruit_v8(facts));
                (run.summary, native)
            }
            "element" => {
                let run = self
                    .element_task_daily_boxed(context, &operation, &execution, step.clone())
                    .await;
                let native = run
                    .facts
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|facts| step.report_element(Arc::new(facts)));
                (run.summary, native)
            }
            "endless2" => {
                let run = self
                    .endless2_task_daily_boxed(context, &operation, &execution, step.clone())
                    .await;
                let native = run
                    .facts
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|facts| step.report_endless2(Arc::new(facts)));
                (run.summary, native)
            }
            "heaven" => {
                let run = self
                    .heaven_task_daily_boxed(context, &operation, &execution, step.clone())
                    .await;
                let native = run
                    .facts
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|facts| step.report_heaven(Arc::new(facts)));
                (run.summary, native)
            }
            "actclaim" => {
                let run = self
                    .daily_pyramid_task_boxed(context, &operation, &execution, step.clone(), &clock)
                    .await;
                let native = run
                    .daily
                    .ok_or_else(|| run.summary.detail.clone())
                    .and_then(|facts| step.report_pyramid(Arc::new(facts)));
                (run.summary, native)
            }
            "dispatch" => {
                let run = self
                    .run_daily_dispatch_joint_v8(
                        context,
                        &operation,
                        &execution,
                        step.clone(),
                        &clock,
                    )
                    .await?;
                context.assets = None;
                context.activities = None;
                context.activity_details.clear();
                return Ok(CompleteDailyStepRun {
                    summary: run.summary,
                    pending: run.pending,
                });
            }
            "donate" => {
                let selected = execution.select_daily_economic_v8(step.clone())?;
                let run = self
                    .run_daily_donation_task_v8(
                        &operation,
                        session,
                        &role,
                        &execution,
                        &selected,
                        &identity,
                        step.clone(),
                    )
                    .await?;
                let native = run.native.and_then(|facts| step.report_donation_v8(facts));
                (run.summary, native)
            }
            "equipmake" => {
                let selected = execution.select_daily_economic_v8(step.clone())?;
                let task = super::equipment_daily_selected::TaskContext {
                    session,
                    expected: &role,
                    original: &execution,
                    selected: &selected,
                    account: &context.account,
                    channel: context.channel.id(),
                };
                let (summary, native) = self.run_daily_equipment_task_v8(&operation, task).await?;
                (summary, step.report_equipment_v8(native))
            }
            "battlepass" => {
                let task = super::battlepass::TaskContext {
                    session,
                    expected: &role,
                    original: &execution,
                    account: &context.account,
                    channel: context.channel.id(),
                };
                let run = self
                    .run_battlepass_complete_task_v8(&operation, task, step.clone())
                    .await?;
                (
                    run.summary,
                    run.native
                        .and_then(|facts| step.report_battlepass_v8(facts)),
                )
            }
            _ => {
                let journal =
                    crate::receipts::Journal::new(&execution.reward_admission().journal_path)
                        .with_guildsecret_cross(
                            execution.reward_admission().legacy_source.as_deref(),
                        )?
                        .with_role_aliases(
                            guard
                                .reward_role_aliases(&context.account, context.channel.id(), &role)
                                .map_err(|error| error.to_string())?,
                        )?
                        .with_helper_source(
                            execution.reward_admission().legacy_source.as_deref(),
                        )?;
                let engine = Engine::new(session, &journal, &identity, &operation.cancel)?
                    .with_full_approval(execution.full_approval());
                if key == FINALIZER {
                    let run = engine.run_daily_finalizer(step.clone(), &role).await;
                    let report = run.native.and_then(|facts| step.report_finalizer(facts));
                    (run.summary, report)
                } else {
                    let run = engine.run_daily_free(step.clone(), &role).await;
                    let report = run.native.and_then(|facts| step.report_free(facts));
                    (run.summary, report)
                }
            }
        };
        let pending = reported.is_err();
        if let Err(reason) = reported {
            summary.kind = Kind::Pending;
            summary.remaining_rewards = summary.remaining_rewards.max(1);
            summary
                .detail
                .push_str(&format!("；原DAILY步骤未结清：{reason}"));
        }
        context.assets = None;
        context.activities = None;
        context.activity_details.clear();
        Ok(CompleteDailyStepRun { summary, pending })
    }

    pub async fn run_manual_daily(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        execution: ExecutionAdmission,
        dispatch_refresh_diamonds: bool,
    ) -> Result<Batch, String> {
        self.run_manual_daily_after_preparation(
            generation,
            rid,
            server_id,
            execution,
            dispatch_refresh_diamonds,
            None,
        )
        .await
    }

    pub async fn run_manual_daily_after_preparation(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        execution: ExecutionAdmission,
        dispatch_refresh_diamonds: bool,
        expected: Option<u64>,
    ) -> Result<Batch, String> {
        self.run_manual_daily_selected(generation,rid,server_id,execution,dispatch_refresh_diamonds,expected,None).await
    }

    /// Resume a subset of the original daily profile. The profile validates the
    /// requested keys and intersects them with the saved plan and exclusions.
    pub async fn run_manual_daily_selected(
        &self, generation:u64, rid:u32, server_id:String, execution:ExecutionAdmission,
        dispatch_refresh_diamonds:bool, expected:Option<u64>, selected:Option<Vec<String>>,
    ) -> Result<Batch,String> {
        let operation = self.begin_owned_if_current(false, None, expected)?;
        self.phase("runningTask");
        let steps = ExecutionSteps::default();
        let execution = steps.observe(execution);
        let mut day=None;
        let mut result = Box::pin(self.manual_daily_in_context(
            &operation,
            generation,
            rid,
            &server_id,
            &execution,
            dispatch_refresh_diamonds, selected.as_deref(), &mut day, None, None,
        )).await;
        if let (Ok(first), Some(original_day)) = (&mut result, day) {
            let mut restarted=None::<std::time::Instant>;
            let mut read_retries=std::collections::BTreeSet::new();
            let mut prior_draws=0u64;
            let mut checked=std::collections::BTreeMap::<DailyRecheck,u8>::new();
            loop {
                let required=DailyRecheck::pending(first).filter(|_| execution.full_approval());
                let retry=if let Some(action)=required {
                    let count=checked.entry(action).or_default();
                    if *count>=action.limit(){break;}
                    *count+=1;
                    first.remaining.iter().filter(|k|k.as_str()!="actdaily").cloned().collect::<Vec<_>>()
                }else if let Some(keys)=manual_retry_keys_after(first,prior_draws) {
                    let progress=if keys.first().is_some_and(|k|k=="recruit"){
                        first.results.iter().find(|r|r.task=="recruit").map_or(0,|r|r.done as u64)
                    }else{0};
                    if !read_retries.insert((keys.first().cloned(),progress)){break;}
                    keys
                }else{break};
                let generation=first.generation;
                let resumed = async {
                    if required.is_some() {
                        let task=first.results.last().ok_or("缺少待复核任务")?.task;
                        execution.report_manual_daily(&first.role,task,ManualDailyPhase::Started,"等待原操作结算，重连后核对结果");
                    }
                    let delay=if matches!(required,Some(DailyRecheck::BossFight|DailyRecheck::ElementFight)){
                        std::time::Duration::from_secs(30)
                    }else if required == Some(DailyRecheck::Draw) && first.results.last()
                        .and_then(|row| row.evidence.iter().rev().find(|v| v.get("pending").is_some()))
                        .and_then(|fact| fact["nativeAttemptStates"].as_array()?.last())
                        .is_some_and(|attempt| attempt["family"] == "draw" && matches!(attempt["state"].as_str(), Some("ack" | "known"))) {
                        // An acknowledged draw still requires independent progress and roster evidence.
                        std::time::Duration::from_secs(61)
                    }else if matches!(required,Some(DailyRecheck::Arena|DailyRecheck::Guild|DailyRecheck::Endless|DailyRecheck::Cleanup|DailyRecheck::Draw)){
                        std::time::Duration::from_secs(181)
                    }else{std::time::Duration::ZERO};
                    let delay=if matches!(required,Some(DailyRecheck::Cleanup|DailyRecheck::Draw)) {
                        let elapsed=first.results.last().and_then(|row|row.evidence.last())
                            .and_then(|fact|fact["nativeAttemptStates"].as_array()?.last())
                            .filter(|attempt|attempt["pending"]==true)
                            .and_then(|attempt|attempt["elapsedSecs"].as_u64()).unwrap_or(0);
                        delay.saturating_sub(std::time::Duration::from_secs(elapsed))
                    } else {delay};
                    let delay=restarted.map_or(delay,|t|delay.max(std::time::Duration::from_secs(61).saturating_sub(t.elapsed())));
                    if !delay.is_zero(){
                        tokio::select!{
                            _=operation.cancel.cancelled()=>return Ok(None),
                            _=tokio::time::sleep(delay)=>{}
                        }
                    }
                    let next_generation = {
                        let mut held=self.context.lock().await;
                        let context=held.as_mut().filter(|c| c.generation==generation)
                            .ok_or("原会话已变化")?;
                        if (required!=Some(DailyRecheck::Donation) && context.session.as_ref().is_some_and(Session::is_connected))
                            || !self.auto_reconnect.load(Ordering::SeqCst)
                            || self.recovery_held.load(Ordering::SeqCst) {
                            return Ok::<Option<Batch>,String>(None);
                        }
                        self.active(&operation)?;
                        if required==Some(DailyRecheck::Donation) {
                            if let Some(session)=context.session.as_ref(){session.close().await;}
                        }
                        self.reconnect_context(context,&operation,false).await?;
                        self.active(&operation)?;
                        if !context.session.as_ref().is_some_and(Session::is_connected)
                            || !self.auto_reconnect.load(Ordering::SeqCst)
                            || self.recovery_held.load(Ordering::SeqCst) {
                            return Ok(None);
                        }
                        context.generation
                    };
                    restarted=Some(std::time::Instant::now());
                    self.phase("runningTask");
                    let mut bound_day=Some(original_day);
                    let attempt=first.results.last().filter(|r|r.task=="recruit")
                        .and_then(|r|r.evidence.iter().rev().find(|v|v.get("pending").is_some()))
                        .and_then(|v|v["nativeAttemptStates"].as_array()?.last()?["attempt"].as_str())
                        .and_then(|id|uuid::Uuid::parse_str(id).ok())
                        .or_else(||first.results.last().and_then(DailyRecheck::donation_attempt))
                        .or_else(||first.results.last().and_then(DailyRecheck::stone_attempt))
                        .or_else(||first.results.last().and_then(DailyRecheck::dispatch_attempt));
                    Box::pin(self.manual_daily_in_context(&operation,next_generation,rid,&server_id,
                        &execution,dispatch_refresh_diamonds,Some(&retry),&mut bound_day,required,attempt)).await.map(Some)
                }.await;
                match resumed {
                    Ok(Some(mut second))=>{
                        prior_draws=0;
                        for row in &mut second.results {
                            if let Some(old)=first.results.iter().find(|v|v.task==row.task) {
                                if row.task=="recruit" {prior_draws=old.done as u64;}
                                row.done+=old.done;
                                row.evidence.splice(0..0,old.evidence.iter().cloned());
                                row.detail=format!("断线前已确认 {} 次，重连后：{}",old.done,row.detail);
                            }
                        }
                        first.results.retain(|old|!second.results.iter().any(|r|r.task==old.task));
                        first.results.append(&mut second.results);
                        // Keep a prior task visible unless this retry actually reported it.
                        for key in &first.remaining {
                            if !second.remaining.contains(key) && !first.results.iter().any(|row|row.task==key && matches!(row.kind,Kind::Completed|Kind::Skipped)) {
                                second.remaining.push(key.clone());
                            }
                        }
                        if !second.remaining.is_empty() && second.stop_reason.is_none() {second.stop_reason=Some("重连后仍有未完成的日常项目".into());}
                        first.remaining=second.remaining;
                        first.generation=second.generation;
                        first.stop_reason=second.stop_reason;
                    }
                    Ok(None)=>break,
                    Err(e)=>{first.stop_reason=Some(format!("{}；日常重连未完成：{e}",first.stop_reason.as_deref().unwrap_or("连接中断")));break;},
                }
            }
        }
        let result = match result {
            Ok(mut batch) => {
                let mut record = crate::history::Record::from_batch(&batch);
                record.steps = steps.take();
                let id = record.id.clone();
                let path = execution
                    .reward_admission()
                    .journal_path
                    .with_file_name("run-history-v1.sqlite3");
                match tokio::task::spawn_blocking(move || {
                    crate::history::Store::new(&path).append(&record)
                })
                .await
                {
                    Ok(Ok(())) => batch.history_id = Some(id),
                    Ok(Err(reason)) => batch.history_error = Some(reason),
                    Err(_) => {
                        batch.history_error = Some("执行历史保存未完成，原任务凭据仍保留".into())
                    }
                }
                Ok(batch)
            }
            Err(reason) => Err(reason),
        };
        self.finish(&operation);
        result
    }

    async fn manual_daily_in_context(
        &self,
        operation: &Operation,
        generation: u64,
        rid: u32,
        server_id: &str,
        execution: &ExecutionAdmission,
        dispatch_refresh_diamonds: bool,
        retry:Option<&[String]>,
        bound_day:&mut Option<i64>,
        required:Option<DailyRecheck>,
        original_attempt:Option<uuid::Uuid>,
    ) -> Result<Batch, String> {
        let mut held = self.context.lock().await;
        let context = held
            .as_mut()
            .filter(|context| context.generation == generation)
            .ok_or("手动日常原会话已变化")?;
        let role = context
            .selected
            .as_ref()
            .filter(|role| role.rid == rid && role.server_id == server_id)
            .cloned()
            .ok_or("手动日常原角色已变化")?;
        let guard = context
            .account_guard
            .clone()
            .ok_or("手动日常需要已保存并绑定的当前账号")?;
        self.active(operation)?;
        super::super::legacy_process::ensure_absent()?;
        self.check_policy(operation).await?;
        self.license
            .lock()
            .await
            .check(&context.account, &role, chrono::Utc::now().timestamp())
            .map_err(|error| error.to_string())?;
        let session = context
            .session
            .as_ref()
            .filter(|session| session.is_connected())
            .ok_or("原连接已断开")?;
        let clock = session
            .observe_daily_preparation_clock(&operation.cancel)
            .await
            .map_err(|error| {
                format!("日常准备：读取游戏服务器时间失败，尚未开始执行任务。{error}")
            })?;
        let at = clock
            .server_time_for(session, NativeClockUse::MutationPreparation)
            .map_err(|error| {
                format!("日常准备：无法使用本次游戏服务器时间，尚未开始执行任务。{error}")
            })?;
        self.active(operation)?;
        let day=crate::spending::server_day(at).map_err(|e|e.to_string())?;
        if bound_day.is_some_and(|previous|previous!=day){return Err("重连后服务日已变化，未继续执行".into());}
        *bound_day=Some(day);
        let owner = DailyRole190::manual_remaining(
            execution,
            guard,
            &context.account,
            context.channel.id(),
            &role,
            session.scope_nonce(),
            at,
            dispatch_refresh_diamonds,retry,
        )?;
        let order = owner.complete_keys_v8()?;
        if execution.full_approval() && order.iter().any(|key|matches!(key.as_str(),
                "recruit"|"arena"|"guildboss"|"endless2"|"stonedun")) {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            if journal.daily_reset_needed(day).map_err(|e|e.to_string())? {
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                let read=|command|async move {session.request(codec,crate::transport::RequestSpec{
                    command,expected:command,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)
                },&serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())};
                let packets=[session.latest_role().await.ok_or("缺少当前角色")?,read(20030).await?,read(10400).await?,read(1199).await?];
                self.active(operation)?;
                settings.current()?;
                let n=journal.record_daily_reset(&packets,day).map_err(|e|format!("复核旧日免费次数失败：{e}"))?;
                if n>0 {
                    execution.report_manual_daily(&role,"actdaily",ManualDailyPhase::Started,
                        &format!("已核实 {n} 笔旧日免费操作的次数已重置，旧结果未计入今日"));
                }
            }
        }
        if execution.full_approval() && order.iter().any(|key|key=="actdaily" || key=="sign") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            if journal.expired_star_fight(at).map_err(|e|e.to_string())? {
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                let read=|command|async move {session.request(codec,crate::transport::RequestSpec {
                    command,expected:command,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)
                },&serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())};
                let role_packet=session.latest_role().await.ok_or("星际开拓复核缺少角色")?;
                let cycle=read(28602).await?;
                let clock=read(1199).await?;
                let now=clock.data.as_ref().and_then(|v|v["time"].as_i64()).ok_or("星际开拓复核缺少服务器时间")?;
                if now<at || crate::spending::server_day(now).ok()!=Some(day) {return Err("星际开拓复核服务日已变化".into());}
                self.active(operation)?;
                settings.current()?;
                journal.record_star_reset([role_packet,cycle,clock]).map_err(|e|format!("星际开拓周期复核未通过：{e}"))?;
                execution.report_manual_daily(&role,"interstellar",ManualDailyPhase::Deferred,
                    "已核实星际开拓进入新周期，旧战斗未计胜场或奖励");
            }
        }
        let check_recruit_reservation=order.iter().any(|key|matches!(key.as_str(),"recruit"|"arena"|"guildboss"|"endless2"|"stonedun"));
        if execution.full_approval() && (check_recruit_reservation || order.iter().any(|key|key=="equipmake")) {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            for key in ["equipmake","recruit"] {
                if !(key=="recruit" && check_recruit_reservation) && !order.iter().any(|k|k==key) {continue;}
                self.active(operation)?;
                settings.current()?;
                if key=="equipmake" && journal.equipment_attempted_today(day).map_err(|e|e.to_string())? {
                    let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                    let read=|command|async move {session.request(codec,crate::transport::RequestSpec{
                        command,expected:command,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)
                    },&serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())};
                    let packets=[session.latest_role().await.ok_or("装备复核缺少角色")?,read(10400).await?,read(1199).await?];
                    self.active(operation)?;
                    settings.current()?;
                    journal.observe_equipment_objective(day,packets).map_err(|e|format!("合成任务尚未核实，未重复合成：{e}"))?;
                    execution.report_manual_daily(&role,key,ManualDailyPhase::Completed,"已复核今日合成任务奖励已领取，未重复合成");
                }
                let count=if key=="equipmake" {journal.expire_unhanded_equipment(at,day)}
                    else {journal.expire_unwired_recruit(at,day)}
                    .map_err(|e|format!("日常准备：{key} 过期预约复核失败：{e}"))?;
                if count>0 {
                    execution.report_manual_daily(&role,key,ManualDailyPhase::Started,
                        &format!("已核实 {count} 笔过期预约未发送，重新读取当前任务"));
                }
            }
        }
        let mut recovered_boss=None;
        let mut recovered_heaven=None;
        if execution.full_approval() && order.iter().any(|key|key=="bossrealm") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if journal.bossrealm_pending().map_err(|e|e.to_string())? {
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                let read=|command|async move {session.request(codec,crate::transport::RequestSpec{command,expected:command,
                    effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                    &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())};
                let claim=journal.daily_boss_claim_pending(day).map_err(|e|e.to_string())?;
                let action=if claim {DailyRecheck::BossClaim} else {DailyRecheck::BossFight};
                if required.is_some_and(|r| r!=action){return Err("BOSS秘境原记录与中断步骤不一致".into());}
                let first=read(31000).await?;
                let observation=if claim {
                    session.request(codec,crate::transport::RequestSpec{command:10300,expected:10302,
                        effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                        &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())?
                }else{read(20030).await?};
                let packets=[first,observation,read(31000).await?,read(1199).await?];
                let panel=packets[2].data.as_ref().ok_or("BOSS秘境面板缺失")?;
                let idle=packets[1].data.as_ref().ok_or("缺少战斗状态")?;
                let hp=panel["list"].as_array().into_iter().flatten().filter(|v|v["endtime"].as_u64().unwrap_or(0)>0)
                    .map(|v|format!("秘境 {} 血量 {} 状态 {}",v["id"],v["hp"],v["status"])).collect::<Vec<_>>();
                let state=if claim{format!("钻石 {}，金币 {}",idle["gold"],idle["coin"])}else{format!("战斗中 {}",idle["is_in_combat"])};
                execution.report_manual_daily(&role,"bossrealm",ManualDailyPhase::Started,&format!(
                    "BOSS秘境复核：剩余 {} 次，{}，{}",panel["num"],state,hp.join("；")));
                let damage=journal.settle_daily_boss(day,&packets,||{
                    self.active(operation)?;
                    settings.current()?;
                    owner.check_native_time190(at)?;
                    context.account_guard.as_ref().ok_or("BOSS秘境复核需要已绑定账号")?
                        .require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())
                }).map_err(|e|format!("BOSS秘境原挑战尚未核实，未重复挑战：{e}"))?;
                let detail=if claim{"已核实 BOSS 秘境奖励已领及钻石、金币到账".into()}else{format!("已核实 BOSS 秘境血量减少 {damage}，消耗 1 次免费挑战")};
                execution.report_manual_daily(&role,"bossrealm",ManualDailyPhase::Completed,&detail);
                recovered_boss=Some((action,detail));
            }
        }
        if execution.full_approval() && order.iter().any(|key|key=="heaven") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if journal.heaven_pending().map_err(|e|e.to_string())? {
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                let read=|command|async move {session.request(codec,crate::transport::RequestSpec{command,expected:command,
                    effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                    &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())};
                let sweep=journal.daily_heaven_sweep_pending(day).map_err(|e|e.to_string())?;
                let action=if sweep {DailyRecheck::HeavenSweep} else {DailyRecheck::HeavenDraw};
                if required.is_some_and(|r| r!=action){return Err("天界原记录与中断步骤不一致".into());}
                let panel=if sweep {25200}else{25219};
                let mut packets=vec![read(panel).await?];
                packets.extend(session.bag_page(10500,&operation.cancel).await.map_err(|e|e.to_string())?);
                packets.push(read(panel).await?);
                if sweep {
                    let wallet=session.request(codec,crate::transport::RequestSpec{command:10300,expected:10302,
                        effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                        &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
                    packets.push(wallet);
                }
                packets.push(read(1199).await?);
                let counts=if sweep{vec![format!("天界扫荡复核：剩余 {} 次",packets[0].data.as_ref().ok_or("缺少天界面板")?["count"])]}
                    else{packets[0].data.as_ref().and_then(|v|v["recruit_list"].as_array()).ok_or("天界祈祷面板缺失")?
                    .iter().map(|v|format!("第 {} 组剩余 {}，累计 {}",v["group_id"],v["free_times"],v["all_award_count"])).collect::<Vec<_>>()};
                execution.report_manual_daily(&role,"heaven",ManualDailyPhase::Started,&counts.join("；"));
                let group=journal.settle_daily_heaven(day,&packets,||{
                    self.active(operation)?;
                    settings.current()?;
                    owner.check_native_time190(at)?;
                    context.account_guard.as_ref().ok_or("天界复核需要已绑定账号")?
                        .require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())
                }).map_err(|e|format!("天界副本原尝试尚未核实，未重发：{e}"))?;
                let detail=if sweep{"已核实天界免费扫荡次数和奖励到账".into()}else{format!("已核实天界第 {group} 组免费祈祷和奖励到账")};
                execution.report_manual_daily(&role,"heaven",ManualDailyPhase::Completed,&detail);
                recovered_heaven=Some((action,detail));
            }
        }
        let mut recovered_fight=None;
        if execution.full_approval() && order.iter().any(|key|key=="element") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let settings=execution.daily_complete_original()?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if journal.element_pending().map_err(|e|e.to_string())? {
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                let read=|command|async move {session.request(codec,crate::transport::RequestSpec{command,expected:command,
                    effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                    &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())};
                let first=read(25000).await?;
                let idle=read(20030).await?;
                let packets=[first,read(25000).await?,read(1199).await?];
                let panel=packets[1].data.as_ref().ok_or("陣營秘境面板缺失")?;
                execution.report_manual_daily(&role,"element",ManualDailyPhase::Started,
                    &format!("陣營秘境复核：余 {} 次，当前进度 {:?}",panel["num"],panel["list"].as_array().into_iter().flatten()
                        .filter(|v|v["endtime"].as_i64().unwrap_or(0)>at).map(|v|v["boss_id"].as_u64()).collect::<Vec<_>>()));
                let stage=journal.settle_daily_element_fight(day,&packets,&idle,||{
                    self.active(operation)?;
                    settings.current()?;
                    owner.check_native_time190(at)?;
                    context.account_guard.as_ref().ok_or("陣營秘境复核需要已绑定账号")?
                        .require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())
                }).map_err(|e|format!("陣營秘境原挑战尚未核实，未重打：{e}"))?;
                let Some(stage)=stage else {return Err("陣營秘境战斗已结束，次数和关卡均未变化，本轮不重打".into());};
                execution.report_manual_daily(&role,"element",ManualDailyPhase::Completed,&format!("已核实陣營秘境第 {stage} 关通关和次数扣减"));
                recovered_fight=Some(stage);
            }
        }
        let mut verified_native=None;
        if let Some(expected)=required.filter(|r|!matches!(r,DailyRecheck::Arena|DailyRecheck::Guild|DailyRecheck::Endless|DailyRecheck::Donation)) {
            let verified=match expected {
                DailyRecheck::DispatchRecorded=>{
                    if !execution.full_approval() || dispatch_refresh_diamonds || !order.iter().any(|k|k=="dispatch") {
                        return Err("派遣复核仅限关闭钻石刷新的原日常".into());
                    }
                    let settings=execution.daily_complete_original()?;
                    let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
                    let journal=crate::receipts::Journal::new(&settings.reward_journal_path());
                    let pending=journal.accepted_dispatch(&identity,&role,settings.source().ok_or("缺少原派遣目录")?,day)?
                        .ok_or("未找到原派遣应答")?;
                    if !pending.matches_recorded(original_attempt.ok_or("缺少原派遣编号")?,day) {
                        return Err("派遣原回执或消耗未核清".into());
                    }
                    let _lease=settings.mutation_lease()?;
                    settings.current()?;
                    let selected=context.account_guard.as_ref().ok_or("派遣复核缺少账号绑定")?;
                    selected.require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
                    let _permit=selected.send_permit().map_err(|e|e.to_string())?;
                    self.active(operation)?;
                    pending.finish_recorded()?;
                    true
                }
                DailyRecheck::StoneSweep=>{
                    let account=context.account_guard.as_ref().ok_or("副本复核缺少原账号")?;
                    owner.check_native_time190(at)?;
                    let saved=execution.stonedun_readback_admission(account,&context.account,context.channel.id(),&role,day)?;
                    let source=execution.stonedun_source_context(&saved,account)?;
                    let journal=crate::economic::Journal::for_role(&source.journal_path(),source.identity(),role.rid,&role.server_id)
                        .map_err(|e|e.to_string())?;
                    let pending=journal.stonedun_pending().map_err(|e|e.to_string())?;
                    let [row]=pending.as_slice() else{return Err("缺少唯一的副本待核对记录".into());};
                    if original_attempt.is_none() || row["id"].as_str().and_then(|id|uuid::Uuid::parse_str(id).ok())!=original_attempt
                        || row["day"]!=day || row["before"]["proposal"]["attempt"]["cost"]!=0
                        || row["before"]["proposal"]["command"]!=13032
                        || !((row["state"]=="handed" && row["ack"].is_null())
                            || (matches!(row["state"].as_str(),Some("known"|"acknowledged"))
                                && row["ack"]["packet"]["command"]==13032)) {
                        return Err("副本原扫荡与当前免费应答不匹配".into());
                    }
                    journal.recheck_free_sweep(&source,session,&operation.cancel).await?;
                    self.active(operation)?;
                    journal.stonedun_pending().map_err(|e|e.to_string())?.is_empty()
                }
                DailyRecheck::Draw|DailyRecheck::Cleanup=>{
                    if !execution.full_approval() || !order.iter().any(|k|k=="recruit") {return Err("招募复核缺少原日常任务".into());}
                    let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
                    let journal=crate::economic::Journal::for_role(&execution.daily_complete_original()?.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                    let pending=journal.recruit_pending().map_err(|e|e.to_string())?;
                    let [row]=pending.as_slice() else{return Err("未找到唯一的招募原记录".into());};
                    let family=if expected==DailyRecheck::Draw{"draw"}else{"cleanup"};
                    if original_attempt.is_none() || row["id"].as_str().and_then(|id|uuid::Uuid::parse_str(id).ok())!=original_attempt ||
                       row["family"]!=family || row["before"]["day"]!=day || row["before"]["amount"]!=0 ||
                       row["before"]["rid"]!=role.rid || row["before"]["server"]!=role.server_id {
                        return Err("原招募记录与本次角色、日期或消耗不符".into());
                    }
                    self.check_daily_recruit(context,operation,execution).await?;
                    self.active(operation)?;
                    journal.recruit_pending().map_err(|e|e.to_string())?.is_empty()
                }
                DailyRecheck::Arena|DailyRecheck::Guild|DailyRecheck::Endless|DailyRecheck::Donation=>false,
                DailyRecheck::ElementFight=>recovered_fight.is_some(),
                DailyRecheck::HeavenDraw|DailyRecheck::HeavenSweep=>
                    recovered_heaven.as_ref().is_some_and(|(action,_)|*action==expected),
                DailyRecheck::BossFight|DailyRecheck::BossClaim=>
                    recovered_boss.as_ref().is_some_and(|(action,_)|*action==expected),
            };
            if !verified {return Err("原步骤没有匹配的结算记录，未继续操作".into());}
        }
        if execution.full_approval() && order.iter().any(|key|key=="dispatch") {
            let settings=execution.daily_complete_original()?;
            let source=settings.source().ok_or("缺少派遣原工作区")?;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let journal=crate::receipts::Journal::new(&settings.reward_journal_path());
            if let Some(pending)=journal.accepted_dispatch(&identity,&role,source,day)? {
                if pending.is_past_nonpaid(day) && !dispatch_refresh_diamonds {
                    let _lease=settings.mutation_lease()?;
                    settings.current()?;
                    let selected=context.account_guard.as_ref().ok_or("派遣复核缺少账号绑定")?;
                    selected.require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
                    let _permit=selected.send_permit().map_err(|e|e.to_string())?;
                    self.active(operation)?;
                    pending.archive_past(day)?;
                    execution.report_manual_daily(&role,"dispatch",ManualDailyPhase::Started,
                        "已核对往日非钻石派遣的成功应答，未计入今日消耗，重新读取订单");
                } else if pending.has_costs() {
                    let _lease=settings.mutation_lease()?;
                    settings.current()?;
                    let selected=context.account_guard.as_ref().ok_or("派遣复核缺少账号绑定")?;
                    selected.require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
                    let _permit=selected.send_permit().map_err(|e|e.to_string())?;
                    self.active(operation)?;
                    pending.finish_recorded()?;
                    execution.report_manual_daily(&role,"dispatch",ManualDailyPhase::Completed,
                        "已核对原派遣应答、订单与完整消耗记录，未重发");
                } else {
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                let read=||async{
                    let packet=session.request(codec,crate::transport::RequestSpec{command:23800,expected:23800,
                        effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6)},
                        &serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
                    crate::economic_resources::complete_native_packet(codec,&packet).cloned().map_err(|e|e.to_string())
                };
                let orders=read().await?;
                let wallet=session.latest_assets().await.and_then(|s|s.data).ok_or("派遣复核缺少当前资产")?;
                if orders!=read().await? || session.latest_assets().await.and_then(|s|s.data).as_ref()!=Some(&wallet) {
                    return Err("派遣复核期间资产或订单变化，未再次刷新".into());
                }
                let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                let _lease=settings.mutation_lease()?;
                settings.current()?;
                owner.check_native_time190(now)?;
                let selected=context.account_guard.as_ref().ok_or("派遣复核缺少账号绑定")?;
                selected.require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
                let _permit=selected.send_permit().map_err(|e|e.to_string())?;
                if !session.is_connected() || context.generation!=generation {return Err("派遣复核连接已变化".into());}
                self.active(operation)?;
                let gate=crate::spending::Gate::new(&settings.journal_path(),&context.account,context.channel.id(),
                    role.rid,&role.server_id,crate::spending::Policy::default()).map_err(|e|e.to_string())?;
                let detail=format!("派遣复核：免费已用 {}，非免费已用 {}，当前钻石 {}，情报 {}",
                    orders["free_times"],orders["coin_times"],wallet["gold"],wallet["energy"]);
                execution.report_manual_daily(&role,"dispatch",ManualDailyPhase::Started,&detail);
                let assignment=pending.is_assignment();
                let free_refresh=pending.is_free_refresh();
                pending.settle(&gate,orders,wallet,now)?;
                execution.report_manual_daily(&role,"dispatch",ManualDailyPhase::Completed,if assignment{
                    "原派单已通过订单、伙伴和情报复核，未重发"
                }else if free_refresh{"免费刷新已核对订单和余额，未扣钻、未重发"}
                else{"派遣原刷新已通过订单和余额复核，扣款 30 钻，未重发"});
                }
            }
        }
        if execution.full_approval() && order.iter().any(|key| *key=="donate") {
            let settings=execution.daily_complete_original()?;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if let Some(id)=journal.donation_to_recheck(day).map_err(|e|e.to_string())? {
                if required==Some(DailyRecheck::Donation) && (original_attempt.is_none() || uuid::Uuid::parse_str(&id).ok()!=original_attempt){
                    return Err("捐献复核凭据与原请求不符".into());
                }
                let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;
                for command in [13518,13523] {
                    self.active(operation)?;
                    session.request(codec,crate::transport::RequestSpec{command,expected:command,effect:crate::transport::Effect::ReadOnly,
                        timeout:std::time::Duration::from_secs(6)},&serde_json::json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
                }
                let observed=session.donation_observation(&operation.cancel).await.map_err(|e|e.to_string())?;
                let clock=session.observe_daily_preparation_clock(&operation.cancel).await.map_err(|e|e.to_string())?;
                let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                let _lease=settings.mutation_lease()?;
                let account=context.account_guard.as_ref().ok_or("捐献复核缺少原账号")?;
                account.require_original(&context.account,context.channel.id(),&role).map_err(|e|e.to_string())?;
                let _permit=account.send_permit().map_err(|e|e.to_string())?;
                journal.verify_donation_login(&id,day,now,&observed,||{
                    self.active(operation)?;
                    settings.current()?;
                    crate::run_scope::RunScope::from_native(session,&role,now,&clock).map_err(|e|e.to_string())?;
                    Ok(())
                }).map_err(|e|format!("捐献原记录未核实，未重复扣款：{e}"))?;
                if required==Some(DailyRecheck::Donation){verified_native=required;}
            }
        }
        if execution.full_approval() && order.iter().any(|key| *key=="tower") {
            let settings=execution.daily_complete_original()?;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let journal=crate::economic::Journal::for_role(&settings.journal_path(),&identity,role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            if journal.pending_daily_sweep(day).map_err(|e|e.to_string())? {
                let (observed,clock)=session.read_tower_set_with_wallet(&operation.cancel,true).await.map_err(|e|e.to_string())?.into_parts();
                let check=|| {
                    self.active(operation)?;
                    let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                    if crate::spending::server_day(now).map_err(|e|e.to_string())?!=day {return Err(String::from("爬塔复核服务日变化"));}
                    crate::run_scope::RunScope::from_native(session,&role,now,&clock).map_err(|e|e.to_string())?;
                    Ok(())
                };
                journal.recheck_tower_sweep(day,&observed,check).map_err(|e|format!("爬塔扫荡待核实，未重发：{e}"))?;
            }
        }
        if execution.full_approval() && order.iter().any(|key| *key=="arena") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let journal=crate::economic::Journal::for_role(&execution.arena235_original()?.journal_path(),
                &identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if journal.daily_arena_ack_pending(crate::spending::server_day(at).map_err(|e|e.to_string())?)
                .map_err(|e|e.to_string())? {
                let clock=session.observe_daily_preparation_clock(&operation.cancel).await
                    .map_err(|e|format!("竞技场复核读取时间失败：{e}"))?;
                let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                if crate::spending::server_day(now).map_err(|e|e.to_string())?!=day {return Err("竞技场复核前服务日已变化".into());}
                let scope=crate::run_scope::RunScope::from_native(session,&role,now,&clock)
                    .map_err(|e|format!("竞技场复核角色或时间已变：{e}"))?;
                let admission=self.bind_arena235(context,operation,execution,&scope,&clock,
                    &crate::run_scope::Constraints::role_day()).map_err(|e|format!("竞技场复核准备失败：{e}"))?;
                session.recheck_daily_arena(admission,&operation.cancel).await
                    .map_err(|e|format!("日常准备：上次竞技场结果待核实，未再次挑战。{e}"))?;
                if required==Some(DailyRecheck::Arena){verified_native=required;}
                self.active(operation)?;
            }
        }
        if execution.full_approval() && order.iter().any(|key| *key=="guildboss") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let journal=crate::economic::Journal::for_role(&execution.guildboss_original()?.journal_path(),
                &identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if let Some(attempt)=journal.daily_guildboss_ack(day).map_err(|e|e.to_string())? {
                let clock=session.observe_daily_preparation_clock(&operation.cancel).await.map_err(|e|e.to_string())?;
                let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                if crate::spending::server_day(now).map_err(|e|e.to_string())?!=day {return Err("公会首领复核前服务日已变化".into());}
                let scope=crate::run_scope::RunScope::from_native(session,&role,now,&clock)?;
                let admission=self.bind_guildboss(context,operation,execution,&scope,&clock,
                    &crate::run_scope::Constraints::role_day())?;
                session.recheck_daily_guildboss(admission,&operation.cancel,attempt).await
                    .map_err(|e|format!("日常准备：原公会首领操作待核实，未重发。{e}"))?;
                if required==Some(DailyRecheck::Guild){verified_native=required;}
                self.active(operation)?;
            }
        }
        if execution.full_approval() && order.iter().any(|key| *key=="endless2") {
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id)
                .map_err(|e|e.to_string())?;
            let original=execution.endless2_original()?;
            let journal=crate::economic::Journal::for_role(&original.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
            if let Some(attempt)=journal.daily_endless_ack(day).map_err(|e|e.to_string())? {
                let legacy=if execution.endless2_options()?.writes(){
                    Some(Arc::new(crate::legacy_admission::endless2::EndlessGuard::capture(&original,&identity)?))
                }else{None};
                let clock=session.observe_daily_preparation_clock(&operation.cancel).await.map_err(|e|e.to_string())?;
                let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
                if crate::spending::server_day(now).map_err(|e|e.to_string())?!=day {return Err("无尽复核前服务日已变化".into());}
                let scope=crate::run_scope::RunScope::from_native(session,&role,now,&clock)?;
                let admission=self.bind_endless2(context,operation,execution,&scope,&clock,
                    &crate::run_scope::Constraints::role_day(),None,legacy)?;
                session.recheck_daily_endless(admission,&operation.cancel,attempt).await
                    .map_err(|e|format!("日常准备：无尽试炼参与待核实，未重复挑战。{e}"))?;
                if required==Some(DailyRecheck::Endless){verified_native=required;}
                self.active(operation)?;
            }
        }
        if matches!(required,Some(DailyRecheck::Arena|DailyRecheck::Guild|DailyRecheck::Endless|DailyRecheck::Donation)) && verified_native!=required {
            return Err("未查到本角色当天对应的待结记录，未继续操作".into());
        }
        let remaining = order
            .iter()
            .map(|key| display_key(key).map(str::to_owned))
            .collect::<Result<Vec<_>, String>>()?;
        let mut batch = Batch {
            role,
            generation,
            remaining,
            results: vec![],
            resources: None,
            stop_reason: None,
            history_id: None,
            history_error: None,
            inventory: None,
            recruit180: vec![],
        };
        for (key, fence) in owner.manual_exclusions()? {
            let task = display_key(key)?;
            batch.remaining.push(task.to_owned());
            let outcome = match fence {
                Some(reason) => {
                    ManualOutcome::pending(ResultSummary::failure(task, reason.to_owned()))
                }
                None => ManualOutcome::skipped(task, "该项目按原日常设置排除，本轮未执行"),
            };
            outcome.publish(&mut batch, execution);
        }
        let run = crate::spending::scope_full_approval(
            execution.full_approval(),
            Box::pin(async {
                for key in order {
                    self.active(operation)?;
                    let task = display_key(key)?;
                    if owner.complete_step_reported_v8(key)?.is_none()
                        && !owner.complete_step_may_begin_v8(key)?
                    {
                        owner.complete_step_not_started_v8(key)?;
                        ManualOutcome::skipped(task, "原日常的前置条件未满足，本轮未执行")
                            .publish(&mut batch, execution);
                        continue;
                    }
                    execution.report_manual_daily(
                        &batch.role,
                        task,
                        ManualDailyPhase::Started,
                        "开始检查并执行",
                    );
                    let step = self
                        .complete_daily_step_boxed(context, operation, execution, &owner, key)
                        .await;
                    let mut step = match step {
                        Ok(step) => step,
                        Err(reason) => {
                            let entered = owner.complete_step_entered_v8(key) != Ok(false);
                            ManualOutcome::interrupted(task, reason.clone(), entered)
                                .publish(&mut batch, execution);
                            return Err(reason);
                        }
                    };
                    step.summary.task = task;
                    let recovered=match task {
                        "bossrealm"=>recovered_boss.as_ref(),
                        "heaven"=>recovered_heaven.as_ref(),
                        _=>None,
                    };
                    if let Some((_,detail))=recovered {
                        step.summary.done+=1;
                        step.summary.detail=format!("{detail}；本次复查：{}",step.summary.detail);
                    }
                    if task=="element" {
                        if let Some(stage)=recovered_fight {
                            step.summary.done+=1;
                            step.summary.detail=format!("重连核实第 {stage} 关；{}",step.summary.detail);
                        }
                    }
                    match owner.complete_step_reported_v8(key) {
                        Ok(Some(fact)) if !step.pending => {
                            let outcome = ManualOutcome::verified(
                                step.summary,
                                fact.disposition(),
                                fact.remaining(),
                            );
                            let unresolved = outcome.row.kind == Kind::Pending
                                && fact.disposition() != StepDisposition::HistoricalFence;
                            let failed=outcome.row.kind==Kind::Failed;
                            outcome.publish(&mut batch, execution);
                            if failed && !context.session.as_ref().is_some_and(Session::is_connected) {
                                return Err(format!("{task} 连接中断，后续步骤尚未开始"));
                            }
                            if unresolved {
                                return Err(format!("{task} 本次执行结果待核实，已停止后续步骤"));
                            }
                        }
                        // Dispatch has its own receipt even if the adjacent idle step did not finish.
                        Ok(Some(fact)) if key == "dispatch" => {
                            ManualOutcome::verified(
                                step.summary,
                                fact.disposition(),
                                fact.remaining(),
                            )
                            .publish(&mut batch, execution);
                            let reason = "派遣已有结果，独立挂机步骤仍待核实";
                            ManualOutcome::pending(ResultSummary::failure(
                                "hangji",
                                reason.to_owned(),
                            ))
                            .publish(&mut batch, execution);
                            return Err(reason.to_owned());
                        }
                        missing => {
                            let reason = missing.err().unwrap_or_else(|| {
                                if step.pending {
                                    "已开始的步骤仍待核实"
                                } else {
                                    "原生步骤未返回结果"
                                }
                                .to_owned()
                            });
                            ManualOutcome::missing(step.summary, &reason)
                                .publish(&mut batch, execution);
                            return Err(reason);
                        }
                    }
                }
                Ok::<(), String>(())
            }),
        )
        .await;
        batch.stop_reason = match (run, owner.close_manual()) {
            (Ok(()), Ok(())) if batch.remaining.is_empty() => None,
            (Ok(()), Ok(())) => Some("日常还有未完成或待核实的项目".into()),
            (Err(reason), Ok(())) => Some(reason),
            (run, Err(reason)) => {
                if !batch.results.iter().any(|row| row.kind == Kind::Pending) {
                    batch.results.push(
                        ManualOutcome::pending(ResultSummary::failure("actchain", reason.clone()))
                            .row,
                    );
                }
                let detail = format!("日常未结清：{reason}");
                Some(match run {
                    Err(cause) => format!("{cause}；{detail}"),
                    Ok(()) => detail,
                })
            }
        };
        Ok(batch)
    }
}

// Only repeat a positively settled prefix followed by a failed read. The
// original native journals decide what is left. Never resume a pending write.
#[cfg(test)]
fn manual_retry_keys(batch:&Batch)->Option<Vec<String>> {
    manual_retry_keys_after(batch,0)
}
fn manual_retry_keys_after(batch:&Batch,prior_draws:u64)->Option<Vec<String>> {
    use crate::daily_complete::profile::KEYS;
    if !batch.remaining.iter().any(|k|k=="actdaily") || batch.stop_reason.is_none()
        || batch.results.iter().any(|row| row.kind==Kind::Pending ||
            crate::history::Verification::from_summary(row).is_some()) {return None;}
    // A disconnected session can leave a second failure row before dailygift starts.
    let unsent_sign=matches!(batch.results.as_slice(),[sign,gift]
        if sign.task=="sign" && sign.kind==Kind::Failed && sign.done==0
        && sign.evidence.len()==2 && sign.evidence[0]["command"]==14100
        && sign.evidence[0]["reply"]["status"]==0
        && sign.evidence[1]==serde_json::json!({"command":14101,"attempted":false,"confirmed":false,"notSent":true})
        && gift.task=="dailygift" && gift.kind==Kind::Failed && gift.done==0
        && gift.evidence.is_empty() && gift.detail=="Original complete DAILY Session ended"
        && batch.remaining.first().is_some_and(|k|k=="sign")
        && batch.remaining.get(1).is_some_and(|k|k=="dailygift"));
    let mut interrupted=unsent_sign;
    for row in &batch.results {
        if unsent_sign {break;}
        if !batch.remaining.iter().any(|k|k==row.task) {continue;}
        if row.task=="recruit" {
            let e=row.evidence.last()?;
            let n=e["settledDraws"].as_u64()?;
            if row.kind!=Kind::Failed || e["kind"]!="original-configured-native-invocation" || e["end"]!="Failed"
                || e["readInterrupted"]!=true || e["dailyMode"]!=true || e["dailyQuestComplete"]!=false
                || ["UnknownWrite","pending","attemptObservationUncertain","cleanupSinkPoisoned","cleanupMutated","grantsReplay"].iter().any(|k|e[*k]!=false)
                || n==0 || prior_draws.checked_add(n)?!=row.done as u64 || row.done>=3
                || n!=e["confirmedPrefix"].as_u64()? || n>=e["plannedDraws"].as_u64()?
                || e["nativeAttemptStates"].as_array()?.len() as u64!=n
                || e["nativeAttemptStates"].as_array()?.iter().any(|a|a["pending"]!=false||a["settled"]!=true||a["grantsReplay"]!=false) {return None;}
            interrupted=true;
            continue;
        }
        if row.task=="dispatch" && !row.evidence.iter().any(|e|e["dispatchNoAssignmentsOrRefresh"]==true) {return None;}
        if row.kind!=Kind::Failed || !matches!(row.task,"arena"|"guildboss"|"endless2"|"dispatch"|"element"|"heaven"|"bossrealm")
            || (row.done>0 && !matches!(row.task,"arena"|"guildboss")) {return None;}
        interrupted=true;
    }
    let retry=batch.remaining.iter().filter(|k|k.as_str()!="actdaily").cloned().collect::<Vec<_>>();
    if !interrupted || retry.is_empty() || retry.iter().any(|k|!KEYS.contains(&k.as_str())) {return None;}
    Some(retry)
}

#[cfg(test)]
mod manual_daily_outcomes {
    #[test]
    fn dispatch_attempt_only_uses_latest_unpaid_receipt() {
        let id=uuid::Uuid::new_v4();
        let mut row=ResultSummary::failure("dispatch","interrupted".into());
        row.evidence=vec![serde_json::json!({"phase":"assignment-refresh","result":{"actions":[{
            "kind":"dispatch-original-actor-single-action","receiptPending":true,
            "wireStarted":true,"operationConfirmed":false,"grantsReplay":false,
            "draft":{"action":"TicketRefresh","configuredDiamonds":0},"receiptId":id.simple().to_string()
        }]}}),serde_json::json!({"unknownWrite":true})];
        assert_eq!(DailyRecheck::dispatch_attempt(&row),Some(id));
        row.evidence[0]["result"]["actions"][0]["draft"]["configuredDiamonds"]=serde_json::json!(30);
        assert_eq!(DailyRecheck::dispatch_attempt(&row),None);
        row.evidence[0]["result"]["actions"][0]["draft"]["configuredDiamonds"]=serde_json::json!(0);
        row.evidence[0]["result"]["actions"][0]["receiptId"]=serde_json::Value::Null;
        assert_eq!(DailyRecheck::dispatch_attempt(&row),None);
    }
    #[test]
    fn stone_attempt_only_selects_pending_free_sweeps() {
        let mut row=ResultSummary::failure("stonedun","interrupted".into());
        let id=uuid::Uuid::new_v4();
        let fact=serde_json::json!({"kind":"stonedun-original-full-invocation",
            "unresolved":true,"paid":0,"spentGold":0,"steps":[{
                "receiptPending":true,"requiredGold":0,"wireStarted":true,
                "attempt":{"command":13032,"attemptOwner":id.to_string()},"grantsReplay":false
            }]});
        row.evidence.push(fact.clone());
        assert_eq!(DailyRecheck::stone_attempt(&row),Some(id));
        for (path,value) in [
            ("/steps/0/requiredGold",serde_json::json!(50)),
            ("/steps/0/wireStarted",serde_json::json!(false)),
            ("/steps/0/attempt/command",serde_json::json!(13031)),
            ("/steps/0/receiptPending",serde_json::json!(false)),
            ("/paid",serde_json::json!(1)),
        ] {
            let mut changed=fact.clone();
            *changed.pointer_mut(path).unwrap()=value;
            row.evidence.push(changed);
            assert_eq!(DailyRecheck::stone_attempt(&row),None,"{path}");
        }
    }
    #[test]
    fn manual_resume_unsent_sign_then_session_end(){
        let mut sign=ResultSummary::failure("sign","NotSent".into());
        sign.evidence=vec![serde_json::json!({"command":14100,"reply":{"day":18,"status":0}}),serde_json::json!({"command":14101,"attempted":false,"confirmed":false,"notSent":true})];
        let gift=ResultSummary::failure("dailygift","Original complete DAILY Session ended".into());
        let mut batch=Batch{role:crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80},generation:1,resources:None,results:vec![sign,gift],remaining:vec!["sign".into(),"dailygift".into(),"actdaily".into()],stop_reason:Some("disconnect".into()),history_id:None,history_error:None,inventory:None,recruit180:vec![]};
        assert_eq!(manual_retry_keys(&batch).unwrap(),["sign","dailygift"]);
        batch.results[0].evidence[1]["attempted"]=serde_json::json!(true);
        assert!(manual_retry_keys(&batch).is_none());
        batch.results[0].evidence[1]["attempted"]=serde_json::json!(false);
        batch.results[0].kind=Kind::Pending;
        assert!(manual_retry_keys(&batch).is_none());
    }
    #[test]
    fn manual_resume_recruit_requires_settled_prefix() {
        let mut row=ResultSummary::failure("recruit","读取中断".into());
        row.done=1;
        row.evidence.push(serde_json::json!({"kind":"original-configured-native-invocation","end":"Failed","readInterrupted":true,"dailyMode":true,"dailyQuestComplete":false,"UnknownWrite":false,"pending":false,"attemptObservationUncertain":false,"cleanupSinkPoisoned":false,"cleanupMutated":false,"grantsReplay":false,"settledDraws":1,"confirmedPrefix":1,"plannedDraws":2,"nativeAttemptStates":[{"pending":false,"settled":true,"grantsReplay":false}]}));
        let mut batch=Batch{role:crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80},generation:1,resources:None,results:vec![row],remaining:vec!["recruit".into(),"actdaily".into()],stop_reason:Some("读取中断".into()),history_id:None,history_error:None,inventory:None,recruit180:vec![]};
        assert_eq!(manual_retry_keys(&batch).unwrap(),["recruit"]);
        batch.results[0].done=2;
        assert!(manual_retry_keys(&batch).is_none());
        assert_eq!(manual_retry_keys_after(&batch,1).unwrap(),["recruit"]);
        batch.results[0].done=3;
        assert!(manual_retry_keys_after(&batch,2).is_none());
        batch.results[0].done=1;
        batch.results[0].evidence[0]["nativeAttemptStates"][0]["settled"]=false.into();
        assert!(manual_retry_keys(&batch).is_none());
    }
    use super::*;
    #[test]
    fn donation_reconnect_needs_saved_ack_and_exact_owner() {
        let mut row=ResultSummary::failure("donate","pending".into());
        let id=uuid::Uuid::new_v4();
        let original=serde_json::json!({"permit":id.simple().to_string(),"unknown":true,"unknownWrite":true,
            "confirmed":false,"unknownEvidenceSaved":true,"wireCursor":38,"ackCursor":42});
        row.evidence.push(original.clone());
        assert_eq!(DailyRecheck::donation_attempt(&row),Some(id));
        for (key,bad) in [("permit",serde_json::json!("")),("ackCursor",serde_json::json!(38)),("wireCursor",serde_json::json!(0)),
            ("unknownEvidenceSaved",serde_json::json!(false)),("confirmed",serde_json::json!(true))] {
            row.evidence[0]=original.clone(); row.evidence[0][key]=bad;
            assert!(DailyRecheck::donation_attempt(&row).is_none());
        }
        row.evidence[0]=original;row.task="tower";
        assert!(DailyRecheck::donation_attempt(&row).is_none());
    }
    #[test]
    fn manual_recheck_requires_the_latest_matching_native_action() {
        let mut row=ResultSummary::failure("bossrealm","中断".into());
        row.kind=Kind::Pending;
        row.evidence.push(serde_json::json!({"kind":"bossrealm-native-full-owner-v1",
            "pending":true,"attemptedCommands":[31001]}));
        let mut batch=Batch{role:crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80},
            generation:1,resources:None,results:vec![row],remaining:vec!["bossrealm".into(),"actdaily".into()],
            stop_reason:Some("中断".into()),history_id:None,history_error:None,inventory:None,recruit180:vec![]};
        assert_eq!(DailyRecheck::pending(&batch),Some(DailyRecheck::BossFight));
        batch.results[0].evidence.push(serde_json::json!({"kind":"bossrealm-native-full-owner-v1",
            "pending":true,"attemptedCommands":[31004]}));
        assert_eq!(DailyRecheck::pending(&batch),Some(DailyRecheck::BossClaim));
        batch.results[0].evidence[1]["attemptedCommands"]=serde_json::json!([31002]);
        assert_eq!(DailyRecheck::pending(&batch),None);
        batch.results[0].evidence.push(serde_json::json!({"kind":"heaven-native-full-owner-v1",
            "pending":true,"interruptedCommand":25208}));
        assert_eq!(DailyRecheck::pending(&batch),None);
        batch.results[0].task="heaven";
        batch.remaining[0]="heaven".into();
        assert_eq!(DailyRecheck::pending(&batch),Some(DailyRecheck::HeavenSweep));
        batch.results[0].evidence[2]["pending"]=serde_json::json!(false);
        assert_eq!(DailyRecheck::pending(&batch),None);
    }

    #[test]
    fn manual_resume_only_keeps_remaining_work_without_unknown_writes() {
        let mut row=ResultSummary::failure("arena","已断线".into());
        row.done=1;
        let mut batch=Batch{role:crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80},
            generation:1,resources:None,results:vec![row],remaining:vec!["arena".into(),"donate".into(),"actdaily".into(),"festival".into()],
            stop_reason:Some("已断线".into()),history_id:None,history_error:None,inventory:None,recruit180:vec![]};
        assert_eq!(manual_retry_keys(&batch).unwrap(),["arena","donate","festival"]);
        batch.results[0].kind=Kind::Pending;
        assert!(manual_retry_keys(&batch).is_none());
        batch.results[0].kind=Kind::Failed;
        batch.results[0].evidence.push(serde_json::json!({"unknownWrite":true}));
        assert!(manual_retry_keys(&batch).is_none());
        batch.results[0].evidence.clear();
        batch.results[0]=ResultSummary::failure("dispatch","读取断线".into());
        batch.remaining=vec!["dispatch".into(),"hangji".into(),"actdaily".into()];
        assert!(manual_retry_keys(&batch).is_none());
        batch.results[0].evidence.push(serde_json::json!({"dispatchNoAssignmentsOrRefresh":true}));
        assert_eq!(manual_retry_keys(&batch).unwrap(),["dispatch","hangji"]);
        batch.results[0].done=1;
        assert!(manual_retry_keys(&batch).is_none());
        batch.results[0].done=0;
        batch.remaining.retain(|k|k!="actdaily");
        assert!(manual_retry_keys(&batch).is_none());
    }

    #[test]
    fn unknown_write_preserves_confirmed_progress_and_cannot_settle() {
        let mut row = ResultSummary::failure("goldtouch", "已经确认一次".into());
        row.done = 1;
        row.evidence.push(serde_json::json!({"unknownWrite":true}));
        let outcome = ManualOutcome::verified(row, StepDisposition::Confirmed, 0);
        assert_eq!(
            (outcome.row.kind, outcome.row.done, outcome.settled),
            (Kind::Pending, 1, false)
        );
        assert_eq!(outcome.row.remaining_rewards, 1);
    }

    #[test]
    fn finalizer_refusal_interruption_and_missing_receipt_remain_distinct() {
        let task = display_key(FINALIZER).unwrap();
        assert_eq!(task, "actdaily");
        assert_eq!(
            ManualOutcome::interrupted(task, "未进入".into(), false)
                .row
                .kind,
            Kind::Failed
        );
        assert_eq!(
            ManualOutcome::interrupted(task, "已进入".into(), true)
                .row
                .kind,
            Kind::Pending
        );
        let mut row = ResultSummary::failure(task, "已领取一档".into());
        row.kind = Kind::Completed;
        let outcome = ManualOutcome::missing(row, "缺回执");
        assert_eq!(outcome.row.detail, "已领取一档；缺回执");
        assert_eq!((outcome.row.kind, outcome.settled), (Kind::Pending, false));
    }
}
