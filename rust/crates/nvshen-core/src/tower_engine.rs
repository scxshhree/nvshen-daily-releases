//! Finite native Tower consumer; this does not register or enable the task.
use super::*;
use crate::{
    economic::tower::{
        sweep::{CommittedTowerKind, CommittedTowerStep, TowerSweepOutcome},
        BuyCommittedOutcome,
    },
    economic_callers::{ExecutionAdmission, TowerRunAdmission},
    free_rewards::{Kind, ResultSummary},
    run_scope::{NativeClockUse, NativeTime, RunScope},
    tower::native::{first_buy::TowerFirstBuy, sweep::TowerSweep, NativeNext},
    transport::{Session, TowerObservation},
};
use tokio_util::sync::CancellationToken;

macro_rules! boundary03 {
    ($engine:expr, $label:expr) => {
        #[cfg(test)]
        clock_boundary_testing::checkpoint($label, &$engine.clock, $engine.context.session);
    };
}

pub(crate) struct Context<'a> {
    pub(crate) session: &'a Session,
    pub(crate) role: &'a Role,
    pub(crate) scope: &'a RunScope,
    pub(crate) clock: &'a NativeTime,
    pub(crate) admission: &'a ExecutionAdmission,
    pub(crate) account: &'a str,
    pub(crate) channel: &'a str,
    pub(crate) cancel: &'a CancellationToken,
}

pub(crate) struct TowerEngine<'a> {
    context: Context<'a>,
    codec: Codec,
    options: TowerOptions,
    planner: TowerPlanner,
    clock: NativeTime,
    started: i64,
    held: Option<TowerRunAdmission>,
    bought: u8,
    daily_tokens:Vec<CommittedTowerStep>,daily_end:Option<crate::daily_complete::StepDisposition>,
}
impl<'a> TowerEngine<'a> {
    pub(crate) fn new(context: Context<'a>) -> Result<Self, String> {
        let options = context.admission.tower_options()?;
        let started = if options.requires_native_queries() {
            context
                .scope
                .selected_start(context.session, context.role)
                .map_err(|error| error.to_string())?
        } else {
            0
        };
        Ok(Self {
            codec: Codec::new(crate::PROTOCOL).map_err(|error| error.to_string())?,
            planner: TowerPlanner::new(
                TowerRules::bundled().map_err(|error| error.to_string())?,
                options.clone(),
            ),
            options,
            clock: context.clock.clone(),
            context,
            started,
            held: None,
            bought: 0,daily_tokens:Vec::new(),daily_end:None,
        })
    }

    fn context(&self) -> Result<(), String> {
        if self.context.admission.tower_options()?.saved_values() != self.options.saved_values() {
            return Err("Original Tower options changed".into());
        }
        crate::login::legacy_process::ensure_absent()?;
        if self.context.cancel.is_cancelled() || !self.context.session.is_connected() {
            return Err("Tower stopped or the original connection disconnected".into());
        }
        if self
            .context
            .scope
            .selected_start(self.context.session, self.context.role)
            .map_err(|error| error.to_string())?
            != self.started
        {
            return Err("Original Tower scope changed".into());
        }
        if let Some(held) = &self.held {
            held.recheck()?;
        }
        Ok(())
    }

    fn service_time(&self, now: i64) -> Result<(), String> {
        if now < self.started
            || crate::spending::server_day(now).ok()
                != crate::spending::server_day(self.started).ok()
        {
            return Err("Original Tower service day changed".into());
        }
        Ok(())
    }

    async fn read_boundary(&mut self) -> Result<(), String> {
        boundary03!(self, "read-boundary-enter");
        self.context()?;
        boundary03!(self, "read-boundary-after-context");
        match self
            .clock
            .server_time_for(self.context.session, NativeClockUse::Observation)
        {
            Ok(now) => self.service_time(now),
            Err(error) => {
                let Some(projected) = self.clock.expired_observation_time(self.context.session).or_else(|| self.clock.advanced_observation_time(self.context.session))
                else {
                    return Err(error.to_string());
                };
                self.service_time(projected)?;
                let clock = self
                    .context
                    .session
                    .observe_clock_for(self.context.cancel, NativeClockUse::Observation)
                    .await
                    .map_err(|error| error.to_string())?;
                self.context()?;
                self.clock = clock
                    .continue_from(&self.clock)
                    .map_err(|error| error.to_string())?;
                let now = self
                    .clock
                    .server_time_for(self.context.session, NativeClockUse::Observation)
                    .map_err(|error| error.to_string())?;
                self.service_time(now)
            }
        }
    }

    async fn read(&mut self) -> Result<TowerObservation, String> {
        self.read_boundary().await?;
        boundary03!(self, "before-native-read-set");
        let (observation, clock) = self
            .context
            .session
            .read_tower_set_with_wallet(self.context.cancel, self.options.daily_only && self.context.admission.full_approval())
            .await
            .map_err(|error| format!("Tower native read-set failed: {error}"))?
            .into_parts();
        boundary03!(self, "after-native-read-set");
        self.context()?;
        boundary03!(self, "after-read-context");
        self.clock = clock
            .continue_from(&self.clock)
            .map_err(|error| error.to_string())?;
        let now = self
            .clock
            .server_time(self.context.session)
            .map_err(|error| error.to_string())?;
        self.service_time(now)?;
        observation
            .inspection(
                &self.codec,
                self.context.role,
                crate::spending::server_day(self.started).map_err(|error| error.to_string())?,
            )
            .map_err(|error| format!("Tower read-set is incomplete or out of order: {error}"))?;
        boundary03!(self, "after-read-inspection");
        self.read_boundary().await?;
        Ok(observation)
    }

    fn hold(&mut self) -> Result<TowerRunAdmission, String> {
        if self.held.is_none() {
            self.held = Some(self.context.admission.tower_run(
                self.context.account,
                self.context.channel,
                self.context.role,
            )?);
        }
        self.held
            .as_ref()
            .ok_or("Original Tower run lease is missing")
            .cloned()
            .map_err(str::to_owned)
    }

    fn advance(
        &mut self,
        prefix: &mut ConfirmedPrefix,
        before: &TowerObservation,
        token: CommittedTowerStep,
    ) -> Result<(TowerObservation, Value), String> {
        let retained=self.context.admission.complete_four_step().is_some().then(||token.clone());
        let (run, kind, original, after, evidence) = token.into_parts();
        let held = self
            .held
            .as_ref()
            .ok_or("Original Tower lease is missing")?;
        if run != held.stamp()
            || original.cursor() != before.cursor()
            || !before.same_actor(&original)
            || !before.same_actor(&after)
        {
            return Err("Committed Tower step belongs to another run or observation".into());
        }
        let mut advanced = prefix.clone();
        match kind {
            CommittedTowerKind::Sweep => {
                advanced.done = advanced
                    .done
                    .checked_add(1)
                    .ok_or("Tower sweep prefix overflow")?
            }
            CommittedTowerKind::BuyFirst => {
                advanced.bought = advanced
                    .bought
                    .checked_add(1)
                    .ok_or("Tower purchase prefix overflow")?
            }
        }
        let inspection = after
            .inspection(
                &self.codec,
                self.context.role,
                crate::spending::server_day(self.started).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        self.planner
            .validate_prefix(inspection.inspection(), &advanced)
            .map_err(|error| error.to_string())?;
        *prefix = advanced;
        if let Some(token)=retained{self.daily_tokens.push(token);}
        Ok((after, evidence))
    }

    pub(crate) async fn run(mut self) -> ResultSummary {
        let mut result = ResultSummary {
            task: "tower",
            kind: Kind::Ready,
            done: 0,
            remaining_rewards: 0,
            detail: String::new(),
            evidence: vec![],
            observations: vec![],
        };
        if let Err(error) = self.run_loop(&mut result).await {
            result.kind = Kind::Failed;
            result.detail = format!(
                "通天塔执行中止: {error}; 已确认扫荡{}次, 购买{}次",
                result.done, self.bought,
            );
        }
        result
    }

    async fn run_loop(&mut self, result: &mut ResultSummary) -> Result<(), String> {
        result.evidence.push(json!({
            "kind":"pinned-native-tower-contract",
            "contractSha256":self.planner.rules.contract_sha256(),
            "freeAttempts":self.planner.rules.free_attempts,
            "dailyGoal":self.planner.rules.daily_goal,
            "mutationAuthorized":false,"exactItemLootEstablished":false,
        }));
        if !self.options.requires_native_queries() {
            self.daily_end=Some(crate::daily_complete::StepDisposition::ConfiguredNoAction);
            result.kind = Kind::Skipped;
            result.detail = "通天塔本轮扫荡次数为0, 未查询或执行操作".into();
            return Ok(());
        }
        let day = crate::spending::server_day(self.started).map_err(|error| error.to_string())?;
        let mut current = self.read().await.map_err(|e|format!("爬塔初始读取：{e}"))?;
        let original = current
            .inspection(&self.codec, self.context.role, day)
            .map_err(|error| error.to_string())?;
        if self.options.daily_only && self.context.admission.full_approval() {
            let held=self.hold().map_err(|e|format!("爬塔首购复核准备：{e}"))?;
            if held.journal().recheck_tower_sweep(day,&current,||self.context())
                .map_err(|e|format!("核对第三次扫荡失败（{e:?}），未重发"))? {
                result.evidence.push(json!({"kind":"tower-sweep-observed-on-reconnect","exactItemLootEstablished":false}));
            }
            if held.journal().recheck_tower_first_buy(day,&current,||self.context())
                .map_err(|e|format!("核对通天塔首购失败（{e:?}），未再购买"))? {
                result.evidence.push(json!({"kind":"tower-purchase-observed-on-reconnect","spent":20,"remaining":1}));
                self.bought=1;
            }
        }
        let empty = ConfirmedPrefix::empty();
        let mut prefix = match self
            .planner
            .next(Some(original.inspection()), &empty)
            .map_err(|error| error.to_string())?
        {
            Next::Sweep(_) | Next::BuyFirst(_) => self
                .planner
                .start(original.inspection())
                .map_err(|error| error.to_string())?,
            _ => empty,
        };
        result.remaining_rewards = usize::from(if self.options.daily_only { original.inspection().daily.remaining() } else { self.options.times.saturating_sub(prefix.done()) });
        for _ in 0..=4 {
            boundary03!(self, "before-planning");
            self.read_boundary().await.map_err(|e|format!("爬塔规划前复核：{e}"))?;
            boundary03!(self, "after-planning-context");
            let original = current
                .inspection(&self.codec, self.context.role, day)
                .map_err(|error| error.to_string())?;
            let next = original
                .plan_prefix(&self.planner, &prefix)
                .map_err(|error| error.to_string())?;
            // Daily runs stop at free sweeps, even with a legacy purchase allowance.
            let next = match next {
                NativeNext::BuyFirst(_) if self.context.admission.complete_four_step().is_some() => {
                    NativeNext::Idle(IdleReason::NoFreeQuotaAndBuyingDisabled)
                }
                other => other,
            };
            boundary03!(self, "after-planning");
            // Publishing a prior action can outlive the journal clock window.
            // Keep the committed observation and require continuity on this session.
            if self.options.daily_only && (prefix.done()>0 || prefix.bought()>0)
                && matches!(&next, NativeNext::Sweep(_) | NativeNext::BuyFirst(_)) {
                let purpose = NativeClockUse::JournalMutationPreparation;
                let clock = self.context.session.observe_clock_for(self.context.cancel, purpose)
                    .await.map_err(|e| format!("Tower next action clock: {e}"))?;
                self.context()?;
                self.clock = clock.continue_from(&self.clock).map_err(|e| e.to_string())?;
                let now = self.clock.server_time_for(self.context.session, purpose)
                    .map_err(|e| e.to_string())?;
                self.service_time(now)?;
            }
            let token = match next {
                NativeNext::Idle(reason) => {
                    self.daily_end=Some(if matches!(reason,IdleReason::DailyReadyOrClaimed|IdleReason::RequestedPrefixComplete){crate::daily_complete::StepDisposition::Confirmed}else if matches!(reason,IdleReason::ZeroRequested){crate::daily_complete::StepDisposition::ConfiguredNoAction}else{crate::daily_complete::StepDisposition::Deferred});
                    result.kind = if matches!(
                        reason,
                        IdleReason::DailyReadyOrClaimed | IdleReason::RequestedPrefixComplete
                    ) {
                        Kind::Completed
                    } else if prefix.done() > 0 {
                        Kind::Deferred
                    } else {
                        Kind::Skipped
                    };
                    result.detail = format!(
                        "通天塔: {}; 已确认扫荡{}次, 购买{}次",
                        idle_text(&reason),
                        prefix.done(),
                        prefix.bought(),
                    );
                    return Ok(());
                }
                NativeNext::Blocked(reason) => {
                    self.daily_end=Some(crate::daily_complete::StepDisposition::Deferred);result.kind = Kind::Deferred;
                    result.detail = format!(
                        "通天塔未继续: {}; 已确认扫荡{}次, 购买{}次",
                        block_text(&reason),
                        prefix.done(),
                        prefix.bought(),
                    );
                    return Ok(());
                }
                NativeNext::Preview(preview) => {
                    self.daily_end=Some(crate::daily_complete::StepDisposition::Preview);
                    result.kind = Kind::Queried;
                    result.detail = "通天塔仅查看, 未执行扫荡或购买".into();
                    result.evidence.push(preview.evidence());
                    return Ok(());
                }
                NativeNext::Sweep(planned) => {
                    boundary03!(self, "before-sweep-hold");
                    let held = self.hold().map_err(|e|format!("爬塔执行资格：{e}"))?;
                    boundary03!(self, "after-sweep-hold");
                    result.evidence.push(
                        planned
                            .preview_evidence(&self.codec)
                            .map_err(|error| error.to_string())?,
                    );
                    let sweep = TowerSweep::capture(
                        &self.codec,
                        self.context.session,
                        current.clone(),
                        self.context.scope.clone(),
                        held.clone(),
                    )
                    .and_then(|sweep| sweep.bind_reserved_clock(&self.clock))
                    .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-sweep-capture");
                    let mut permit = held
                        .journal()
                        .reserve_tower_sweep(sweep)
                        .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-sweep-reserve");
                    let receipt = permit
                        .send_once(self.context.session, self.context.cancel)
                        .await
                        .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-sweep-send");
                    self.clock = receipt
                        .reserved_clock()
                        .ok_or("Reserved Tower sweep clock is missing")?
                        .clone()
                        .continue_from(&self.clock)
                        .map_err(|error| error.to_string())?;
                    let after = self.read().await?;
                    boundary03!(self, "before-sweep-publication");
                    let publication = permit
                        .publication(self.context.session, &self.clock, self.context.cancel)
                        .await
                        .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-sweep-publication");
                    match permit
                        .finish(receipt, after, &publication)
                        .map_err(|error| error.to_string())?
                    {
                        TowerSweepOutcome::Swept(token) => {
                            boundary03!(self, "after-sweep-commit");
                            token
                        }
                        TowerSweepOutcome::Rejected => {
                            self.daily_end=Some(crate::daily_complete::StepDisposition::Deferred);result.kind = Kind::Deferred;
                            result.detail = format!(
                                "通天塔扫荡被拒绝, 状态已核对且未重试; 已确认扫荡{}次, 购买{}次",
                                prefix.done(),
                                prefix.bought(),
                            );
                            return Ok(());
                        }
                    }
                }
                NativeNext::BuyFirst(planned) => {
                    boundary03!(self, "before-buy-hold");
                    let held = self.hold().map_err(|e|format!("爬塔执行资格：{e}"))?;
                    boundary03!(self, "after-buy-hold");
                    let funding = match held.funding() {
                        Ok(funding) => funding,
                        Err(error) => {
                            self.daily_end=Some(crate::daily_complete::StepDisposition::Deferred);result.kind = Kind::Deferred;
                            result.detail = format!(
                                "通天塔已确认扫荡{}次, 购买{}次; 未获得原始付费设置授权, 未购买次数: {error}",
                                prefix.done(), prefix.bought(),
                            );
                            return Ok(());
                        }
                    };
                    result.evidence.push(
                        planned
                            .preview_evidence(&self.codec)
                            .map_err(|error| error.to_string())?,
                    );
                    let buy = TowerFirstBuy::capture(
                        &self.codec,
                        self.context.session,
                        current.clone(),
                        self.context.role,
                        self.context.scope.clone(),
                        funding,
                    )
                    .and_then(|buy| buy.bind_reserved_clock(&self.clock))
                    .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-buy-capture");
                    let mut permit = held
                        .journal()
                        .reserve_first_tower_buy(buy)
                        .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-buy-reserve");
                    let receipt = permit
                        .send_once(self.context.session, self.context.cancel)
                        .await
                        .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-buy-send");
                    self.clock = receipt
                        .reserved_clock()
                        .ok_or("Reserved Tower purchase clock is missing")?
                        .clone()
                        .continue_from(&self.clock)
                        .map_err(|error| error.to_string())?;
                    let after = self.read().await?;
                    boundary03!(self, "before-buy-publication");
                    let publication = permit
                        .publication(self.context.session, &self.clock, self.context.cancel)
                        .await
                        .map_err(|error| error.to_string())?;
                    boundary03!(self, "after-buy-publication");
                    match permit
                        .finish_committed(receipt, after, &publication)
                        .map_err(|error| error.to_string())?
                    {
                        BuyCommittedOutcome::Bought(token) => {
                            boundary03!(self, "after-buy-commit");
                            token
                        }
                        BuyCommittedOutcome::Rejected => {
                            self.daily_end=Some(crate::daily_complete::StepDisposition::Deferred);result.kind = Kind::Deferred;
                            result.detail = format!(
                                "通天塔购买次数被拒绝, 状态已核对且未重试; 已确认扫荡{}次, 购买{}次",
                                prefix.done(), prefix.bought(),
                            );
                            return Ok(());
                        }
                    }
                }
            };
            boundary03!(self, "before-prefix-advance");
            let (after, evidence) = self.advance(&mut prefix, &current, token)?;
            boundary03!(self, "after-prefix-advance");
            current = after;
            result.evidence.push(evidence);
            result.done = usize::from(prefix.done());
            self.bought = prefix.bought();
            let inspection = current
                .inspection(&self.codec, self.context.role, day)
                .map_err(|error| error.to_string())?;
            result.remaining_rewards = usize::from(if self.options.daily_only { inspection.inspection().daily.remaining() } else { self.options.times.saturating_sub(prefix.done()) });
            result.evidence.push(json!({
                "kind":"committed-tower-prefix", "done":prefix.done(), "bought":prefix.bought(),
                "exactItemLootEstablished":false,
                "remainingNativeQuota":inspection.inspection().quota.count(),
                "nativeBuyCount":inspection.inspection().quota.buy_count(),
                "nativeAfter":inspection.inspection().evidence(),
            }));
            boundary03!(self, "after-committed-prefix");
        }
        Err("Tower finite action bound reached without a terminal planner state".into())
    }
}

fn idle_text(reason: &IdleReason) -> String {
    match reason {
        IdleReason::ZeroRequested => "本轮扫荡次数为0".into(),
        IdleReason::DailyReadyOrClaimed => "今日日常扫荡已完成".into(),
        IdleReason::RequestedPrefixComplete => "本轮设定的扫荡次数已完成".into(),
        IdleReason::NoClearedFloor => "没有已通关的可扫荡层数".into(),
        IdleReason::NoFreeQuotaAndBuyingDisabled => "剩余次数为0, 未开启购买次数".into(),
        IdleReason::FirstDailyPurchaseAlreadyUsed => "今日首个购买次数已使用, 不继续购买".into(),
        IdleReason::InsufficientGold {
            required,
            available,
        } => {
            format!("购买需要{required}钻石, 当前可用{available}钻石")
        }
    }
}

fn block_text(reason: &BlockReason) -> &'static str {
    match reason {
        BlockReason::MissingInspection => "未取得完整角色状态",
        BlockReason::InCombat => "角色正在战斗",
        BlockReason::UnclearedTarget => "设定层数尚未通关",
        BlockReason::RedCurrencyOrderUnestablished => "红钻与钻石的扣款顺序尚未确认",
    }
}

#[cfg(test)]
#[path = "tower_engine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tower_engine_boundary_testing.rs"]
mod clock_boundary_testing;
#[path="tower_daily.rs"]mod daily;
pub(crate) use daily::DailyTowerFacts;
