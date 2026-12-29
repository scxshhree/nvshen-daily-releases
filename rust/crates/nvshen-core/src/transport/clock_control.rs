use super::{
    diagnostics::{CloseContext, ClosePhase, CloseReason, CloseStage, FaultKind, WireFault},
    read_packet, Actor, Cause, CloseDiagnostic, Effect, Error, Failure, Message, Outcome,
    RequestSpec, Session, TerminalFailure, GUARD_BYTE_BUDGET, GUARD_FRAME_BUDGET,
};
use serde::Serialize;
use serde_json::json;
use std::time::Duration;
use tokio::{sync::oneshot, time::Instant};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ClockControlMode {
    Burst,
    Spaced,
}

impl ClockControlMode {
    pub(super) fn interval(self) -> Duration {
        match self {
            Self::Burst => Duration::ZERO,
            Self::Spaced => Duration::from_secs(10),
        }
    }
}

pub(super) struct ClockControlSpec {
    pub(super) mode: ClockControlMode,
    pub(super) interval: Duration,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockControlRead {
    pub ordinal: u8,
    pub started_millis: u64,
    pub replied_millis: Option<u64>,
    pub receive_sequence: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ClockControlStage {
    Waiting,
    Query,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockControlFailure {
    pub stage: ClockControlStage,
    pub cause: &'static str,
    pub read_outcome: Option<&'static str>,
    pub reason: CloseReason,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockControlReport {
    pub mode: ClockControlMode,
    pub requested: u8,
    pub interval_millis: u64,
    pub reads_started: u8,
    pub replies: u8,
    pub completed: bool,
    pub elapsed_millis: u64,
    pub reads: Vec<ClockControlRead>,
    pub failure: Option<ClockControlFailure>,
    pub close: Option<CloseDiagnostic>,
}

pub(super) fn clock_millis(value: Duration) -> u64 {
    value.as_millis().min(u128::from(u64::MAX)) as u64
}

impl Session {
    pub async fn clock_control_for_probe(
        &self,
        mode: ClockControlMode,
        cancel: &CancellationToken,
    ) -> Result<ClockControlReport, Error> {
        self.clock_control_spec(
            ClockControlSpec {
                mode,
                interval: mode.interval(),
            },
            cancel,
        )
        .await
    }

    pub(super) async fn clock_control_spec(
        &self,
        spec: ClockControlSpec,
        cancel: &CancellationToken,
    ) -> Result<ClockControlReport, Error> {
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::ClockControl { spec, cancel: cancel.clone(), reply }) => {
                sent.map_err(|_| Error::before(Cause::Disconnected))?;
            },
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::ReadOnly)))
    }
}

impl Actor {
    pub(super) async fn clock_control_wait(
        &mut self,
        due: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), TerminalFailure> {
        self.trace.begin(ClosePhase::IdleRead, CloseStage::Idle);
        let stop = self.stop.clone();
        let mut frames = 0usize;
        let mut bytes = 0usize;
        loop {
            let packet = tokio::select! {
                biased;
                _ = stop.cancelled() => return Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
                _ = cancel.cancelled() => return Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
                // Ready native input precedes an expired next-query timer.
                packet = self.read_actor_packet() => {
                    packet.map_err(|failure| TerminalFailure::after(failure, Effect::ReadOnly))?
                },
                _ = tokio::time::sleep_until(due) => return Ok(()),
            };
            frames += 1;
            bytes = bytes.saturating_add(packet.body.len().saturating_add(6));
            self.remember(packet)
                .map_err(|failure| TerminalFailure::after(failure, Effect::ReadOnly))?;
            if frames >= GUARD_FRAME_BUDGET || bytes >= GUARD_BYTE_BUDGET {
                return Err(TerminalFailure::after(
                    Cause::ScopeChanged.into(),
                    Effect::ReadOnly,
                ));
            }
        }
    }

    fn clock_control_failed(
        &self,
        report: &mut ClockControlReport,
        started: Instant,
        stage: ClockControlStage,
        failure: TerminalFailure,
    ) {
        report.failure = Some(ClockControlFailure {
            stage,
            cause: match failure.error.cause {
                Cause::Disconnected => "disconnected",
                Cause::Timeout => "timeout",
                Cause::Cancelled => "cancelled",
                Cause::InvalidPacket => "invalidPacket",
                Cause::ScopeChanged => "scopeChanged",
            },
            read_outcome: (stage == ClockControlStage::Query).then_some(
                match failure.error.outcome {
                    Outcome::NotSent => "notSent",
                    Outcome::UnconfirmedRead => "unconfirmedRead",
                    Outcome::UnknownWrite => "unknownWrite",
                },
            ),
            reason: failure.reason,
        });
        let context = if stage == ClockControlStage::Waiting {
            CloseContext::passive(
                ClosePhase::IdleRead,
                failure.reason,
                failure.error.cause,
                failure.wire_fault,
            )
        } else {
            CloseContext::active(
                ClosePhase::Request,
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                &failure.error,
                failure.reason,
                failure.wire_fault,
            )
        };
        self.record_close(context);
        report.elapsed_millis = clock_millis(started.elapsed());
        report.close = self.diagnostic.get();
    }

    pub(super) async fn clock_control(
        &mut self,
        spec: ClockControlSpec,
        cancel: &CancellationToken,
    ) -> ClockControlReport {
        let started = Instant::now();
        let mut report = ClockControlReport {
            mode: spec.mode,
            requested: 7,
            interval_millis: clock_millis(spec.interval),
            reads_started: 0,
            replies: 0,
            completed: false,
            elapsed_millis: 0,
            reads: Vec::with_capacity(7),
            failure: None,
            close: None,
        };
        self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
        let body = match self.codec.encode(1199, &json!({})) {
            Ok(body) => body,
            Err(_) => {
                self.clock_control_failed(
                    &mut report,
                    started,
                    ClockControlStage::Query,
                    TerminalFailure {
                        error: Error::before(Cause::InvalidPacket),
                        reason: CloseReason::InvalidPacket,
                        wire_fault: Some(WireFault::invalid(
                            FaultKind::LocalEncoding,
                            self.buffer.len(),
                        )),
                    },
                );
                return report;
            }
        };
        let stop = self.stop.clone();
        let mut next_due = None;
        for ordinal in 1..=7 {
            if let Some(due) = next_due {
                if let Err(failure) = self.clock_control_wait(due, cancel).await {
                    self.clock_control_failed(
                        &mut report,
                        started,
                        ClockControlStage::Waiting,
                        failure,
                    );
                    return report;
                }
            }
            self.trace.begin(ClosePhase::Request, CloseStage::Encoding);
            let before = self.trace.clock_control_start().map(|(count, _)| count);
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(), Effect::ReadOnly)),
                _ = cancel.cancelled() => Err(TerminalFailure::cancelled(CloseReason::RequestCancelled, Effect::ReadOnly)),
                result = tokio::time::timeout(Duration::from_secs(6), self.perform(1199, &body, 1199, None)) => {
                    match result {
                        Ok(Ok(packet)) => Ok(packet),
                        Ok(Err(failure)) => Err(TerminalFailure::after(failure, Effect::ReadOnly)),
                        Err(_) => Err(TerminalFailure::timeout(Effect::ReadOnly)),
                    }
                },
            };
            let actual_start = self
                .trace
                .clock_control_start()
                .filter(|(count, _)| Some(*count) != before)
                .map(|(_, at)| at);
            if let Some(at) = actual_start {
                report.reads_started += 1;
                report.reads.push(ClockControlRead {
                    ordinal,
                    started_millis: clock_millis(at.saturating_duration_since(started)),
                    replied_millis: None,
                    receive_sequence: None,
                });
                next_due = Some(at + spec.interval);
            }
            let result = result.and_then(|packet| {
                if actual_start.is_none()
                    || !packet.tail.is_empty()
                    || packet
                        .data
                        .as_ref()
                        .and_then(|value| value["time"].as_u64())
                        .is_none()
                {
                    Err(TerminalFailure::after(
                        Failure::invalid(FaultKind::ExpectedDecode, self.buffer.len()),
                        Effect::ReadOnly,
                    ))
                } else {
                    Ok(packet)
                }
            });
            match result {
                Ok(packet) => {
                    report.replies += 1;
                    if let Some(read) = report.reads.last_mut() {
                        read.replied_millis = Some(clock_millis(started.elapsed()));
                        read.receive_sequence = Some(packet.sequence);
                    }
                }
                Err(failure) => {
                    self.clock_control_failed(
                        &mut report,
                        started,
                        ClockControlStage::Query,
                        failure,
                    );
                    return report;
                }
            }
        }
        report.completed = report.replies == 7 && report.reads_started == 7;
        report.elapsed_millis = clock_millis(started.elapsed());
        report
    }
}
