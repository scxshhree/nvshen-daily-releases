use super::{Cause, Effect, Error, Outcome, Packet, RequestSpec};
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, AtomicU8, Ordering},
        OnceLock,
    },
    time::Duration,
};
use tokio::time::Instant;

pub const EVENT_LIMIT: usize = 64;
pub const MAX_SERIALIZED_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ClosePhase {
    OwnerClosed,
    OwnersGone,
    IdleRead,
    Request,
    GuardPreparation,
    GuardedRequest,
    BagCollection,
    Heartbeat,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CloseStage {
    Idle,
    Encoding,
    Writing,
    AwaitingReply,
    Draining,
    BagQuietWindow,
    Stopping,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CloseReason {
    ServerClosed,
    PeerEof,
    IoError,
    InvalidPacket,
    Timeout,
    RequestCancelled,
    ExplicitClose,
    OwnerDropped,
    MessageChannelClosed,
    StopRequested,
    Disconnected,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireOperation {
    Read,
    Write,
    Framing,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum IoKind {
    NotFound,
    PermissionDenied,
    ConnectionRefused,
    ConnectionReset,
    ConnectionAborted,
    NotConnected,
    AddrInUse,
    AddrNotAvailable,
    BrokenPipe,
    AlreadyExists,
    WouldBlock,
    InvalidInput,
    InvalidData,
    TimedOut,
    WriteZero,
    Interrupted,
    UnexpectedEof,
    Unsupported,
    OutOfMemory,
    Other,
}

impl From<std::io::ErrorKind> for IoKind {
    fn from(value: std::io::ErrorKind) -> Self {
        use std::io::ErrorKind;
        match value {
            ErrorKind::NotFound => Self::NotFound,
            ErrorKind::PermissionDenied => Self::PermissionDenied,
            ErrorKind::ConnectionRefused => Self::ConnectionRefused,
            ErrorKind::ConnectionReset => Self::ConnectionReset,
            ErrorKind::ConnectionAborted => Self::ConnectionAborted,
            ErrorKind::NotConnected => Self::NotConnected,
            ErrorKind::AddrInUse => Self::AddrInUse,
            ErrorKind::AddrNotAvailable => Self::AddrNotAvailable,
            ErrorKind::BrokenPipe => Self::BrokenPipe,
            ErrorKind::AlreadyExists => Self::AlreadyExists,
            ErrorKind::WouldBlock => Self::WouldBlock,
            ErrorKind::InvalidInput => Self::InvalidInput,
            ErrorKind::InvalidData => Self::InvalidData,
            ErrorKind::TimedOut => Self::TimedOut,
            ErrorKind::WriteZero => Self::WriteZero,
            ErrorKind::Interrupted => Self::Interrupted,
            ErrorKind::UnexpectedEof => Self::UnexpectedEof,
            ErrorKind::Unsupported => Self::Unsupported,
            ErrorKind::OutOfMemory => Self::OutOfMemory,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FaultKind {
    Io(IoKind),
    Eof,
    InvalidLength,
    BufferLimit,
    SequenceOverflow,
    ExpectedDecode,
    BagProtocol,
    LocalEncoding,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireFault {
    pub operation: WireOperation,
    pub kind: FaultKind,
    pub os_error: Option<i32>,
    pub eof: bool,
    pub buffered_bytes: u32,
}

fn byte_count(value: usize) -> u32 {
    value.min(u32::MAX as usize) as u32
}

impl WireFault {
    pub(super) fn io(
        operation: WireOperation,
        error: &std::io::Error,
        buffered_bytes: usize,
    ) -> Self {
        Self {
            operation,
            kind: FaultKind::Io(error.kind().into()),
            os_error: error.raw_os_error(),
            eof: false,
            buffered_bytes: byte_count(buffered_bytes),
        }
    }

    pub(super) fn eof(buffered_bytes: usize) -> Self {
        Self {
            operation: WireOperation::Read,
            kind: FaultKind::Eof,
            os_error: None,
            eof: true,
            buffered_bytes: byte_count(buffered_bytes),
        }
    }

    pub(super) fn invalid(kind: FaultKind, buffered_bytes: usize) -> Self {
        Self {
            operation: WireOperation::Framing,
            kind,
            os_error: None,
            eof: false,
            buffered_bytes: byte_count(buffered_bytes),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    WriteStarted,
    WriteCompleted,
    Received,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ServerCloseClass {
    FrequencyMentioned,
    OtherSessionMentioned,
    ValidationMentioned,
    AccountRestrictionMentioned,
    Unclassified,
    InvalidNotice,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerCloseNotice {
    pub sequence: u64,
    pub elapsed_millis: u64,
    pub classification: ServerCloseClass,
}

fn server_close_class(packet: &Packet) -> ServerCloseClass {
    let message = packet
        .data
        .as_ref()
        .filter(|_| packet.tail.is_empty())
        .filter(|value| value["is_show"].as_u64().is_some_and(|flag| flag <= 1))
        .and_then(|value| value["msg"].as_str())
        .filter(|message| message.len() <= 4096);
    let Some(message) = message else {
        return ServerCloseClass::InvalidNotice;
    };
    let any = |markers: &[&str]| markers.iter().any(|marker| message.contains(marker));
    if any(&[
        "\u{9891}\u{7e41}",
        "\u{983b}\u{7e41}",
        "\u{592a}\u{5feb}",
        "\u{9891}\u{7387}",
        "\u{983b}\u{7387}",
    ]) {
        ServerCloseClass::FrequencyMentioned
    } else if message.contains('\u{767b}')
        && any(&[
            "\u{522b}\u{5904}",
            "\u{5225}\u{8655}",
            "\u{5f02}\u{5730}",
            "\u{7570}\u{5730}",
            "\u{5176}\u{4ed6}\u{5730}\u{65b9}",
            "\u{540c}\u{65f6}",
            "\u{540c}\u{6642}",
        ])
    {
        ServerCloseClass::OtherSessionMentioned
    } else if any(&[
        "\u{6821}\u{9a8c}",
        "\u{6821}\u{9a57}",
        "\u{9a8c}\u{8bc1}",
        "\u{9a57}\u{8b49}",
        "\u{7b7e}\u{540d}",
        "\u{7c3d}\u{540d}",
    ]) {
        ServerCloseClass::ValidationMentioned
    } else if any(&["\u{5c01}\u{53f7}", "\u{5c01}\u{865f}"]) {
        ServerCloseClass::AccountRestrictionMentioned
    } else {
        ServerCloseClass::Unclassified
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireEvent {
    pub elapsed_millis: u64,
    pub phase: ClosePhase,
    pub kind: EventKind,
    pub command: u16,
    pub body_bytes: u32,
    pub signature_index: Option<u32>,
    pub sequence: Option<u64>,
    pub decoded: Option<bool>,
    pub tail_bytes: Option<u32>,
}

/// Metadata only. Publication precedes terminal replies and connected=false.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloseDiagnostic {
    pub schema: u8,
    pub elapsed_millis: u64,
    pub since_io_millis: u64,
    pub phase: ClosePhase,
    pub stage: CloseStage,
    pub reason: CloseReason,
    pub cause: &'static str,
    pub outcome: Option<&'static str>,
    pub effect: Option<&'static str>,
    pub command: Option<u16>,
    pub expected: Option<u16>,
    pub wire_fault: Option<WireFault>,
    pub buffered_bytes: u32,
    pub writes_started: u64,
    pub writes_completed: u64,
    pub packets_received: u64,
    pub foreground_clocks_started: u64,
    pub foreground_clocks_completed: u64,
    pub heartbeat_clocks_started: u64,
    pub heartbeat_clocks_completed: u64,
    pub discarded_events: u64,
    pub first_server_close: Option<ServerCloseNotice>,
    pub events: Vec<WireEvent>,
}

pub(super) struct CloseContext {
    pub phase: ClosePhase,
    pub reason: CloseReason,
    pub cause: Cause,
    pub outcome: Option<Outcome>,
    pub effect: Option<Effect>,
    pub command: Option<u16>,
    pub expected: Option<u16>,
    pub wire_fault: Option<WireFault>,
}

impl CloseContext {
    pub(super) fn active(
        phase: ClosePhase,
        spec: RequestSpec,
        error: &Error,
        reason: CloseReason,
        wire_fault: Option<WireFault>,
    ) -> Self {
        Self {
            phase,
            reason,
            cause: error.cause,
            outcome: Some(error.outcome),
            effect: Some(spec.effect),
            command: Some(spec.command),
            expected: Some(spec.expected),
            wire_fault,
        }
    }

    pub(super) fn passive(
        phase: ClosePhase,
        reason: CloseReason,
        cause: Cause,
        wire_fault: Option<WireFault>,
    ) -> Self {
        Self {
            phase,
            reason,
            cause,
            outcome: None,
            effect: None,
            command: None,
            expected: None,
            wire_fault,
        }
    }
}

pub(super) struct CloseState {
    terminal: OnceLock<CloseDiagnostic>,
    stop_intent: AtomicU8,
    equipment_daily_activity: AtomicU64,
    actchain_mutation_epoch:AtomicU64,
}

impl CloseState {
    pub(super) fn new() -> Self {
        Self {
            terminal: OnceLock::new(),
            stop_intent: AtomicU8::new(0),
            equipment_daily_activity: AtomicU64::new(0),actchain_mutation_epoch:AtomicU64::new(0),
        }
    }

    pub(super) fn actchain_wire_entry(&self,command:u16){
        const READ_ONLY:[u16;22]=[1197,1199,10958,10300,10400,10500,10501,11000,11025,13006,13017,16400,16705,20030,21008,21100,10926,23606,24952,29331,29620,25219];
        if !READ_ONLY.contains(&command){let _=self.actchain_mutation_epoch.try_update(Ordering::SeqCst,Ordering::SeqCst,|value|Some(value.saturating_add(1)));}
    }
    pub(super) fn actchain_mutation_epoch(&self)->Option<u64>{let value=self.actchain_mutation_epoch.load(Ordering::SeqCst);(value!=u64::MAX).then_some(value)}
    pub(super) fn get(&self) -> Option<CloseDiagnostic> {
        self.terminal.get().cloned()
    }

    pub(super) fn advance_equipment_daily_activity(&self) {
        let _ =
            self.equipment_daily_activity
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
                    Some(value.saturating_add(1))
                });
    }

    pub(super) fn equipment_daily_activity(&self) -> Option<u64> {
        let value = self.equipment_daily_activity.load(Ordering::SeqCst);
        (value != u64::MAX).then_some(value)
    }

    pub(super) fn publish(&self, value: CloseDiagnostic) {
        let _ = self.terminal.set(value);
    }

    pub(super) fn owner_close(&self, dropped: bool) {
        let intent = if dropped { 2 } else { 1 };
        let _ = self
            .stop_intent
            .compare_exchange(0, intent, Ordering::SeqCst, Ordering::SeqCst);
    }

    pub(super) fn stop_reason(&self) -> CloseReason {
        match self.stop_intent.load(Ordering::SeqCst) {
            1 => CloseReason::ExplicitClose,
            2 => CloseReason::OwnerDropped,
            _ => CloseReason::StopRequested,
        }
    }
}

pub(super) struct Trace {
    started: Instant,
    phase: ClosePhase,
    stage: CloseStage,
    events: VecDeque<WireEvent>,
    writes_started: u64,
    writes_completed: u64,
    packets_received: u64,
    foreground_clocks_started: u64,
    foreground_clocks_completed: u64,
    heartbeat_clocks_started: u64,
    heartbeat_clocks_completed: u64,
    discarded_events: u64,
    first_server_close: Option<ServerCloseNotice>,
    #[cfg(debug_assertions)]
    last_foreground_clock_start: Option<(u64, Instant)>,
}

impl Trace {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            phase: ClosePhase::IdleRead,
            stage: CloseStage::Idle,
            events: VecDeque::with_capacity(EVENT_LIMIT),
            writes_started: 0,
            writes_completed: 0,
            packets_received: 0,
            foreground_clocks_started: 0,
            foreground_clocks_completed: 0,
            heartbeat_clocks_started: 0,
            heartbeat_clocks_completed: 0,
            discarded_events: 0,
            first_server_close: None,
            #[cfg(debug_assertions)]
            last_foreground_clock_start: None,
        }
    }

    pub(super) fn begin(&mut self, phase: ClosePhase, stage: CloseStage) {
        self.phase = phase;
        self.stage = stage;
    }

    pub(super) fn stage(&mut self, stage: CloseStage) {
        self.stage = stage;
    }

    #[cfg(debug_assertions)]
    pub(super) fn clock_control_start(&self) -> Option<(u64, Instant)> {
        self.last_foreground_clock_start
    }

    fn elapsed_millis(&self) -> u64 {
        millis(self.started.elapsed())
    }

    fn push(&mut self, mut event: WireEvent) {
        event.elapsed_millis = self.elapsed_millis();
        if self.events.len() == EVENT_LIMIT {
            self.events.pop_front();
            self.discarded_events = self.discarded_events.saturating_add(1);
        }
        self.events.push_back(event);
    }

    pub(super) fn write(
        &mut self,
        command: u16,
        body_bytes: usize,
        signature_index: Option<u32>,
        completed: bool,
    ) {
        if completed {
            self.writes_completed = self.writes_completed.saturating_add(1);
        } else {
            self.writes_started = self.writes_started.saturating_add(1);
        }
        if command == 1199 {
            let counter = match (self.phase == ClosePhase::Heartbeat, completed) {
                (false, false) => &mut self.foreground_clocks_started,
                (false, true) => &mut self.foreground_clocks_completed,
                (true, false) => &mut self.heartbeat_clocks_started,
                (true, true) => &mut self.heartbeat_clocks_completed,
            };
            *counter = counter.saturating_add(1);
            #[cfg(debug_assertions)]
            if self.phase != ClosePhase::Heartbeat && !completed {
                self.last_foreground_clock_start =
                    Some((self.foreground_clocks_started, Instant::now()));
            }
        }
        self.push(WireEvent {
            elapsed_millis: 0,
            phase: self.phase,
            kind: if completed {
                EventKind::WriteCompleted
            } else {
                EventKind::WriteStarted
            },
            command,
            body_bytes: byte_count(body_bytes),
            signature_index,
            sequence: None,
            decoded: None,
            tail_bytes: None,
        });
    }

    pub(super) fn received(&mut self, packet: &Packet) {
        self.packets_received = self.packets_received.saturating_add(1);
        if packet.command == 10310 && self.first_server_close.is_none() {
            self.first_server_close = Some(ServerCloseNotice {
                sequence: packet.sequence,
                elapsed_millis: self.elapsed_millis(),
                classification: server_close_class(packet),
            });
        }
        self.push(WireEvent {
            elapsed_millis: 0,
            phase: self.phase,
            kind: EventKind::Received,
            command: packet.command,
            body_bytes: byte_count(packet.body.len()),
            signature_index: None,
            sequence: Some(packet.sequence),
            decoded: Some(packet.data.is_some()),
            tail_bytes: Some(byte_count(packet.tail.len())),
        });
    }

    pub(super) fn report(
        &self,
        context: CloseContext,
        buffered_bytes: usize,
        since_io: Duration,
    ) -> CloseDiagnostic {
        CloseDiagnostic {
            schema: 1,
            elapsed_millis: self.elapsed_millis(),
            since_io_millis: millis(since_io),
            phase: context.phase,
            stage: self.stage,
            reason: context.reason,
            cause: match context.cause {
                Cause::Disconnected => "disconnected",
                Cause::Timeout => "timeout",
                Cause::Cancelled => "cancelled",
                Cause::InvalidPacket => "invalidPacket",
                Cause::ScopeChanged => "scopeChanged",
            },
            outcome: context.outcome.map(|value| match value {
                Outcome::NotSent => "notSent",
                Outcome::UnconfirmedRead => "unconfirmedRead",
                Outcome::UnknownWrite => "unknownWrite",
            }),
            effect: context.effect.map(|value| match value {
                Effect::ReadOnly => "readOnly",
                Effect::Mutation => "mutation",
            }),
            command: context.command,
            expected: context.expected,
            wire_fault: context.wire_fault,
            buffered_bytes: byte_count(buffered_bytes),
            writes_started: self.writes_started,
            writes_completed: self.writes_completed,
            packets_received: self.packets_received,
            foreground_clocks_started: self.foreground_clocks_started,
            foreground_clocks_completed: self.foreground_clocks_completed,
            heartbeat_clocks_started: self.heartbeat_clocks_started,
            heartbeat_clocks_completed: self.heartbeat_clocks_completed,
            discarded_events: self.discarded_events,
            first_server_close: self.first_server_close.clone(),
            events: self.events.iter().cloned().collect(),
        }
    }
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
#[path = "equipment_daily_selected_diagnostics_tests.rs"]
mod equipment_daily_selected_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SECRET: &str = "DIAGNOSTIC_SENSITIVE_PAYLOAD_SENTINEL";

    fn context() -> CloseContext {
        CloseContext::active(
            ClosePhase::Request,
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            &Error::after(Cause::Disconnected, Effect::ReadOnly),
            CloseReason::PeerEof,
            Some(WireFault::eof(3)),
        )
    }

    #[test]
    fn close_diag_ring_counts_and_discards_without_retaining_payload() {
        let mut trace = Trace::new();
        for index in 0..80 {
            trace.begin(
                if index % 2 == 0 {
                    ClosePhase::Heartbeat
                } else {
                    ClosePhase::Request
                },
                CloseStage::AwaitingReply,
            );
            trace.write(1199, 0, Some(index + 1), false);
            trace.write(1199, 0, Some(index + 1), true);
            trace.received(&Packet {
                sequence: u64::from(index) + 1,
                command: if index % 2 == 0 { 10310 } else { 12741 },
                body: SECRET.as_bytes().into(),
                data: Some(json!({"msg":SECRET,"role":SECRET,"password":SECRET,"sign":SECRET})),
                tail: SECRET.as_bytes().into(),
            });
        }
        let report = trace.report(context(), 3, Duration::from_millis(5));
        assert_eq!(report.events.len(), EVENT_LIMIT);
        assert_eq!(report.discarded_events, 80 * 3 - EVENT_LIMIT as u64);
        assert_eq!(report.foreground_clocks_started, 40);
        assert_eq!(report.foreground_clocks_completed, 40);
        assert_eq!(report.heartbeat_clocks_started, 40);
        assert_eq!(report.heartbeat_clocks_completed, 40);
        assert_eq!(report.packets_received, 80);
        assert!(report
            .events
            .windows(2)
            .all(|pair| pair[0].elapsed_millis <= pair[1].elapsed_millis));
        let serialized = serde_json::to_string(&report).unwrap();
        assert!(!serialized.contains(SECRET));
        assert!(serialized.len() <= MAX_SERIALIZED_BYTES);
        let keys = serde_json::to_value(&report)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let expected: std::collections::BTreeSet<_> = [
            "schema",
            "elapsedMillis",
            "sinceIoMillis",
            "phase",
            "stage",
            "reason",
            "cause",
            "outcome",
            "effect",
            "command",
            "expected",
            "wireFault",
            "bufferedBytes",
            "writesStarted",
            "writesCompleted",
            "packetsReceived",
            "foregroundClocksStarted",
            "foregroundClocksCompleted",
            "heartbeatClocksStarted",
            "heartbeatClocksCompleted",
            "discardedEvents",
            "firstServerClose",
            "events",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(keys, expected);
    }

    #[test]
    fn close_diag_server_notice_classification_never_retains_message_text() {
        for (message, expected) in [
            ("\u{9891}\u{7e41}", ServerCloseClass::FrequencyMentioned),
            ("\u{983b}\u{7e41}", ServerCloseClass::FrequencyMentioned),
            (
                "\u{5225}\u{8655}\u{767b}",
                ServerCloseClass::OtherSessionMentioned,
            ),
            ("\u{6821}\u{9a8c}", ServerCloseClass::ValidationMentioned),
            (
                "\u{5c01}\u{53f7}",
                ServerCloseClass::AccountRestrictionMentioned,
            ),
            ("unknown", ServerCloseClass::Unclassified),
        ] {
            let mut trace = Trace::new();
            let mut packet = Packet {
                sequence: 7,
                command: 10310,
                body: SECRET.as_bytes().into(),
                data: Some(json!({"is_show":1,"msg":format!("{message}{SECRET}")})),
                tail: [].into(),
            };
            trace.received(&packet);
            packet.sequence = 8;
            packet.data = None;
            trace.received(&packet);
            let report = trace.report(context(), 0, Duration::ZERO);
            let notice = report.first_server_close.as_ref().unwrap();
            assert_eq!(notice.classification, expected);
            assert_eq!(notice.sequence, 7);
            let bytes = serde_json::to_string(&report).unwrap();
            assert!(!bytes.contains(SECRET));
            assert!(bytes.len() <= MAX_SERIALIZED_BYTES);
            assert_eq!(server_close_class(&packet), ServerCloseClass::InvalidNotice);
        }
    }

    #[test]
    fn close_diag_first_publication_and_stop_intent_are_first_wins() {
        let state = CloseState::new();
        assert!(state.get().is_none());
        let trace = Trace::new();
        let first = trace.report(context(), 3, Duration::ZERO);
        state.publish(first.clone());
        state.owner_close(false);
        state.owner_close(true);
        assert_eq!(state.stop_reason(), CloseReason::ExplicitClose);
        state.publish(trace.report(
            CloseContext::passive(
                ClosePhase::OwnerClosed,
                CloseReason::ExplicitClose,
                Cause::Cancelled,
                None,
            ),
            0,
            Duration::ZERO,
        ));
        assert_eq!(state.get(), Some(first));
        let dropped = CloseState::new();
        dropped.owner_close(true);
        dropped.owner_close(false);
        assert_eq!(dropped.stop_reason(), CloseReason::OwnerDropped);
    }

    #[test]
    fn close_diag_io_kind_and_os_code_do_not_copy_error_text() {
        let error = std::io::Error::new(std::io::ErrorKind::PermissionDenied, SECRET);
        let custom = WireFault::io(WireOperation::Write, &error, usize::MAX);
        assert_eq!(custom.kind, FaultKind::Io(IoKind::PermissionDenied));
        assert_eq!(custom.os_error, None);
        assert_eq!(custom.buffered_bytes, u32::MAX);
        assert!(!custom.eof);
        assert!(!serde_json::to_string(&custom).unwrap().contains(SECRET));
        let os_error = std::io::Error::from_raw_os_error(10054);
        let raw = WireFault::io(WireOperation::Read, &os_error, 2);
        assert_eq!(raw.os_error, Some(10054));
        assert_eq!(raw.kind, FaultKind::Io(os_error.kind().into()));
        assert_eq!(WireFault::eof(2).os_error, None);
        assert!(WireFault::eof(2).eof);
    }

    #[test]
    fn close_diag_serialization_is_bounded_at_maximum_metadata_values() {
        let mut trace = Trace::new();
        for _ in 0..EVENT_LIMIT {
            trace.push(WireEvent {
                elapsed_millis: u64::MAX,
                phase: ClosePhase::GuardPreparation,
                kind: EventKind::WriteCompleted,
                command: u16::MAX,
                body_bytes: u32::MAX,
                signature_index: Some(u32::MAX),
                sequence: Some(u64::MAX),
                decoded: Some(false),
                tail_bytes: Some(u32::MAX),
            });
        }
        for event in &mut trace.events {
            event.elapsed_millis = u64::MAX;
        }
        trace.writes_started = u64::MAX;
        trace.writes_completed = u64::MAX;
        trace.packets_received = u64::MAX;
        trace.foreground_clocks_started = u64::MAX;
        trace.foreground_clocks_completed = u64::MAX;
        trace.heartbeat_clocks_started = u64::MAX;
        trace.heartbeat_clocks_completed = u64::MAX;
        trace.discarded_events = u64::MAX;
        let mut context = context();
        context.phase = ClosePhase::GuardedRequest;
        context.command = Some(u16::MAX);
        context.expected = Some(u16::MAX);
        context.wire_fault = Some(WireFault {
            operation: WireOperation::Framing,
            kind: FaultKind::Io(IoKind::ConnectionAborted),
            os_error: Some(i32::MIN),
            eof: false,
            buffered_bytes: u32::MAX,
        });
        let mut report = trace.report(context, usize::MAX, Duration::from_millis(u64::MAX));
        report.elapsed_millis = u64::MAX;
        let bytes = serde_json::to_vec(&report).unwrap();
        assert!(bytes.len() <= MAX_SERIALIZED_BYTES, "{}", bytes.len());
        assert_eq!(report.events.len(), EVENT_LIMIT);
        assert_eq!(report.buffered_bytes, u32::MAX);
        assert_eq!(report.writes_started, u64::MAX);
        assert!(!String::from_utf8(bytes).unwrap().contains(SECRET));
    }
}
