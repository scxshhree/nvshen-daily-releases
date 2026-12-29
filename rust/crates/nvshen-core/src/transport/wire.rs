use crate::{
    codec::Codec,
    login::md5,
};
use super::diagnostics::{CloseReason, FaultKind, WireFault, WireOperation};
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::Duration,
};
use thiserror::Error;
use tokio::{
    io::AsyncReadExt,
    net::TcpStream,
};

pub const PREAMBLE: &[u8] = b"game_client------------";
pub(super) const MAX_BODY: usize = 4 * 1024 * 1024;
pub(super) const MAX_CACHE: usize = 8 * 1024 * 1024;
pub(super) const GUARD_FRAME_BUDGET: usize = 256;
pub(super) const GUARD_BYTE_BUDGET: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    ReadOnly,
    Mutation,
}

#[derive(Clone, Copy, Debug)]
pub struct RequestSpec {
    pub command: u16,
    pub expected: u16,
    pub effect: Effect,
    pub timeout: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    NotSent,
    UnconfirmedRead,
    UnknownWrite,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("{cause}（{outcome:?}）")]
pub struct Error {
    pub cause: Cause,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Cause {
    #[error("连接已中断")]
    Disconnected,
    #[error("请求超时，旧连接已关闭")]
    Timeout,
    #[error("操作已取消，旧连接已关闭")]
    Cancelled,
    #[error("数据包或字段无效")]
    InvalidPacket,
    #[error("发送前角色、时间或活动条件已变化")]
    ScopeChanged,
}

impl Error {
    pub(super) fn before(cause: Cause) -> Self {
        Self {
            cause,
            outcome: Outcome::NotSent,
        }
    }
    pub(super) fn after(cause: Cause, effect: Effect) -> Self {
        Self {
            cause,
            outcome: if effect == Effect::Mutation {
                Outcome::UnknownWrite
            } else {
                Outcome::UnconfirmedRead
            },
        }
    }
}

#[derive(Debug)]
pub(crate) struct Failure {
    pub(super) cause: Cause,
    pub(super) wire_fault: Option<WireFault>,
    pub(super) server_closed: bool,
}

impl From<Cause> for Failure {
    fn from(cause: Cause) -> Self {
        Self {
            cause,
            wire_fault: None,
            server_closed: false,
        }
    }
}

impl Failure {
    pub(super) fn io(operation: WireOperation, error: &std::io::Error, buffered_bytes: usize) -> Self {
        Self {
            cause: Cause::Disconnected,
            wire_fault: Some(WireFault::io(operation, error, buffered_bytes)),
            server_closed: false,
        }
    }

    pub(super) fn eof(buffered_bytes: usize) -> Self {
        Self {
            cause: Cause::Disconnected,
            wire_fault: Some(WireFault::eof(buffered_bytes)),
            server_closed: false,
        }
    }

    pub(super) fn invalid(kind: FaultKind, buffered_bytes: usize) -> Self {
        Self {
            cause: Cause::InvalidPacket,
            wire_fault: Some(WireFault::invalid(kind, buffered_bytes)),
            server_closed: false,
        }
    }

    pub(super) fn server_closed() -> Self {
        Self {
            cause: Cause::Disconnected,
            wire_fault: None,
            server_closed: true,
        }
    }

    pub(super) fn reason(&self) -> CloseReason {
        if self.server_closed {
            return CloseReason::ServerClosed;
        }
        match self.wire_fault.as_ref().map(|fault| fault.kind) {
            Some(FaultKind::Eof) => CloseReason::PeerEof,
            Some(FaultKind::Io(_)) => CloseReason::IoError,
            Some(_) => CloseReason::InvalidPacket,
            None => match self.cause {
                Cause::Timeout => CloseReason::Timeout,
                Cause::Cancelled => CloseReason::RequestCancelled,
                Cause::InvalidPacket | Cause::ScopeChanged => CloseReason::InvalidPacket,
                Cause::Disconnected => CloseReason::Disconnected,
            },
        }
    }
}

#[derive(Debug)]
pub(crate) struct TerminalFailure {
    pub(super) error: Error,
    pub(super) reason: CloseReason,
    pub(super) wire_fault: Option<WireFault>,
}

impl TerminalFailure {
    pub(super) fn after(failure: Failure, effect: Effect) -> Self {
        Self {
            error: Error::after(failure.cause, effect),
            reason: failure.reason(),
            wire_fault: failure.wire_fault,
        }
    }

    pub(super) fn cancelled(reason: CloseReason, effect: Effect) -> Self {
        Self {
            error: Error::after(Cause::Cancelled, effect),
            reason,
            wire_fault: None,
        }
    }

    pub(super) fn timeout(effect: Effect) -> Self {
        Self {
            error: Error::after(Cause::Timeout, effect),
            reason: CloseReason::Timeout,
            wire_fault: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Packet {
    pub sequence: u64,
    pub command: u16,
    pub body: Arc<[u8]>,
    pub data: Option<Value>,
    pub tail: Arc<[u8]>,
}

pub fn needs_signature(command: u16) -> bool {
    ![10300, 16601, 16602, 16603].contains(&command) && ![111, 200].contains(&(command / 100))
}

pub fn signing_fields(command: u16, index: u32, time: u32) -> Value {
    json!({"sign":md5(format!("{index}{time}{command}DEMO_SIGN_KEY")),"idx":index,
        "code": command.wrapping_add(((u64::from(index) + 5) % 16) as u16),"time":time})
}

pub(crate) async fn read_packet(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    codec: &Codec,
    sequence: &mut u64,
) -> Result<Packet, Failure> {
    loop {
        if let Some(packet) = take_buffered_packet(buffer, codec, sequence)? {
            return Ok(packet);
        }
        let mut chunk = vec![0u8; 16 * 1024];
        let count = stream
            .read(&mut chunk)
            .await
            .map_err(|error| Failure::io(WireOperation::Read, &error, buffer.len()))?;
        if count == 0 {
            return Err(Failure::eof(buffer.len()));
        }
        buffer.extend_from_slice(&chunk[..count]);
        if buffer.len() > MAX_BODY + 4 + chunk.len() {
            return Err(Failure::invalid(FaultKind::BufferLimit, buffer.len()));
        }
    }
}

pub(crate) fn take_buffered_packet(
    buffer: &mut Vec<u8>,
    codec: &Codec,
    sequence: &mut u64,
) -> Result<Option<Packet>, Failure> {
    if buffer.len() < 4 {
        return Ok(None);
    }
    let size = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
    if !(2..=MAX_BODY + 2).contains(&size) {
        return Err(Failure::invalid(FaultKind::InvalidLength, buffer.len()));
    }
    if buffer.len() < size + 4 {
        return Ok(None);
    }
    let command = u16::from_be_bytes(buffer[4..6].try_into().unwrap());
    let body: Arc<[u8]> = buffer[6..size + 4].into();
    *sequence = sequence
        .checked_add(1)
        .ok_or_else(|| Failure::invalid(FaultKind::SequenceOverflow, buffer.len()))?;
    buffer.drain(..size + 4);
    let (data, tail) = match codec.decode(command, &body) {
        Ok(decoded) => (Some(decoded.data), Arc::from(decoded.tail)),
        Err(_) => (None, Arc::from([])),
    };
    Ok(Some(Packet {
        sequence: *sequence,
        command,
        body,
        data,
        tail,
    }))
}
