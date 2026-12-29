//! Finite donation execution through original admission, live permits and actor proofs.
use super::{BenefitKind, GuildReply, IdleReason, Inspection, Next, PlannedAction, Planner, Rules};
use crate::{
    codec::Codec,
    economic::{self, Action, Confirmation, NativeProof, Permit, PrewireReason, Rejection},
    economic_callers::{
        EconomicRequest, EconomicSelection, EconomicWriteAdmission, ExecutionAdmission,
    },
    free_rewards::{Kind, Observation, ObservationState, ResultSummary},
    legacy_admission::EconomicTask,
    login::gateway::Role,
    run_scope::{Constraints, NativeClockUse, NativeTime, RunScope, SendGuard},
    transport::{DonationObservation, Effect, Packet, RequestSpec, Session},
};
use serde_json::json;
use std::{collections::BTreeSet, time::Duration};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
enum AdmissionPhase {
    PanelRead,
    Clear,
    Owned,
}

#[path="donation_daily_bridge.rs"]
pub(crate) mod daily_complete;
pub(crate) struct Engine<'a> {
    session: &'a Session,
    role: &'a Role,
    scope: &'a RunScope,
    admission: &'a ExecutionAdmission,
    selected: &'a EconomicSelection,
    held: Option<&'a EconomicWriteAdmission>,
    identity: &'a str,
    cancel: &'a CancellationToken,
    codec: Codec,
    planner: Planner,
    last_clock: NativeTime,
    started: i64,
    daily:Option<daily_complete::DailyProgress>,
}

impl<'a> Engine<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        session: &'a Session,
        role: &'a Role,
        scope: &'a RunScope,
        initial_clock: &NativeTime,
        admission: &'a ExecutionAdmission,
        selected: &'a EconomicSelection,
        held: Option<&'a EconomicWriteAdmission>,
        identity: &'a str,
        cancel: &'a CancellationToken,
    ) -> Result<Self, String> {
        admission.recheck_selected_settings(selected)?;
        let Some(EconomicRequest::Donation(options)) = selected.request(EconomicTask::Donation)
        else {
            return Err("The canonical donation task was not selected".into());
        };
        if !options.is_read_only() && held.is_none() {
            return Err("The original held economic admission is required".into());
        }
        let started = scope
            .selected_start(session, role)
            .map_err(|e| e.to_string())?;
        let engine = Self {
            session,
            role,
            scope,
            admission,
            selected,
            held,
            identity,
            cancel,
            codec: Codec::new(crate::PROTOCOL).map_err(|_| "Native codec is unavailable")?,
            planner: Planner::from_options(
                Rules::bundled().map_err(|e| e.to_string())?,
                options.clone(),
            ),
            last_clock: initial_clock.clone(),
            started,daily:None,
        };
        // A full admission may span a heartbeat. No write is possible before
        // run_loop re-observes the clock on the original role and service day.
        #[cfg(test)] testing::checkpoint("constructor");
        engine.context(AdmissionPhase::Clear)?;
        if let Some(now)=engine.last_clock.advanced_observation_time(session) {
            engine.check_service_time(now)?;
        } else {
            engine.current_time(NativeClockUse::Observation)?;
        }
        Ok(engine)
    }

    pub(crate) async fn run(mut self) -> ResultSummary {
        let mut result = ResultSummary {
            task: "donate",
            kind: Kind::Ready,
            done: 0,
            remaining_rewards: 0,
            detail: String::new(),
            evidence: Vec::new(),
            observations: Vec::new(),
        };
        if let Err(cause) = self.run_loop(&mut result).await {
            result.kind = Kind::Failed;
            result.detail = cause;
        }
        result
    }

    fn writes(&self) -> bool {
        !self.planner.options().is_read_only()
    }

    fn write(&self) -> Result<&EconomicWriteAdmission, String> {
        self.held
            .ok_or_else(|| "The original held economic admission is missing".into())
    }

    fn context(&self, phase: AdmissionPhase) -> Result<(), String> {
        self.daily_context()?;
        self.admission.recheck_selected_settings(self.selected)?;
        crate::login::legacy_process::ensure_absent()?;
        if self.cancel.is_cancelled() || !self.session.is_connected() {
            return Err("Donation stopped or the original connection disconnected".into());
        }
        if self
            .scope
            .selected_start(self.session, self.role)
            .map_err(|e| e.to_string())?
            != self.started
        {
            return Err("The original native donation scope changed".into());
        }
        if self.writes() {
            let held = self.write()?;
            match phase {
                AdmissionPhase::Clear => held.recheck_before_reservation(
                    self.admission,
                    self.selected,
                    self.identity,
                    EconomicTask::Donation,
                ),
                AdmissionPhase::PanelRead | AdmissionPhase::Owned => held.recheck_before_native_reads(
                    self.admission,
                    self.selected,
                    self.identity,
                    EconomicTask::Donation,
                ),
            }?;
        }
        Ok(())
    }

    fn current_time(&self, purpose: NativeClockUse) -> Result<i64, String> {
        let now = self
            .last_clock
            .server_time_for(self.session, purpose)
            .map_err(|e| e.to_string())?;
        self.check_service_time(now)
    }

    fn check_service_time(&self, now: i64) -> Result<i64, String> {
        if now < self.started
            || crate::spending::server_day(now).map_err(|e| e.to_string())?
                != crate::spending::server_day(self.started).map_err(|e| e.to_string())?
        {
            return Err("The original donation service day changed".into());
        }
        Ok(now)
    }

    fn boundary(&self, phase: AdmissionPhase, label: &'static str) -> Result<(), String> {
        #[cfg(test)]
        testing::checkpoint(label);
        #[cfg(not(test))]
        let _ = label;
        self.context(phase)?;
        self.current_time(NativeClockUse::Observation).map_err(|e|format!("捐献复核 {label}：{e}"))?;
        Ok(())
    }

    async fn read_boundary(
        &mut self,
        phase: AdmissionPhase,
        label: &'static str,
    ) -> Result<(), String> {
        #[cfg(test)]
        testing::checkpoint(label);
        #[cfg(not(test))]
        let _ = label;
        self.context(phase)?;
        match self.current_time(NativeClockUse::Observation) {
            Ok(_) => Ok(()),
            Err(cause) => {
                if self.session.native_clock_sequence() <= self.last_clock.sequence() {
                    let Some(projected) = self.last_clock.expired_observation_time(self.session)
                    else {
                        return Err(cause);
                    };
                    self.check_service_time(projected)?;
                }
                // The original actor refuses invalid latest samples; continuation retains lineage.
                // clock already checks context after the last await, then validates time and service day.
                self.clock(phase, NativeClockUse::Observation).await?;
                Ok(())
            }
        }
    }

    async fn after_reservation(&mut self) -> Result<(), String> {
        self.read_boundary(AdmissionPhase::Owned, "after-reservation").await
    }
    async fn clock(
        &mut self,
        phase: AdmissionPhase,
        purpose: NativeClockUse,
    ) -> Result<i64, String> {
        #[cfg(test)]
        testing::checkpoint("before-clock");
        self.context(phase)?;
        let observation = self
            .session
            .observe_clock_for(self.cancel, purpose)
            .await
            .map_err(|e| format!("Donation native clock read failed: {e}"))?;
        #[cfg(test)]
        testing::checkpoint("after-clock");
        self.context(phase)?;
        self.last_clock = observation
            .continue_from(&self.last_clock)
            .map_err(|e| e.to_string())?;
        // Only a successful observation invalidated during context checking is replaceable.
        match self.last_clock.server_time_for(self.session, purpose) {
            Ok(now) => self.check_service_time(now),
            Err(crate::transport::Cause::ScopeChanged) => {
                let replacement = self
                    .session
                    .observe_clock_for(self.cancel, purpose)
                    .await
                    .map_err(|e| format!("Donation native clock read failed: {e}"))?;
                #[cfg(test)]
                testing::checkpoint("after-clock");
                self.context(phase)?;
                self.last_clock = replacement
                    .continue_from(&self.last_clock)
                    .map_err(|e| e.to_string())?;
                self.current_time(purpose)
            }
            Err(cause) => Err(cause.to_string()),
        }
    }

    async fn ordinary_guard(&mut self, phase: AdmissionPhase) -> Result<SendGuard, String> {
        self.clock(phase, NativeClockUse::MutationPreparation)
            .await?;
        self.read_boundary(phase, "before-ordinary-guard").await?;
        let guard = self
            .scope
            .prepare(self.session, &self.daily_constraints()?, self.cancel)
            .await
            .map_err(|e| e.to_string())?;
        self.read_boundary(phase, "after-ordinary-guard").await?;
        Ok(guard)
    }

    async fn read(&mut self, phase: AdmissionPhase, command: u16) -> Result<Packet, String> {
        self.read_boundary(phase, "before-business-read").await?;
        if !matches!(command, 13518 | 13523) {
            return Err("Donation read command is not registered".into());
        }
        let packet = self
            .session
            .request(
                &self.codec,
                RequestSpec {
                    command,
                    expected: command,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                &json!({}),
                self.cancel,
            )
            .await
            .map_err(|e| format!("Donation {command} read failed: {e}"))?;
        self.read_boundary(
            phase,
            match command {
                13518 => "after-guild-read",
                _ => "after-own-read",
            },
        )
        .await?;
        super::fact(&self.codec, &packet, command).map_err(|e| e.to_string())?;
        Ok(packet)
    }

    async fn read_business(
        &mut self,
        phase: AdmissionPhase,
    ) -> Result<DonationObservation, String> {
        self.ordinary_guard(phase).await?;
        let overview = self.read(phase, 13518).await?;
        let full = super::fact(&self.codec, &overview, 13518).map_err(|e| e.to_string())?;
        let guild: GuildReply = serde_json::from_value(full.data)
            .map_err(|_| "The full native guild overview is invalid".to_string())?;
        let own = if guild.gid == 0 {
            None
        } else {
            economic::Guild::new(guild.gid, &guild.gsrv_id).map_err(|e| e.to_string())?;
            Some(self.read(phase, 13523).await?)
        };
        self.read_boundary(phase, "before-coin-refresh").await?;
        let paired = if self.daily.is_some() {
            self.session.donation_observation(self.cancel).await
        } else {
            self.session.refresh_donation_coin(self.cancel).await
        }.map_err(|e| format!("Donation full native coin refresh failed: {e}"))?;
        self.read_boundary(phase, "after-coin-refresh").await?;
        let inspection = paired
            .donation()
            .retained_inspection(&self.codec)
            .map_err(|e| e.to_string())?;
        if inspection.selected
            != super::SelectedRole::selected(self.role).map_err(|e| e.to_string())?
            || inspection.overview.sequence < overview.sequence
            || inspection.guild().is_some() != (guild.gid != 0)
            || own.as_ref().is_some_and(|own| {
                inspection
                    .state()
                    .is_none_or(|state| state.full_sequence() < own.sequence)
            })
            || self.daily.is_some() && !super::stream_covers(paired.coin(),paired.coin())
            || self.daily.is_none() && paired.coin().values().is_none_or(|coin| {
                coin.full_baseline().sequence()
                    <= own.as_ref().map_or(overview.sequence, |own| own.sequence)
            })
        {
            return Err(
                "The paired donation observation is not after the requested full reads".into(),
            );
        }
        if let Some(daily)=&mut self.daily{daily.last=Some(paired.clone());}
        Ok(paired)
    }

    fn preserve_prefix(previous: &Inspection, next: &Inspection) -> Result<(), String> {
        if !previous.same_identity(next)
            || match (previous.state(), next.state()) {
                (Some(old), Some(new)) => !old.same_own(new) || new.activity() < old.activity(),
                (None, None) => false,
                _ => true,
            }
        {
            return Err("Previously confirmed donation state or original guild changed".into());
        }
        Ok(())
    }

    async fn run_loop(&mut self, result: &mut ResultSummary) -> Result<(), String> {
        self.read_boundary(AdmissionPhase::PanelRead, "before-initial-reads").await?;
        let mut paired = self.read_business(AdmissionPhase::PanelRead).await?;
        let mut checkpoint: Option<Inspection> = None;
        let mut donated = false;
        let mut boxes = BTreeSet::new();
        loop {
            self.read_boundary(AdmissionPhase::PanelRead, "before-planning")
                .await?;
            let inspection = paired
                .donation()
                .retained_inspection(&self.codec)
                .map_err(|e| e.to_string())?;
            if let Some(previous) = &checkpoint {
                Self::preserve_prefix(previous, &inspection)?;
            }
            let preview = self
                .planner
                .preview(&inspection, Some(paired.coin()))
                .map_err(|e| e.to_string())?;
            result.remaining_rewards = usize::from(preview.donation_due) + preview.boxes.len();
            result.observations = vec![Observation {
                label: "Donation".into(),
                state: if result.remaining_rewards == 0 {
                    ObservationState::Info
                } else {
                    ObservationState::Ready
                },
                detail: format!(
                    "member={}, donationDue={}, coinCost={:?}, affordable={:?}, boxes={:?}",
                    preview.member,
                    preview.donation_due,
                    preview.coin_cost,
                    preview.affordable,
                    preview.boxes,
                ),
            }];
            match self
                .planner
                .next(&inspection, Some(paired.coin()))
                .map_err(|e| e.to_string())?
            {
                Next::Preview(preview) => {
                    self.daily_end(crate::daily_complete::StepDisposition::Preview,usize::from(preview.donation_due)+preview.boxes.len())?;
                    result.kind = Kind::Queried;
                    result.detail = "Donation dry preview; no reservation or mutation".into();
                    result.evidence.push(json!({
                        "dryRun":true,"donationEnabled":self.planner.options().donation_enabled(),
                        "claimEnabled":self.planner.options().claim(),"boxes":preview.boxes,
                        "business":inspection.evidence(),"resources":super::coin_evidence(paired.coin()),
                    }));
                    return Ok(());
                }
                Next::Idle(reason) => {
                    let disposition=if !self.planner.options().donation_enabled()&&!self.planner.options().claim(){crate::daily_complete::StepDisposition::ConfiguredNoAction}
                        else if matches!(reason,IdleReason::NoGuild){crate::daily_complete::StepDisposition::Deferred}
                        else if self.daily.as_ref().is_some_and(|daily|daily.terminals.iter().any(|terminal|terminal.confirmed())){crate::daily_complete::StepDisposition::Confirmed}
                        else{crate::daily_complete::StepDisposition::AlreadySatisfied};
                    self.daily_end(disposition,usize::from(disposition==crate::daily_complete::StepDisposition::Deferred))?;
                    result.kind = if result.done == 0 {
                        Kind::Skipped
                    } else {
                        Kind::Completed
                    };
                    result.detail = match reason {
                        IdleReason::NoGuild => {
                            "No native guild; no donation state query or mutation"
                        }
                        IdleReason::NoRequestedEligibleAction => {
                            "No requested eligible donation action"
                        }
                    }
                    .into();
                    result.evidence.push(json!({
                        "idle":true,"business":inspection.evidence(),
                        "resources":super::coin_evidence(paired.coin()),
                        "donationEnabled":self.planner.options().donation_enabled(),
                        "claimEnabled":self.planner.options().claim(),
                    }));
                    return Ok(());
                }
                Next::InsufficientCoin {
                    required,
                    available,
                } => {
                    self.daily_end(crate::daily_complete::StepDisposition::Deferred,usize::from(preview.donation_due)+preview.boxes.len())?;
                    result.kind = Kind::Skipped;
                    result.detail = format!(
                        "Donation requires {required} coin; native balance is {available}; no substitute action",
                    );
                    result.evidence.push(json!({
                        "insufficientCoin":true,"required":required,"available":available,
                        "business":inspection.evidence(),"resources":super::coin_evidence(paired.coin()),
                    }));
                    return Ok(());
                }
                Next::Action(mut planned) => {
                    planned.streamed_coin = self.daily.is_some();
                    match planned.action() {
                        Action::DonateCoin { .. } if !donated => {}
                        Action::DonationBox { box_id, .. } if !boxes.contains(box_id) => {}
                        _ => {
                            return Err(
                                "Donation action repeated or exceeded its finite contract".into()
                            )
                        }
                    }
                    if result.done >= 4 {
                        return Err("The maximum one donation and three boxes was exceeded".into());
                    }
                    let after = self.run_action(&planned, result).await?;
                    match planned.action() {
                        Action::DonateCoin { .. } => donated = true,
                        Action::DonationBox { box_id, .. } => {
                            boxes.insert(*box_id);
                        }
                        _ => return Err("Unexpected confirmed economic action".into()),
                    }
                    // The actual commit increments the prefix inside run_action before any DAILY retention can fail.
                    result.remaining_rewards = result.remaining_rewards.saturating_sub(1);
                    checkpoint = Some(after);
                    if donated && boxes.len() == 3 {
                        self.daily_end(crate::daily_complete::StepDisposition::Confirmed,0)?;
                        result.kind = Kind::Completed;
                        result.remaining_rewards = 0;
                        result.detail =
                            "Confirmed one coin donation and all three donation boxes".into();
                        return Ok(());
                    }
                    // New reads start only after the same live permit saved its terminal proof.
                    paired = self.read_business(AdmissionPhase::PanelRead).await?;
                }
            }
        }
    }

    fn cancel_unsent(
        &self,
        permit: &mut Permit,
        reason: PrewireReason,
        cause: String,
        result: &mut ResultSummary,
    ) -> String {
        let reason = if self.cancel.is_cancelled() {
            PrewireReason::Cancelled
        } else {
            reason
        };
        let evidence = json!({
            "phase":"prewire","reason":cause,"command":permit.quote().action().command(),
            "notSent":true,
        });
        let saved = permit.cancel_live_unsent(reason, &evidence);
        result.evidence.push(json!({
            "permit":permit.id(),"command":permit.quote().action().command(),
            "notSent":true,"confirmed":false,"receiptSettled":saved.is_ok(),"reason":cause,
        }));
        match saved {
            Ok(()) => cause,
            Err(error) => format!("{cause}; live not-sent settlement failed: {error}"),
        }
    }

    async fn prepare_original(
        &mut self,
        planned: &PlannedAction,
        permit: &mut Permit,
    ) -> Result<super::send::DonationSendGuard, (PrewireReason, String)> {
        self.after_reservation()
            .await
            .map_err(|e| (PrewireReason::RevisionChanged, e))?;
        let preparation = self
            .ordinary_guard(AdmissionPhase::Owned)
            .await
            .map_err(|e| (PrewireReason::ScopeChanged, format!("预约身份：{e}")))?;
        permit
            .prepare_send(preparation.server_time())
            .map_err(|e| (PrewireReason::ScopeChanged, format!("准备扣款：{e}")))?;
        self.read_boundary(AdmissionPhase::Owned, "after-preparation").await
            .map_err(|e| (PrewireReason::RevisionChanged, e))?;
        let fresh = self
            .read_business(AdmissionPhase::Owned)
            .await
            .map_err(|e| (PrewireReason::BusinessChanged, e))?;
        let inspection = fresh
            .donation()
            .retained_inspection(&self.codec)
            .map_err(|e| (PrewireReason::BusinessChanged, e.to_string()))?;
        planned
            .check_preflight(&inspection, Some(fresh.coin()))
            .map_err(|e| (PrewireReason::BusinessChanged, e.to_string()))?;
        self.clock(AdmissionPhase::Owned, NativeClockUse::MutationPreparation)
            .await
            .map_err(|e| (PrewireReason::ScopeChanged, format!("刷新时钟：{e}")))?;
        self.read_boundary(AdmissionPhase::Owned, "before-typed-guard").await
            .map_err(|e| (PrewireReason::RevisionChanged, e))?;
        let guard = planned
            .prepare_donation_send(
                &self.codec,
                self.session,
                self.scope,
                self.daily_constraints().map_err(|error|(PrewireReason::ScopeChanged,error))?,
                permit.quote(),
                &fresh,
                self.cancel,
            )
            .await
            .map_err(|e| (PrewireReason::ScopeChanged, format!("捐献条件：{e}")))?;
        #[cfg(test)]
        testing::preparation_delay(self.last_clock.sampled_at_for_test());
        self.boundary(AdmissionPhase::Owned, "after-typed-guard")
            .map_err(|e| (PrewireReason::RevisionChanged, e))?;
        // The guard is already prepared; 9s controls cache reuse, not final 10s validity.
        self.current_time(NativeClockUse::Observation)
            .map_err(|e| (PrewireReason::ScopeChanged, format!("发送时间：{e}")))?;
        self.boundary(AdmissionPhase::Owned, "before-send")
            .map_err(|e| (PrewireReason::RevisionChanged, e))?;
        Ok(guard)
    }

    fn unknown(
        &self,
        permit: &mut Permit,
        guard: &super::send::DonationSendGuard,
        ack: Option<&Packet>,
        benefit_observed: bool,
        cause: String,
        result: &mut ResultSummary,
    ) -> String {
        let independent = json!({
            "phase":"unknown-tail","reason":cause,
            "command":permit.quote().action().command(),
            "wireCursor":guard.wire_observation().map(|wire| wire.cursor()),
            "ackCursor":ack.map(|packet| packet.sequence),
            "benefitObserved":benefit_observed,"businessConfirmed":false,
        });
        // This helper is called only at a terminal return, never as a retry or reconciliation.
        let saved = permit.record_unknown(benefit_observed, &independent);
        result.evidence.push(json!({
            "permit":permit.id(),"unknown":true,"unknownWrite":true,
            "confirmed":false,"reason":cause,
            "wireCursor":guard.wire_observation().map(|wire| wire.cursor()),
            "ackCursor":ack.map(|packet| packet.sequence),"unknownEvidenceSaved":saved.is_ok(),
        }));
        match saved {
            Ok(()) => cause,
            Err(error) => format!("{cause}; unknown evidence save failed: {error}"),
        }
    }

    async fn run_action(
        &mut self,
        planned: &PlannedAction,
        result: &mut ResultSummary,
    ) -> Result<Inspection, String> {
        let reservation_scope = self.ordinary_guard(AdmissionPhase::PanelRead).await?;
        self.read_boundary(AdmissionPhase::Clear, "before-reservation").await?;
        let quote = planned
            .quote(
                self.role,
                reservation_scope.server_time(),
                self.admission.settings_revision(),
                None,
            )
            .map_err(|e| e.to_string())?;
        #[cfg(test)]
        testing::checkpoint("before-live-reserve");
        let mut permit = self
            .write()?
            .journal()
            .reserve(quote)
            .map_err(|e| e.to_string())?;
        let guard = match self.prepare_original(planned, &mut permit).await {
            Ok(guard) => guard,
            Err((reason, cause)) => {
                return Err(self.cancel_unsent(&mut permit, reason, cause, result))
            }
        };
        let ack = match permit
            .send_prepared_donation(self.session, &guard, self.cancel)
            .await
        {
            Ok(ack) => ack,
            Err(error) => {
                if error.not_sent {
                    result.evidence.push(json!({
                        "permit":permit.id(),"notSent":true,"confirmed":false,
                        "receiptSettled":error.receipt_settled,"reason":error.detail,
                    }));
                    return Err(error.detail);
                }
                return Err(self.unknown(&mut permit, &guard, None, false, error.detail, result));
            }
        };
        if let Err(cause) = self.boundary(AdmissionPhase::Owned, "after-ack") {
            return Err(self.unknown(&mut permit, &guard, Some(&ack), false, cause, result));
        }
        let accepted = if planned.ack(&self.codec, &ack, 1).is_ok() {
            true
        } else if planned.ack(&self.codec, &ack, 0).is_ok() {
            false
        } else {
            return Err(self.unknown(
                &mut permit,
                &guard,
                Some(&ack),
                false,
                "Donation ACK is malformed, unknown or mismatched".into(),
                result,
            ));
        };
        let (publication, after) = match self.post_reads().await {
            Ok(observed) => observed,
            Err(cause) => {
                return Err(self.unknown(&mut permit, &guard, Some(&ack), false, cause, result))
            }
        };
        let wire = match guard.wire_observation() {
            Some(wire) => wire,
            None => {
                return Err(self.unknown(
                    &mut permit,
                    &guard,
                    Some(&ack),
                    false,
                    "The actual actor wire observation is missing".into(),
                    result,
                ))
            }
        };
        let verified = if accepted {
            match planned.verify_paired_success(&self.codec, &ack, wire, &after) {
                Ok(benefit) => Terminal::Benefit(benefit),
                Err(cause) => {
                    return Err(self.unknown(
                        &mut permit,
                        &guard,
                        Some(&ack),
                        false,
                        cause.to_string(),
                        result,
                    ))
                }
            }
        } else {
            match planned.verify_paired_rejection(&self.codec, &ack, wire, &after) {
                Ok(rejection) => Terminal::Rejected(rejection),
                Err(cause) => {
                    return Err(self.unknown(
                        &mut permit,
                        &guard,
                        Some(&ack),
                        false,
                        cause.to_string(),
                        result,
                    ))
                }
            }
        };
        let observed_benefit = matches!(&verified, Terminal::Benefit(_));
        let confirmed_inspection = match after.donation().retained_inspection(&self.codec) {
            Ok(inspection) => inspection,
            Err(cause) => {
                return Err(self.unknown(
                    &mut permit,
                    &guard,
                    Some(&ack),
                    observed_benefit,
                    cause.to_string(),
                    result,
                ))
            }
        };
        let native = match self.publication_proof(
            planned,
            &ack,
            wire.cursor(),
            &after,
            &publication,
            &verified,
        ) {
            Ok(native) => native,
            Err(cause) => {
                return Err(self.unknown(
                    &mut permit,
                    &guard,
                    Some(&ack),
                    observed_benefit,
                    cause,
                    result,
                ))
            }
        };
        match verified {
            Terminal::Benefit(benefit) => {
                let (old_own, new_own) = benefit.own_counts();
                let proof = match benefit.kind() {
                    BenefitKind::Donation {
                        coin_before,
                        coin_after,
                    } => {
                        let (old_type1, new_type1) = benefit.type1_counts();
                        Confirmation::donation(
                            permit.quote(),
                            native,
                            old_own,
                            new_own,
                            old_type1,
                            new_type1,
                            *coin_before,
                            *coin_after,
                        )
                    }
                    BenefitKind::Box { .. } => {
                        let (old, new) = benefit.claimed();
                        Confirmation::donation_box(
                            permit.quote(),
                            native,
                            old,
                            new,
                            old_own,
                            new_own,
                        )
                    }
                };
                let proof = match proof {
                    Ok(proof) => proof,
                    Err(cause) => {
                        return Err(self.unknown(
                            &mut permit,
                            &guard,
                            Some(&ack),
                            true,
                            cause.to_string(),
                            result,
                        ))
                    }
                };
                self.final_publication_check(&publication)
                    .map_err(|cause| {
                        self.unknown(&mut permit, &guard, Some(&ack), true, cause, result)
                    })?;
                if let Err(error) = permit.confirm(proof) {
                    result.evidence.push(json!({
                        "permit":permit.id(),"unknown":true,"unknownWrite":true,
                        "confirmed":false,"benefitObserved":true,
                        "receiptSettled":false,"wireCursor":wire.cursor(),"ackCursor":ack.sequence,
                        "postCursor":after.cursor(),"reason":error.to_string(),
                    }));
                    return Err(format!(
                        "Donation benefit observed but durable confirmation failed: {error}",
                    ));
                }
                result.done += 1;
                result.evidence.push(json!({
                    "permit":permit.id(),"confirmed":true,"command":planned.action().command(),
                    "action":planned.action().values(),"wireCursor":wire.cursor(),
                    "ackCursor":ack.sequence,"postCursor":after.cursor(),
                    "independent":benefit.independent_evidence(),
                }));
                if let Some(daily)=&mut self.daily{let terminal=permit.into_daily_terminal(daily.step.clone()).map_err(|e|e.to_string())?;daily.terminals.push(terminal);}
                Ok(confirmed_inspection)
            }
            Terminal::Rejected(rejection) => {
                let proof = Rejection::unchanged(
                    permit.quote(),
                    native,
                    rejection.protected(),
                    rejection.unchanged(),
                );
                let proof = match proof {
                    Ok(proof) => proof,
                    Err(cause) => {
                        return Err(self.unknown(
                            &mut permit,
                            &guard,
                            Some(&ack),
                            false,
                            cause.to_string(),
                            result,
                        ))
                    }
                };
                self.final_publication_check(&publication)
                    .map_err(|cause| {
                        self.unknown(&mut permit, &guard, Some(&ack), false, cause, result)
                    })?;
                if let Err(error) = permit.reject(proof) {
                    result.evidence.push(json!({
                        "permit":permit.id(),"unknown":true,"unknownWrite":true,
                        "confirmed":false,"benefitObserved":false,
                        "receiptSettled":false,"wireCursor":wire.cursor(),"ackCursor":ack.sequence,
                        "postCursor":after.cursor(),"reason":error.to_string(),
                    }));
                    return Err(format!(
                        "Donation rejection observed but durable rejection save failed: {error}",
                    ));
                }
                result.evidence.push(json!({
                    "permit":permit.id(),"rejected":true,"confirmed":false,
                    "wireCursor":wire.cursor(),"ackCursor":ack.sequence,"postCursor":after.cursor(),
                    "independent":rejection.independent_evidence(),
                }));
                if let Some(daily)=&mut self.daily{let terminal=permit.into_daily_terminal(daily.step.clone()).map_err(|e|e.to_string())?;daily.terminals.push(terminal);}
                Err(
                    "Donation action explicitly rejected with unchanged native state; stopped"
                        .into(),
                )
            }
        }
    }

    async fn post_reads(&mut self) -> Result<(SendGuard, DonationObservation), String> {
        self.boundary(AdmissionPhase::Owned, "before-post-reads")?;
        self.read_business(AdmissionPhase::Owned).await?;
        // A new ordinary guard on the SAME scope must not inherit the now-observed ACK pin.
        let publication = self.ordinary_guard(AdmissionPhase::Owned).await?;
        self.boundary(AdmissionPhase::Owned, "before-publication-pair")?;
        let after = self
            .session
            .donation_observation(self.cancel)
            .await
            .map_err(|e| e.to_string())?;
        self.boundary(AdmissionPhase::Owned, "after-publication-pair")?;
        Ok((publication, after))
    }

    fn final_publication_check(&self, publication: &SendGuard) -> Result<i64, String> {
        self.context(AdmissionPhase::Owned)?;
        self.current_time(NativeClockUse::Observation)?;
        publication
            .publication_time(self.session, &self.last_clock, self.cancel)
            .map_err(|e| e.to_string())
    }

    fn publication_proof(
        &self,
        planned: &PlannedAction,
        ack: &Packet,
        wire_cursor: u64,
        after: &DonationObservation,
        publication: &SendGuard,
        verified: &Terminal,
    ) -> Result<NativeProof, String> {
        self.boundary(AdmissionPhase::Owned, "before-publication")?;
        let (action, sequences, independent) = match verified {
            Terminal::Benefit(value) => (
                value.action(),
                value.sequences(),
                value.independent_evidence(),
            ),
            Terminal::Rejected(value) => (
                value.action(),
                value.sequences(),
                value.independent_evidence(),
            ),
        };
        if action != planned.action() || sequences != (wire_cursor, ack.sequence, after.cursor()) {
            return Err(
                "Donation verified proof did not retain the actual action and native cursors"
                    .into(),
            );
        }
        let guild = planned.before.guild().cloned();
        let mut independent = independent.clone();
        independent["publicationScope"] = publication.evidence();
        self.boundary(AdmissionPhase::Owned, "before-terminal-save")?;
        let now = self.final_publication_check(publication)?;
        NativeProof::new(
            self.session,
            self.role,
            guild,
            now,
            wire_cursor,
            ack,
            after.cursor(),
            &independent,
        )
        .map_err(|e| e.to_string())
    }
}

enum Terminal {
    Benefit(super::VerifiedBenefit),
    Rejected(super::VerifiedRejection),
}

#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::{cell::Cell, rc::Rc, time::Duration};

    type Hook = Box<dyn FnMut(&'static str)>;
    type PreparationDelayState = (Duration, Rc<Cell<Option<Duration>>>);
    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
        static PREPARATION_DELAY: RefCell<Option<PreparationDelayState>> =
            const { RefCell::new(None) };
    }

    pub(crate) struct PreparationDelay;

    pub(crate) fn install_preparation_delay(
        age: Duration,
        observed: Rc<Cell<Option<Duration>>>,
    ) -> PreparationDelay {
        PREPARATION_DELAY.with(|slot| {
            assert!(slot.borrow_mut().replace((age, observed)).is_none());
        });
        PreparationDelay
    }

    pub(super) fn preparation_delay(sampled: tokio::time::Instant) {
        PREPARATION_DELAY.with(|slot| {
            if let Some((age, observed)) = slot.borrow_mut().take() {
                std::thread::sleep(age.saturating_sub(sampled.elapsed()));
                observed.set(Some(sampled.elapsed()));
            }
        });
    }

    impl Drop for PreparationDelay {
        fn drop(&mut self) {
            PREPARATION_DELAY.with(|slot| *slot.borrow_mut() = None);
        }
    }

    pub(crate) struct Installed;

    pub(crate) fn install(hook: impl FnMut(&'static str) + 'static) -> Installed {
        HOOK.with(|slot| {
            assert!(
                slot.borrow().is_none(),
                "Donation engine hook already installed"
            );
            *slot.borrow_mut() = Some(Box::new(hook));
        });
        Installed
    }

    pub(super) fn checkpoint(label: &'static str) {
        HOOK.with(|slot| {
            if let Some(hook) = &mut *slot.borrow_mut() {
                hook(label);
            }
        });
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            HOOK.with(|slot| *slot.borrow_mut() = None);
        }
    }
}
