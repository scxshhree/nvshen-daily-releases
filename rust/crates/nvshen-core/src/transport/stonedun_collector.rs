//! Private child of transport. Collector custody is not a consuming admission.
use super::*;
use crate::{
    accounts::AccountGuard,
    economic_callers::ExecutionAdmission,
    economic_resources::complete_native_packet,
    login::gateway::Role,
    stonedun::{StonedunCommand, StonedunProposal},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::atomic::AtomicBool,
};

#[path = "stonedun_collector_original.rs"]
mod original;

const HISTORY_PACKETS: usize = 2048;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;
const IDLE_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Owner,
    Source,
    Cancelled,
    Clock,
    Sequence,
    Overflow,
    Packet,
    Initiation,
    Ready,
    Duplicate,
    Phase,
    Deadline,
}

struct Source {
    execution: ExecutionAdmission,
    saved: crate::settings::stonedun::Admission,
    account: AccountGuard,
    account_name: String,
    channel: String,
    role: Role,
}

impl Source {
    fn current(&self) -> Result<(), Refusal> {
        self.execution
            .recheck_stonedun_admission(&self.saved, &self.account)
            .map_err(|_| Refusal::Source)?;
        self.account
            .require_original(&self.account_name, &self.channel, &self.role)
            .and_then(|()| self.account.recheck())
            .map_err(|_| Refusal::Source)
    }
}

struct Seal {
    nonce: crate::assets::SessionNonce,
    valid: AtomicBool,
}

/// No public constructor or Clone: only one original Actor can mint this key.
pub(in crate::transport) struct AttemptKey(Arc<Seal>);

/// Non-cloneable, one-use control trigger; never a generic command request.
pub(in crate::transport) struct ControlTrigger {
    owner: Arc<Seal>,
    sequence: u64,
    command: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlPhase {
    Offered,
    Leased,
    Armed,
    Started,
    Written,
}

struct PendingControl {
    trigger: Packet,
    command: u16,
    phase: ControlPhase,
    send_floor: Option<u64>,
}

struct Attempt {
    seal: Arc<Seal>,
    source: Source,
    admitted: Option<crate::login::service::stonedun_read_admission::ReadAdmission>,
    scope: RunScope,
    constraints: Constraints,
    clock: NativeTime,
    cancel: CancellationToken,
    #[cfg(all(test, windows))]
    arm_floor: u64,
    cursor: u64,
    history: Vec<Packet>,
    bytes: usize,
    request_body: Vec<u8>,
    #[cfg(all(test, windows))]
    stage: u32,
    wire_floor: Option<u64>,
    wire_written: bool,
    ack: Option<Packet>,
    before_ack: Vec<Packet>,
    initialization: Option<Packet>,
    result: Option<Packet>,
    result_taken: bool,
    wave: Option<(u8, u16)>,
    action_count: Option<u32>,
    events: BTreeMap<(u16, u8, u32), [u8; 32]>,
    pending: Option<PendingControl>,
    ready_confirmed: bool,
    controls: Vec<(u64, u16, u64, Option<Packet>)>,
    deadline: Instant,
    progress_at: Instant,
    failure: Option<Refusal>,
}

#[derive(Default)]
pub(in crate::transport) struct CollectorSlot {
    active: Option<Attempt>,
}
impl CollectorSlot {pub(in crate::transport) fn is_active(&self)->bool{self.active.is_some()}}

/// Native facts only. No receipt completion, budget or consuming-send methods.
pub(in crate::transport) struct CapturedBattle {
    owner: Arc<Seal>,
    #[cfg(all(test, windows))]
    stage: u32,
    #[cfg(all(test, windows))]
    arm_floor: u64,
    #[cfg(all(test, windows))]
    wire_floor: u64,
    #[cfg(all(test, windows))]
    ack: Packet,
    #[cfg(all(test, windows))]
    initialization: Packet,
    result: Packet,
    #[cfg(all(test, windows))]
    history: Vec<Packet>,
    #[cfg(all(test, windows))]
    controls: Vec<(u64, u16, u64, Option<Packet>)>,
}

impl CapturedBattle {
    #[cfg(all(test, windows))]
    pub(in crate::transport) fn result(&self) -> u8 {
        self.result.data.as_ref().expect("validated native result")["result"]
            .as_u64()
            .expect("validated native result") as u8
    }

    pub(in crate::transport) fn check_original(
        &self,
        actor: &Actor,
        key: &AttemptKey,
    ) -> Result<(), Error> {
        let current = actor.stonedun_battle.active.as_ref()
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        if !Arc::ptr_eq(&self.owner, &key.0)
            || !Arc::ptr_eq(&self.owner, &current.seal)
            || self.owner.nonce != actor.session_nonce
            || !self.owner.valid.load(Ordering::SeqCst)
            || !current.result_taken
            || current.result.as_ref().is_none_or(|result| !same_packet(result, &self.result))
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        Ok(())
    }

    #[cfg(all(test, windows))]
    pub(in crate::transport) fn evidence(&self) -> Value {
        json!({
            "kind":"stonedun-native-battle-facts-v1",
            "stage":self.stage,"armCursor":self.arm_floor,"wireCursor":self.wire_floor,
            "ackSequence":self.ack.sequence,
            "initializationSequence":self.initialization.sequence,
            "resultSequence":self.result.sequence,
            "result":self.result(), "combatType":14,
            "historyPackets":self.history.len(),
            "controls":self.controls.iter().map(|(trigger,command,sent,ready)| json!({
                "triggerSequence":trigger,"command":command,"sendCursor":sent,
                "readyReplySequence":ready.as_ref().map(|packet| packet.sequence)
            })).collect::<Vec<_>>(),
            "originalNativeCustody":self.owner.valid.load(Ordering::SeqCst),
            "independentStateEstablished":false,
            "walletEstablished":false,"receiptCompleted":false,
            "mutationAuthorized":false,"taskCompleted":false
        })
    }
}

fn same_packet(a: &Packet, b: &Packet) -> bool {
    a.sequence == b.sequence
        && a.command == b.command
        && a.body == b.body
        && a.tail == b.tail
        && a.data == b.data
        && Arc::ptr_eq(&a.body, &b.body)
        && Arc::ptr_eq(&a.tail, &b.tail)
}

fn complete<'a>(codec: &Codec, packet: &'a Packet) -> Result<&'a Value, Refusal> {
    let bundled = Codec::bundled().map_err(|_| Refusal::Packet)?;
    let command = packet.command.to_string();
    if serde_json::to_value(codec.schema.recv.get(&command)).ok()
        != serde_json::to_value(bundled.schema.recv.get(&command)).ok()
    {
        return Err(Refusal::Packet);
    }
    complete_native_packet(codec, packet).map_err(|_| Refusal::Packet)
}

fn number(value: &Value, name: &str) -> Result<u64, Refusal> {
    value.get(name).and_then(Value::as_u64).ok_or(Refusal::Packet)
}

fn send_shape(codec: &Codec, command: u16) -> Result<(), Refusal> {
    let bundled = Codec::bundled().map_err(|_| Refusal::Packet)?;
    let key = command.to_string();
    if serde_json::to_value(codec.schema.send.get(&key)).ok()
        != serde_json::to_value(bundled.schema.send.get(&key)).ok()
    {
        return Err(Refusal::Packet);
    }
    Ok(())
}

impl Attempt {
    fn fail(&mut self, refusal: Refusal) {
        if self.failure.is_none() {
            self.failure = Some(refusal);
        }
        self.seal.valid.store(false, Ordering::SeqCst);
    }

    fn live(&self) -> Result<(), Refusal> {
        if let Some(refusal) = self.failure {
            return Err(refusal);
        }
        if self.cancel.is_cancelled() {
            return Err(Refusal::Cancelled);
        }
        let now = Instant::now();
        if now >= self.deadline || now.duration_since(self.progress_at) >= IDLE_LIMIT {
            return Err(Refusal::Deadline);
        }
        match &self.admitted {
            Some(admission) => admission.check_result_live().map_err(|_| Refusal::Source),
            None => self.source.current(),
        }
    }

    fn bind(&self, key: &AttemptKey, nonce: crate::assets::SessionNonce) -> Result<(), Refusal> {
        if !Arc::ptr_eq(&self.seal, &key.0) || self.seal.nonce != nonce {
            return Err(Refusal::Owner);
        }
        self.live()
    }

    fn retain(&mut self, packet: &Packet) -> Result<(), Refusal> {
        if self.cursor.checked_add(1) != Some(packet.sequence) {
            return Err(Refusal::Sequence);
        }
        let bytes = self.bytes.checked_add(packet.body.len())
            .and_then(|bytes| bytes.checked_add(6)).ok_or(Refusal::Overflow)?;
        if self.history.len() >= HISTORY_PACKETS || bytes > HISTORY_BYTES {
            return Err(Refusal::Overflow);
        }
        self.cursor = packet.sequence;
        self.bytes = bytes;
        self.history.push(packet.clone());
        Ok(())
    }

    fn offer(&mut self, packet: &Packet, command: u16) -> Result<(), Refusal> {
        if self.pending.is_some() || needs_signature(command) {
            return Err(Refusal::Phase);
        }
        self.pending = Some(PendingControl {
            trigger: packet.clone(),
            command,
            phase: ControlPhase::Offered,
            send_floor: None,
        });
        Ok(())
    }

    fn initialization(&mut self, packet: &Packet, value: &Value) -> Result<(), Refusal> {
        let wave = u8::try_from(number(value, "current_wave")?).map_err(|_| Refusal::Packet)?;
        let total = u16::try_from(number(value, "total_wave")?).map_err(|_| Refusal::Packet)?;
        if wave == 0 || u16::from(wave) > total {
            return Err(Refusal::Phase);
        }
        let own_object = value.get("objects").and_then(Value::as_array)
            .ok_or(Refusal::Packet)?.iter().any(|object| {
                object["owner_id"].as_u64() == Some(u64::from(self.source.role.rid))
                    && object["owner_srv_id"].as_str() == Some(self.source.role.server_id.as_str())
            });
        if !own_object {
            return Err(Refusal::Owner);
        }
        match packet.command {
            20027 if self.initialization.is_none() => {}
            20020 if self.initialization.is_some() && self.ready_confirmed => {
                let (previous, original_total) = self.wave.ok_or(Refusal::Phase)?;
                if wave <= previous || total != original_total {
                    return Err(Refusal::Duplicate);
                }
            }
            20013 if self.initialization.is_some() && self.ready_confirmed => {
                let (previous, original_total) = self.wave.ok_or(Refusal::Phase)?;
                let action = u32::try_from(number(value, "action_count")?)
                    .map_err(|_| Refusal::Packet)?;
                if wave < previous || total != original_total
                    || self.action_count.is_some_and(|old| action < old)
                {
                    return Err(Refusal::Phase);
                }
                self.action_count = Some(action);
            }
            _ => return Err(Refusal::Duplicate),
        }
        let action = value.get("action_count").and_then(Value::as_u64).unwrap_or(0);
        let event = (packet.command, wave, action as u32);
        if self.events.insert(event, Sha256::digest(&packet.body).into()).is_some() {
            return Err(Refusal::Duplicate);
        }
        self.wave = Some((wave, total));
        if self.initialization.is_none() {
            self.initialization = Some(packet.clone());
        }
        self.ready_confirmed = false;
        self.offer(packet, if packet.command == 20013 { 20028 } else { 20001 })
    }

    fn ready(&mut self, packet: &Packet, value: &Value) -> Result<(), Refusal> {
        let pending = self.pending.as_ref().ok_or(Refusal::Ready)?;
        if pending.command != packet.command
            || pending.phase != ControlPhase::Written
            || pending.send_floor.is_none_or(|floor| packet.sequence <= floor)
            || number(value, "code")? != 1
        {
            return Err(Refusal::Ready);
        }
        let last = self.controls.last_mut().ok_or(Refusal::Ready)?;
        if last.0 != pending.trigger.sequence || last.1 != packet.command || last.3.is_some() {
            return Err(Refusal::Ready);
        }
        last.3 = Some(packet.clone());
        self.pending = None;
        self.ready_confirmed = true;
        self.progress_at = Instant::now();
        Ok(())
    }

    fn observe(&mut self, codec: &Codec, packet: &Packet) -> Result<(), Refusal> {
        self.retain(packet)?;
        if self.failure.is_some() {
            return Ok(());
        }
        let Some(wire) = self.wire_floor else {
            if matches!(packet.command, 13031 | 20001 | 20028 | 20027 | 20013 | 20020 | 20002 | 20004 | 20006) {
                return Err(Refusal::Initiation);
            }
            return Ok(());
        };
        if packet.sequence <= wire {
            return Err(Refusal::Sequence);
        }
        if !matches!(packet.command, 13031 | 20001 | 20028 | 20027 | 20013 | 20020 | 20002 | 20004 | 20006) {
            return Ok(());
        }
        let value = complete(codec, packet)?;
        if packet.command == 13031 {
            self.live()?;
            if !self.wire_written || self.ack.is_some() || number(value, "code")? != 1 {
                return Err(Refusal::Initiation);
            }
            self.ack = Some(packet.clone());
            for held in std::mem::take(&mut self.before_ack) {
                let value = complete(codec, &held)?;
                self.observe_playback(&held, value)?;
            }
            return Ok(());
        }
        if matches!(packet.command, 20001 | 20028) {
            self.live()?;
            return self.ready(packet, value);
        }
        if number(value, "combat_type")? != 14 {
            return Ok(());
        }
        self.live()?;
        if self.ack.is_none() {
            self.before_ack.push(packet.clone());
            return Ok(());
        }
        self.observe_playback(packet, value)
    }

    fn observe_playback(&mut self, packet: &Packet, value: &Value) -> Result<(), Refusal> {
        if self.ack.is_none() || self.result.is_some() {
            return Err(Refusal::Phase);
        }
        match packet.command {
            20027 | 20020 | 20013 => self.initialization(packet, value)?,
            20002 | 20004 => {
                if self.initialization.is_none() || !self.ready_confirmed || self.pending.is_some() {
                    return Err(Refusal::Phase);
                }
                let action = u32::try_from(number(value, "action_count")?)
                    .map_err(|_| Refusal::Packet)?;
                if self.action_count.is_some_and(|old| action < old) {
                    return Err(Refusal::Phase);
                }
                let wave = self.wave.ok_or(Refusal::Phase)?.0;
                if self.events.insert((packet.command, wave, action), Sha256::digest(&packet.body).into()).is_some() {
                    return Err(Refusal::Duplicate);
                }
                self.action_count = Some(action);
                self.offer(packet, if packet.command == 20002 { 20019 } else { 20005 })?;
            }
            20006 => {
                if self.initialization.is_none() || !self.ready_confirmed || self.pending.is_some()
                    || number(value, "result")? > 2
                {
                    return Err(Refusal::Phase);
                }
                self.result = Some(packet.clone());
            }
            _ => return Err(Refusal::Phase),
        }
        self.progress_at = Instant::now();
        Ok(())
    }
}

impl Actor {
    /// Preparation only. The future executor still owes legacy/pending admission.
    #[cfg(all(test, windows))]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::transport) fn stonedun_prepare_collector(
        &mut self,
        execution: ExecutionAdmission,
        account: AccountGuard,
        account_name: &str,
        channel: &str,
        role: &Role,
        scope: &RunScope,
        proposal: &StonedunProposal,
        cancel: &CancellationToken,
    ) -> Result<AttemptKey, Error> {
        if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.stonedun_battle.active.is_some() || cancel.is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        self.drain_scope_input().map_err(|failure| Error::before(failure.cause))?;
        let saved = execution.stonedun_admission(
            &account, account_name, channel, role,
        ).map_err(|_| Error::before(Cause::ScopeChanged))?;
        let options = saved.options().saved_values();
        if proposal.command() != StonedunCommand::Challenge || proposal.required_gold() != 0
            || options != proposal.evidence()["originalOptions"]
            || options["do_challenge"] != true || options["dry_run"] != false
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let wait = options.get("wait_seconds").and_then(Value::as_u64).unwrap_or(60);
        if !(1..=180).contains(&wait) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let source = Source {
            execution, saved, account, account_name: account_name.into(),
            channel: channel.into(), role: role.clone(),
        };
        source.current().map_err(|_| Error::before(Cause::ScopeChanged))?;
        let data = self.latest_role.as_ref()
            .and_then(|packet| complete_native_packet(&self.codec, packet).ok())
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        if data["rid"].as_u64() != Some(u64::from(role.rid))
            || data["srv_id"].as_str() != Some(role.server_id.as_str())
            || data["name"].as_str() != Some(role.name.as_str())
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let clock = self.native_clock.as_ref()
            .filter(|clock| clock.recent_for(NativeClockUse::MutationPreparation))
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?
            .observation(self.session_nonce).map_err(Error::before)?;
        let constraints = Constraints::role_day();
        scope.check(&self.codec, self.session_nonce, self.latest_role.as_ref(),
            self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst), &constraints)
            .map_err(Error::before)?;
        send_shape(&self.codec, 13031).map_err(|_| Error::before(Cause::InvalidPacket))?;
        let request_body = self.codec.encode(13031, &proposal.request_values())
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if request_body.len() != 4 {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let seal = Arc::new(Seal { nonce: self.session_nonce, valid: AtomicBool::new(true) });
        let now = Instant::now();
        self.stonedun_battle.active = Some(Attempt {
            seal: seal.clone(), source, admitted:None, scope: scope.clone(), constraints, clock,
            cancel: cancel.clone(), arm_floor: self.sequence, cursor: self.sequence,
            history: Vec::new(), bytes: 0, request_body, stage: proposal.stage().id(),
            wire_floor: None, wire_written: false, ack: None, before_ack: Vec::new(),
            initialization: None,
            result: None, result_taken: false, wave: None, action_count: None,
            events: BTreeMap::new(), pending: None, ready_confirmed: false, controls: Vec::new(),
            deadline: now + Duration::from_secs(wait), progress_at: now, failure: None,
        });
        Ok(AttemptKey(seal))
    }

    fn stonedun_check_current(&self, key: &AttemptKey, mutation: bool) -> Result<NativeTime, Refusal> {
        let state = self.stonedun_battle.active.as_ref().ok_or(Refusal::Owner)?;
        state.bind(key, self.session_nonce)?;
        if self.stop.is_cancelled() {
            return Err(Refusal::Cancelled);
        }
        if let Some(admission) = &state.admitted {
            return if mutation {
                admission.check_control_actor(
                    &self.codec, self.session_nonce, self.latest_role.as_ref(),
                    self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
                ).map(|(_, clock)| clock).map_err(|_| Refusal::Clock)
            } else {
                admission.check_original_result_actor(
                    &self.codec, self.session_nonce, self.latest_role.as_ref(),
                    self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
                ).map(|(_, clock)| clock).map_err(|_| Refusal::Clock)
            };
        }
        let native = self.native_clock.as_ref().ok_or(Refusal::Clock)?;
        if mutation && !native.recent_for(NativeClockUse::MutationPreparation) {
            return Err(Refusal::Clock);
        }
        let clock = native.observation(self.session_nonce)
            .and_then(|fresh| fresh.continue_from(&state.clock)).map_err(|_| Refusal::Clock)?;
        state.scope.check(
            &self.codec, self.session_nonce, self.latest_role.as_ref(),
            self.native_clock.as_ref(), self.activity_epoch.load(Ordering::SeqCst),
            &state.constraints,
        ).map_err(|_| Refusal::Clock)?;
        Ok(clock)
    }

    /// Call from original remember after role/clock trackers, before cache insertion.
    pub(in crate::transport) fn stonedun_remember(&mut self, packet: &Packet) {
        if let Some(state) = self.stonedun_battle.active.as_mut() {
            if state.seal.nonce != self.session_nonce {
                state.fail(Refusal::Owner);
            }
            if let Err(refusal) = state.observe(&self.codec, packet) {
                state.fail(refusal);
            }
        }
    }

    /// Call at the top of original send, before encoding1197 or touching its index.
    /// Keep the returned exact account permit alive through write_all.
    pub(in crate::transport) fn stonedun_before_send(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<Option<crate::accounts::SendPermit>, Failure> {
        if self.stonedun_battle.active.is_none() {
            return Ok(None);
        }
        if self.stop.is_cancelled() {
            self.stonedun_battle.active.as_mut().unwrap().fail(Refusal::Cancelled);
            return Err(Cause::Cancelled.into());
        }
        // A pre-replied ready frame already available on the original socket
        // cannot be relabelled by a subsequent outbound ready request.
        self.drain_scope_input()?;
        send_shape(&self.codec, command).map_err(|_| Failure::from(Cause::InvalidPacket))?;
        let state = self.stonedun_battle.active.as_ref().unwrap();
        let key = AttemptKey(state.seal.clone());
        if matches!(command, 1199 | 10300 | 13030 | 20030) && body.is_empty() {
            // A read cannot renew a control trigger or the original deadline.
            state.live().map_err(|_| Failure::from(Cause::ScopeChanged))?;
            return Ok(None);
        }
        let checked = self.stonedun_check_current(&key, true);
        let clock = match checked {
            Ok(clock) => clock,
            Err(refusal) => {
                self.stonedun_battle.active.as_mut().unwrap().fail(refusal);
                return Err(Cause::ScopeChanged.into());
            }
        };
        let state = self.stonedun_battle.active.as_mut().unwrap();
        let allowed = if command == 13031 {
            state.wire_floor.is_none() && body == state.request_body
        } else {
            matches!(command, 20001 | 20028 | 20019 | 20005)
                && !needs_signature(command) && body.is_empty()
                && state.pending.as_ref().is_some_and(|pending| {
                    pending.command == command && pending.phase == ControlPhase::Armed
                })
        };
        if !allowed {
            state.fail(Refusal::Phase);
            return Err(Cause::ScopeChanged.into());
        }
        let permit = state.source.account.send_permit()
            .map_err(|_| Failure::from(Cause::ScopeChanged))?;
        state.source.current().map_err(|_| Failure::from(Cause::ScopeChanged))?;
        state.clock = clock;
        if command == 13031 {
            state.wire_floor = Some(self.sequence);
        } else {
            let pending = state.pending.as_mut().unwrap();
            pending.phase = ControlPhase::Started;
            pending.send_floor = Some(self.sequence);
        }
        Ok(Some(permit))
    }

    /// Call only after original write_all returns Ok, before publishing send success.
    pub(in crate::transport) fn stonedun_after_send(
        &mut self,
        command: u16,
    ) -> Result<(), Failure> {
        let Some(state) = self.stonedun_battle.active.as_mut() else { return Ok(()) };
        if command == 13031 {
            if state.wire_floor.is_none() || state.wire_written {
                state.fail(Refusal::Initiation);
                return Err(Cause::ScopeChanged.into());
            }
            state.wire_written = true;
        } else if matches!(command, 20001 | 20028 | 20019 | 20005) {
            let pending = state.pending.as_mut().ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
            if pending.command != command || pending.phase != ControlPhase::Started {
                state.fail(Refusal::Phase);
                return Err(Cause::ScopeChanged.into());
            }
            pending.phase = ControlPhase::Written;
            state.controls.push((pending.trigger.sequence, command,
                pending.send_floor.ok_or_else(|| Failure::from(Cause::ScopeChanged))?, None));
            if matches!(command, 20019 | 20005) {
                state.pending = None;
            }
        }
        Ok(())
    }

    pub(in crate::transport) fn stonedun_control(
        &mut self,
        key: &AttemptKey,
    ) -> Result<Option<ControlTrigger>, Error> {
        if let Err(refusal) = self.stonedun_check_current(key, true) {
            if let Some(state) = self.stonedun_battle.active.as_mut() { state.fail(refusal); }
            return Err(Error::before(Cause::ScopeChanged));
        }
        let state = self.stonedun_battle.active.as_mut().unwrap();
        let Some(pending) = state.pending.as_mut() else { return Ok(None) };
        if pending.phase != ControlPhase::Offered {
            return Ok(None);
        }
        pending.phase = ControlPhase::Leased;
        Ok(Some(ControlTrigger {
            owner: state.seal.clone(), sequence: pending.trigger.sequence, command: pending.command,
        }))
    }

    pub(in crate::transport) async fn stonedun_send_control(
        &mut self,
        trigger: ControlTrigger,
    ) -> Result<(), Error> {
        self.drain_scope_input().map_err(|failure| Error::after(failure.cause, Effect::Mutation))?;
        let state = self.stonedun_battle.active.as_ref()
            .ok_or_else(|| Error::before(Cause::ScopeChanged))?;
        if !Arc::ptr_eq(&state.seal, &trigger.owner)
            || state.pending.as_ref().is_none_or(|pending| {
                pending.phase != ControlPhase::Leased || pending.command != trigger.command
                    || pending.trigger.sequence != trigger.sequence
            })
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let body = self.codec.encode(trigger.command, &json!({}))
            .map_err(|_| Error::before(Cause::InvalidPacket))?;
        if !body.is_empty() || needs_signature(trigger.command) {
            return Err(Error::before(Cause::InvalidPacket));
        }
        // Leasing alone cannot authorize the wire; consuming this exact token arms one send.
        let state = self.stonedun_battle.active.as_mut().unwrap();
        if state.failure.is_some() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        state.pending.as_mut().unwrap().phase = ControlPhase::Armed;
        // send's original hooks recheck source/time and hold the account send permit.
        let sent = self.send(trigger.command, &body).await;
        if sent.is_err() {
            // An early drain/encoding refusal must not leave a reusable armed send.
            self.stonedun_battle.active.as_mut().unwrap().fail(Refusal::Phase);
        }
        sent.map_err(|failure| Error::after(failure.cause, Effect::Mutation))
    }

    pub(in crate::transport) fn stonedun_take_battle(
        &mut self,
        key: &AttemptKey,
    ) -> Result<Option<CapturedBattle>, Error> {
        if let Err(refusal) = self.stonedun_check_current(key, false) {
            if let Some(state) = self.stonedun_battle.active.as_mut() { state.fail(refusal); }
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        let state = self.stonedun_battle.active.as_mut().unwrap();
        let Some(result) = &state.result else { return Ok(None) };
        if state.result_taken || state.pending.is_some() || !state.ready_confirmed {
            return Err(Error::after(Cause::ScopeChanged, Effect::Mutation));
        }
        state.result_taken = true;
        state.wire_floor.unwrap();
        state.ack.as_ref().unwrap();
        state.initialization.as_ref().unwrap();
        Ok(Some(CapturedBattle {
            owner: state.seal.clone(),
            #[cfg(all(test, windows))]
            stage: state.stage,
            #[cfg(all(test, windows))]
            arm_floor: state.arm_floor,
            #[cfg(all(test, windows))]
            wire_floor: state.wire_floor.unwrap(),
            #[cfg(all(test, windows))]
            ack: state.ack.clone().unwrap(),
            #[cfg(all(test, windows))]
            initialization: state.initialization.clone().unwrap(),
            result: result.clone(),
            #[cfg(all(test, windows))]
            history: state.history.clone(),
            #[cfg(all(test, windows))]
            controls: state.controls.clone(),
        }))
    }

    pub(in crate::transport) fn stonedun_abort_collector(&mut self) {
        if let Some(state) = self.stonedun_battle.active.as_mut() {
            state.fail(Refusal::Cancelled);
        }
    }
}

#[cfg(all(test, windows))]
#[path = "stonedun_collector_tests.rs"]
mod tests;
