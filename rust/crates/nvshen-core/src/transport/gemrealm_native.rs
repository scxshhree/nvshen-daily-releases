//! Sole original Actor owns all reads, battle controls and durable mutations.
use super::*;
use crate::{
    economic::{gemrealm::Permit, Journal},
    gemrealm as domain,
    login::service::gemrealm::GemrealmAdmission,
    settings::recruit::DeferredJournalCustody,
};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU8},
        Arc, Mutex,
    },
};
macro_rules! gem_observed {
    ($point:literal,$result:expr) => {{
        let result = $result;
        #[cfg(all(test, windows))]
        if let Err(error) = &result {
            eprintln!("[duel-first-refusal] point={} error={error:?}", $point);
        }
        result
    }};
}
struct Invocation {
    admission: GemrealmAdmission,
    cancel: CancellationToken,
    live: Arc<AtomicBool>,
    run: uuid::Uuid,
    journal: DeferredJournalCustody,
    legacy: Option<crate::settings::gemrealm_legacy::Legacy>,
}
impl Invocation {
    fn current(&self) -> Result<(), String> {
        if self.cancel.is_cancelled() || !self.live.load(Ordering::SeqCst) {
            return Err(domain::bad());
        }
        gem_observed!("invocation-admission", self.admission.current())?;
        gem_observed!("invocation-journal", self.journal.current())?;
        if let Some(legacy) = &self.legacy {
            legacy.current()?;
        }
        Ok(())
    }
}
struct Attempt {
    invocation: Arc<Invocation>,
    id: uuid::Uuid,
    before: domain::Snapshot,
    plan: domain::Plan,
    policy: Option<crate::spending::Policy>,
    packets: Vec<Packet>,
    reads: Vec<domain::Read>,
    selected: Instant,
    wire: AtomicU8,
    ever: AtomicBool,
}
#[derive(Clone)]
pub(crate) struct Owner(Arc<Attempt>);
impl Owner {
    pub(crate) fn admission(&self) -> &GemrealmAdmission {
        &self.0.invocation.admission
    }
    pub(crate) fn current(&self) -> Result<(), String> {
        self.0.invocation.current()
    }
    pub(crate) fn original(&self) -> Result<(), String> {
        self.admission().original()?;
        self.0.invocation.journal.original()
    }
    pub(crate) fn reward_lease(
        &self,
    ) -> Result<crate::receipts::helper_boundary::FreeLease, String> {
        self.admission().reward_lease(&self.0.invocation.journal)
    }
    pub(crate) fn never_entered(&self) -> Result<(), String> {
        self.original()?;
        if self.0.ever.load(Ordering::SeqCst) || self.0.wire.load(Ordering::SeqCst) > 1 {
            return Err(domain::bad());
        }
        Ok(())
    }
    pub(crate) fn id(&self) -> uuid::Uuid {
        self.0.id
    }
    pub(crate) fn run(&self) -> uuid::Uuid {
        self.0.invocation.run
    }
    pub(crate) fn before(&self) -> &domain::Snapshot {
        &self.0.before
    }
    pub(crate) fn policy(&self) -> Option<&crate::spending::Policy> {
        self.0.policy.as_ref()
    }
    pub(crate) fn plan(&self) -> &domain::Plan {
        &self.0.plan
    }
    pub(crate) fn packets(&self) -> &[Packet] {
        &self.0.packets
    }
    pub(crate) fn reads(&self) -> &[domain::Read] {
        &self.0.reads
    }
    pub(crate) fn path(&self) -> &Path {
        self.0.invocation.journal.path()
    }
}
#[cfg(all(test, windows))]
thread_local! {static PARTIAL:std::cell::Cell<Option<u16>>=const{std::cell::Cell::new(None)};}
#[cfg(all(test, windows))]
pub(crate) fn partial_next(command: u16) {
    assert!([30701, 30702, 30703, 11212].contains(&command));
    PARTIAL.with(|s| assert!(s.replace(Some(command)).is_none()));
}
#[cfg(all(test, windows))]
pub(in crate::transport) fn take_partial(command: u16, wire: &[u8]) -> Option<usize> {
    PARTIAL.with(|s| {
        if s.get() == Some(command) {
            s.set(None);
            let first = u32::from_be_bytes(wire[..4].try_into().unwrap()) as usize;
            let offset = if u16::from_be_bytes(wire[4..6].try_into().unwrap()) == 1197 {
                first + 4
            } else {
                0
            };
            let end = (offset + 7).min(wire.len().saturating_sub(1));
            assert!(offset < end && end < wire.len());
            Some(end)
        } else {
            None
        }
    })
}
#[cfg(all(test, windows))]
thread_local! {static BATTLE_CLOCKS:std::cell::RefCell<Vec<(u64,u16,Value)>>=const{std::cell::RefCell::new(Vec::new())};}
#[cfg(all(test, windows))]
pub(crate) fn take_battle_clocks() -> Vec<(u64, u16, Value)> {
    BATTLE_CLOCKS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}
#[cfg(all(test, windows))]
type Hook = (&'static str, Box<dyn FnOnce(&Owner)>);
#[cfg(all(test, windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test, windows))]
pub(crate) fn set_hook(point: &'static str, hook: Box<dyn FnOnce(&Owner)>) {
    HOOK.with(|slot| assert!(slot.borrow_mut().replace((point, hook)).is_none()));
}
#[cfg(all(test, windows))]
pub(crate) fn point(point: &'static str, owner: &Owner) {
    let hook = HOOK.with(|slot| {
        let mut held = slot.borrow_mut();
        if held.as_ref().is_some_and(|(p, _)| *p == point) {
            held.take()
        } else {
            None
        }
    });
    if let Some((_, hook)) = hook {
        hook(owner);
    }
}
#[cfg(all(test, windows))]
pub(crate) struct HookReset;
#[cfg(all(test, windows))]
impl Drop for HookReset {
    fn drop(&mut self) {
        HOOK.with(|slot| *slot.borrow_mut() = None);
        PARTIAL.with(|slot| slot.set(None));
        BATTLE_CLOCKS.with(|slot| slot.borrow_mut().clear());
    }
}
struct Query {
    values: Value,
    command: u16,
    body: Vec<u8>,
    floor: u64,
    began: Instant,
    written: bool,
    wire: Option<Vec<u8>>,
    packets: Vec<Packet>,
    last: Option<Instant>,
}
pub(in crate::transport) struct State {
    invocation: Arc<Invocation>,
    cursor: u64,
    frames: Vec<Packet>,
    bytes: usize,
    reads: Vec<domain::Read>,
    query: Option<Query>,
    owner: Option<Owner>,
    permit: Option<Arc<Mutex<Permit>>>,
    failure: Option<Cause>,
    battle: Option<domain::battle::Battle>,
    control: Option<(u16, Vec<u8>, u64)>,
    controls: Vec<domain::Control>,
}
impl State {
    pub(in crate::transport) fn remember(&mut self, codec: &Codec, packet: &Packet, at: Instant) {
        let result = (|| {
            if packet.sequence != self.cursor + 1 || self.frames.len() >= 16384 {
                return Err(Cause::ScopeChanged);
            }
            self.cursor = packet.sequence;
            self.bytes = self
                .bytes
                .checked_add(packet.body.len() + 6)
                .filter(|v| *v <= 64 * 1024 * 1024)
                .ok_or(Cause::ScopeChanged)?;
            domain::native(codec, packet).map_err(|_| Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            #[cfg(all(test, windows))]
            if matches!(packet.command, 1199 | 20001 | 20028 | 20002) && self.battle.is_some() {
                BATTLE_CLOCKS.with(|slot| {
                    slot.borrow_mut().push((
                        packet.sequence,
                        packet.command,
                        packet.data.clone().expect("complete actual battle frame"),
                    ))
                });
            }
            if matches!(packet.command, 10310 | 10102) {
                return Err(Cause::ScopeChanged);
            }
            if self.owner.is_none()
                && self.query.is_none()
                && matches!(
                    packet.command,
                    20027 | 20020 | 20013 | 20002 | 20004 | 20006 | 30701 | 30702 | 30703 | 11212
                )
            {
                return Err(Cause::ScopeChanged);
            }
            if packet.command == 0
                && self.owner.is_some()
                && packet.data.as_ref().is_none_or(|v| v["code"] != 1)
            {
                return Err(Cause::ScopeChanged);
            }
            if let Some(query) = &mut self.query {
                if !query.written || packet.sequence <= query.floor {
                    return Err(Cause::ScopeChanged);
                }
                query.last = Some(at);
                let belongs = packet.command == query.command
                    || query.command == 10300 && matches!(packet.command, 10301 | 10302)
                    || matches!(
                        (query.command, packet.command),
                        (10500, 10504) | (10501, 10505)
                    );
                if belongs {
                    if !matches!(packet.command, 10504 | 10505)
                        && query.packets.iter().any(|p| p.command == packet.command)
                    {
                        return Err(Cause::ScopeChanged);
                    }
                    query.packets.push(packet.clone());
                }
            }
            if matches!(packet.command, 30701 | 30702 | 30703 | 11212) {
                let owner = self.owner.as_ref().ok_or(Cause::ScopeChanged)?;
                let task = owner.admission().options().task;
                if owner.0.wire.load(Ordering::SeqCst) != 2
                    || self
                        .query
                        .as_ref()
                        .is_none_or(|q| q.command != packet.command)
                    || !owner
                        .plan()
                        .commands(task)
                        .map_err(|_| Cause::ScopeChanged)?
                        .contains(&packet.command)
                {
                    return Err(Cause::ScopeChanged);
                }
                self.permit
                    .as_ref()
                    .ok_or(Cause::ScopeChanged)?
                    .try_lock()
                    .map_err(|_| Cause::ScopeChanged)?
                    .ack(packet)
                    .map_err(|_| Cause::ScopeChanged)?;
                if matches!(packet.command, 30703)
                    && packet.data.as_ref().is_some_and(|v| v["code"] == 1)
                {
                    self.battle = Some(
                        domain::battle::Battle::challenge(
                            owner.plan(),
                            owner.admission().role(),
                            task,
                            owner.before().cursor,
                            at,
                            owner.admission().options().wait,
                        )
                        .map_err(|_| Cause::ScopeChanged)?,
                    );
                }
            } else if let Some(battle) = &mut self.battle {
                if self.query.as_ref().is_none_or(|q| q.command != 20060)
                    || !matches!(packet.command, 20013 | 20002)
                {
                    battle
                        .observe(codec, packet, at)
                        .map_err(|_| Cause::ScopeChanged)?;
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.failure.get_or_insert(e);
        }
    }
}
pub(in crate::transport) struct Input {
    admission: GemrealmAdmission,
    cancel: CancellationToken,
    live: Arc<AtomicBool>,
    reply: oneshot::Sender<Result<Report, Error>>,
}
impl Input {
    pub(in crate::transport) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}
struct Caller(Arc<AtomicBool>);
impl Drop for Caller {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) occupied: u32,
    pub(crate) robs: u32,
    pub(crate) abandoned: u32,
    pub(crate) formations: u32,
    pub(crate) bought: u32,
    pub(crate) fights: u32,
    pub(crate) resumed: u32,
    pub(crate) wins: u32,
    pub(crate) losses: u32,
    pub(crate) pending: bool,
    pub(crate) stopped: Option<String>,
    pub(crate) last: Option<Value>,
    pub(crate) facts: Vec<Value>,
    pub(crate) closed: bool,
    pub(crate) idle: bool,
    pub(crate) reason: Option<String>,
    pub(crate) preview: bool,
    pub(crate) satisfied: bool,
}
impl Session {
    pub(crate) async fn run_gemrealm(
        &self,
        admission: GemrealmAdmission,
        cancel: &CancellationToken,
    ) -> Result<Report, Error> {
        admission
            .current()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if self.scope_nonce() != admission.nonce() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let live = Arc::new(AtomicBool::new(true));
        let _caller = Caller(live.clone());
        let (reply, receive) = oneshot::channel();
        tokio::select! {biased;_=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),_=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),sent=self.messages.send(Message::Gemrealm(Box::new(Input{admission,cancel:cancel.clone(),live,reply})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,}
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}
impl Actor {
    fn gem_project_auto_claim(
        invocation: &Invocation, snapshot: &domain::Snapshot, report: &mut Report,
    ) {
        let projected = (|| {
            invocation.admission.current()?;
            let role = invocation.admission.role();
            let (page, hole) = domain::owned(&snapshot.state)?;
            let held = snapshot.held.as_ref().or(snapshot.target.as_ref())
                .ok_or("持有坑位明细缺失")?;
            let occupied_at = domain::n(&snapshot.state, "occupy_time")?;
            if domain::location(held, false)? != (page, hole)
                || held["rid"] != role.rid || held["name"] != role.name
                || domain::n(held, "left_time")? == 0 || occupied_at > snapshot.now
                || domain::n(held, "occupy_begin_time")? != occupied_at
            {
                return Err("持有坑位身份未确认".into());
            }
            crate::settings::gemrealm_legacy::publish_auto_claim(
                invocation.admission.source_folder().ok_or("原设置目录不可用")?,
                invocation.admission.account(), role, page, hole, occupied_at,
            )
        })();
        if projected.is_err() {
            if let Some(reason) = report.reason.as_mut() {
                reason.push_str("；认领记录未保存，不会重发已确认的操作");
            }
            report.facts.push(json!({"localClaimProjection":"notSaved"}));
        } else {
            report.facts.push(json!({"localClaimProjection":"saved"}));
        }
    }

    fn gem_check(&mut self, refresh: bool, battle: bool, drain: bool) -> Result<(), Cause> {
        let state = self.gemrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(e) = state.failure {
            return Err(e);
        }
        let invocation = state.invocation.clone();
        gem_observed!("check-invocation", invocation.current()).map_err(|_| Cause::ScopeChanged)?;
        if self.stop.is_cancelled() {
            return Err(Cause::Disconnected);
        }
        if drain {
            self.drain_recruit_input().map_err(|e| e.cause)?;
            if !self.buffer.is_empty() {
                return Err(Cause::ScopeChanged);
            }
        }
        let state = self.gemrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor != self.sequence {
            return Err(Cause::ScopeChanged);
        }
        if let Some(e) = state.failure {
            return Err(e);
        }
        if battle {
            let b = state.battle.as_ref().ok_or(Cause::ScopeChanged)?;
            if Instant::now() >= b.end {
                return Err(Cause::Timeout);
            }
        }
        gem_observed!("actor-clock", invocation.admission.clock_after_current(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
            battle,
            refresh,
        ))?;
        invocation.current().map_err(|_| Cause::ScopeChanged)
    }
    fn gem_final(&mut self, owner: &Owner) -> Result<(), Cause> {
        self.gem_check(false, false, true)?;
        owner.current().map_err(|_| Cause::ScopeChanged)?;
        let state = self.gemrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        if state
            .owner
            .as_ref()
            .is_none_or(|held| !Arc::ptr_eq(&held.0, &owner.0))
            || self.sequence < owner.before().cursor
            || owner.0.selected.elapsed() >= Duration::from_secs(10)
            || owner.0.wire.load(Ordering::SeqCst) > 1
            || !self.buffer.is_empty()
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
    pub(in crate::transport) fn gemrealm_before_send(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<Option<crate::accounts::SendPermit>, Failure> {
        let Some(state) = &self.gemrealm else {
            return if matches!(command,30701|30702|30703)||command==11212&&body.first()==Some(&30) {
                Err(Cause::ScopeChanged.into())
            } else {
                Ok(None)
            };
        };
        let admission = state.invocation.admission.clone();
        if let Some((held, bytes, _)) = &state.control {
            if command != *held || body != bytes {
                return Err(Cause::ScopeChanged.into());
            }
            state
                .battle
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .live(Instant::now())
                .map_err(|_| Cause::Timeout)?;
            self.gem_check(false, true, false).map_err(Failure::from)?;
        } else {
            let query = state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            if query.command != command || query.body != body || query.written {
                return Err(Cause::ScopeChanged.into());
            }
            if matches!(command, 30701 | 30702 | 30703 | 11212) {
                let owner = state.owner.as_ref().ok_or(Cause::ScopeChanged)?.clone();
                self.gem_final(&owner).map_err(Failure::from)?;
            } else {
                let battle = state.battle.is_some();
                self.gem_check(command == 1199, battle, false)
                    .map_err(Failure::from)?;
            }
        }
        admission
            .send_permit()
            .map(Some)
            .map_err(|_| Cause::ScopeChanged.into())
    }
    pub(in crate::transport) fn gemrealm_sending(
        &mut self,
        command: u16,
        body: &[u8],
        wire: &[u8],
        floor: u64,
    ) -> Result<(), Failure> {
        let Some(state) = &self.gemrealm else {
            return Ok(());
        };
        let initial = state.owner.as_ref().is_some_and(|owner| {
            owner
                .plan()
                .commands(owner.admission().options().task)
                .is_ok_and(|commands| commands.contains(&command))
                && owner.0.wire.load(Ordering::SeqCst) == 0
        });
        if initial {
            let owner = state.owner.as_ref().ok_or(Cause::ScopeChanged)?.clone();
            if !matches!(owner.plan(), domain::Plan::Resume { .. }) {
                self.gem_final(&owner).map_err(Failure::from)?;
            } else {
                self.gem_check(false, true, false).map_err(Failure::from)?;
                if owner.0.selected.elapsed() >= Duration::from_secs(10)
                    || self.sequence < owner.before().cursor
                {
                    return Err(Cause::ScopeChanged.into());
                }
            }
            owner
                .0
                .wire
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .map_err(|_| Cause::ScopeChanged)?;
            self.gemrealm
                .as_ref()
                .and_then(|s| s.permit.as_ref())
                .ok_or(Cause::ScopeChanged)?
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .wire(command, floor, body, wire)
                .map_err(|_| Cause::ScopeChanged)?;
        }
        if let Some(state) = &mut self.gemrealm {
            if let Some((held, bytes, token)) = &state.control {
                if command != *held || body != bytes {
                    return Err(Cause::ScopeChanged.into());
                }
                state.controls.push(domain::Control {
                    command,
                    token: *token,
                    floor,
                    body: body.to_vec(),
                    wire: wire.to_vec(),
                });
            }
            if let Some(query) = &mut state.query {
                if query.command == command {
                    query.wire = Some(wire.to_vec());
                }
            }
        }
        Ok(())
    }
    pub(in crate::transport) fn gemrealm_socket(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<Option<crate::economic::gemrealm::Socket>, Failure> {
        let Some(state) = &self.gemrealm else {
            return Ok(None);
        };
        let Some(owner) = state.owner.clone() else {
            return Ok(None);
        };
        if owner.0.wire.load(Ordering::SeqCst) >= 2 && state.control.is_some() {
            let (held, bytes, token) = state.control.as_ref().ok_or(Cause::ScopeChanged)?;
            if command != *held || body != bytes || *token > self.sequence {
                return Err(Cause::ScopeChanged.into());
            }
            let permit = state.permit.clone().ok_or(Cause::ScopeChanged)?;
            let socket = permit
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .battle_socket()
                .map_err(|_| Cause::ScopeChanged)?;
            self.gem_check(false, true, true).map_err(Failure::from)?;
            self.gemrealm
                .as_ref()
                .and_then(|s| s.battle.as_ref())
                .ok_or(Cause::ScopeChanged)?
                .live(Instant::now())
                .map_err(|_| Cause::Timeout)?;
            return Ok(Some(socket));
        }
        if !owner
            .plan()
            .commands(owner.admission().options().task)
            .map_err(|_| Cause::ScopeChanged)?
            .contains(&command)
            || owner.0.wire.load(Ordering::SeqCst) != 1
        {
            return Ok(None);
        }
        #[cfg(all(test, windows))]
        point("socket-before-lock", &owner);
        let permit = state.permit.clone().ok_or(Cause::ScopeChanged)?;
        let socket = permit
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .socket(command, self.sequence, body)
            .map_err(|_| Cause::ScopeChanged)?;
        if matches!(owner.plan(), domain::Plan::Resume { .. }) {
            self.gem_check(false, true, true).map_err(Failure::from)?;
            if owner.0.selected.elapsed() >= Duration::from_secs(10)
                || self.sequence < owner.before().cursor
            {
                return Err(Cause::ScopeChanged.into());
            }
        } else {
            self.gem_final(&owner).map_err(Failure::from)?;
        }
        owner
            .0
            .wire
            .compare_exchange(1, 3, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| Cause::ScopeChanged)?;
        owner.0.ever.store(true, Ordering::SeqCst);
        Ok(Some(socket))
    }
    pub(in crate::transport) fn gemrealm_written(&mut self, command: u16) -> Result<(), Failure> {
        if let Some(state) = &mut self.gemrealm {
            if let Some(query) = &mut state.query {
                if query.command == command {
                    if query.written {
                        return Err(Cause::ScopeChanged.into());
                    }
                    query.written = true;
                }
            }
            if let Some(owner) = &state.owner {
                if owner
                    .plan()
                    .commands(owner.admission().options().task)
                    .map_err(|_| Cause::ScopeChanged)?
                    .contains(&command)
                    && owner.0.wire.load(Ordering::SeqCst) == 3
                {
                    owner.0.ever.store(true, Ordering::SeqCst);
                    owner.0.wire.store(2, Ordering::SeqCst);
                }
            }
        }
        Ok(())
    }
    async fn gem_query(&mut self, command: u16, values: Value) -> Result<Vec<Packet>, Cause> {
        if !matches!(command, 1199 | 30701 | 30702 | 30703 | 11212)
            && self.gemrealm.as_ref().is_some_and(|state| state.battle.is_none())
            && crate::run_scope::crossladder_clock::read_needs_clock_refresh(self.native_clock.as_ref(), Instant::now())
        {
            self.gem_query_once(1199, json!({})).await?;
        }
        self.gem_query_once(command, values).await
    }
    async fn gem_query_once(&mut self, command: u16, values: Value) -> Result<Vec<Packet>, Cause> {
        let mutation = matches!(command, 30701 | 30702 | 30703 | 11212);
        if !mutation && domain::query_allowed(command, &values).is_err() {
            return Err(Cause::ScopeChanged);
        }
        let battle = self.gemrealm.as_ref().is_some_and(|s| s.battle.is_some());
        let check = self.gem_check(command == 1199, battle, true);
        #[cfg(test)]
        if check.is_err() {
            eprintln!("[duel-first-refusal] query={command} battle={battle}");
        }
        check?;
        let began = Instant::now();
        let end = (began + Duration::from_secs(6)).min(
            self.gemrealm
                .as_ref()
                .and_then(|s| s.battle.as_ref())
                .map_or(began + Duration::from_secs(6), |b| b.end),
        );
        let body = self
            .codec
            .encode(command, &values)
            .map_err(|_| Cause::InvalidPacket)?;
        let state = self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {
            return Err(Cause::ScopeChanged);
        }
        let invocation = state.invocation.clone();
        state.query = Some(Query {
            values: values.clone(),
            command,
            body: body.clone(),
            floor: self.sequence,
            began,
            written: false,
            wire: None,
            packets: vec![],
            last: None,
        });
        let stop = self.stop.clone();
        tokio::select! {biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,}
        let wanted = if command == 10300 {
            vec![10301, 10302]
        } else {
            vec![command]
        };
        loop {
            self.gem_check(command == 1199, battle, false)?;
            let query = self
                .gemrealm
                .as_ref()
                .and_then(|s| s.query.as_ref())
                .ok_or(Cause::ScopeChanged)?;
            let ready = wanted
                .iter()
                .all(|c| query.packets.iter().any(|p| p.command == *c));
            let last = query.last;
            let due = if ready {
                last.ok_or(Cause::ScopeChanged)? + Duration::from_millis(250)
            } else {
                end
            };
            if ready && Instant::now() >= due {
                let previous = self.sequence;
                self.gem_check(command == 1199, battle, true)?;
                let fresh = self
                    .gemrealm
                    .as_ref()
                    .and_then(|s| s.query.as_ref())
                    .ok_or(Cause::ScopeChanged)?;
                if previous == self.sequence && fresh.last == last && Instant::now() < end {
                    break;
                }
                if Instant::now() >= end {
                    return Err(Cause::Timeout);
                }
                continue;
            }
            if Instant::now() >= end {
                return Err(Cause::Timeout);
            }
            let counter = self.stonedun_reads.input_counter();
            tokio::select! {biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due.min(end))=>{},packet=self.read_actor_observed_packet(&counter)=>{self.remember(packet.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
        let state = self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?;
        let query = state.query.take().ok_or(Cause::ScopeChanged)?;
        if !mutation {
            state.reads.push(domain::Read {
                command,
                values: query.values,
                floor: query.floor,
                through: self.sequence,
                body: query.body,
                wire: query.wire.ok_or(Cause::ScopeChanged)?,
            });
        }
        Ok(query.packets)
    }
    async fn gem_snapshot(
        &mut self,
        full: bool,
        target: Option<&Value>,
    ) -> Result<(domain::Snapshot, Vec<Packet>, Vec<domain::Read>), Cause> {
        let task = domain::Task::Gem;
        let floor = self.sequence;
        let start = self
            .gemrealm
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .reads
            .len();
        for command in [
            1199, 30704, 10500, 10501, 10502, 10503, 10300, 20030, 30705, 1199,
        ] {
            self.gem_query(command, json!({})).await?;
        }
        self.gem_query(11211, json!({"type":30})).await?;
        let form = self
            .gemrealm
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .frames
            .iter()
            .rev()
            .find(|p| p.command == 11211)
            .and_then(|p| p.data.as_ref())
            .ok_or(Cause::ScopeChanged)?;
        if full
            && (self
                .gemrealm
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .invocation
                .admission
                .options()
                .optimize
                || domain::list(form, "pos_info")
                    .map_err(|_| Cause::ScopeChanged)?
                    .is_empty())
        {
            self.gem_query(11025, json!({})).await?;
        }
        let current = self
            .gemrealm
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .frames
            .iter()
            .rev()
            .find(|p| p.command == 30704)
            .and_then(|p| p.data.as_ref())
            .ok_or(Cause::ScopeChanged)?;
        let held = domain::owned(current).map_err(|_| Cause::ScopeChanged)?;
        if held != (0, 0) {
            self.gem_query(30706, json!({"page_id":held.0,"hole_id":held.1}))
                .await?;
        }
        if let Some(t) = target {
            self.gem_query(
                30706,
                json!({"page_id":t["page_id"],"hole_id":t["hole_id"]}),
            )
            .await?;
        }
        if full {
            self.gem_query(20060, json!({"combat_type":30})).await?;
        }
        self.gem_query(30704, json!({})).await?;
        self.gem_query(1199, json!({})).await?;
        let state = self.gemrealm.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets = state
            .frames
            .iter()
            .filter(|p| p.sequence > floor)
            .cloned()
            .collect::<Vec<_>>();
        let reads = state.reads[start..].to_vec();
        let before = gem_observed!(
            "snapshot-model",
            domain::snapshot(
                &self.codec,
                state.invocation.admission.role(),
                task,
                &packets,
                &reads
            )
        )
        .map_err(|_| Cause::ScopeChanged)?;
        if domain::n(&before.state, "end_time").map_err(|_| Cause::ScopeChanged)? > before.now {
            state.invocation.admission.bind_season(
                domain::n(&before.state, "end_time").map_err(|_| Cause::ScopeChanged)?,
            )?;
        }
        Ok((before, packets, reads))
    }
    async fn gem_scan(
        &mut self,
        before: &domain::Snapshot,
        losses: &std::collections::BTreeSet<(u32, u32, u32)>,
    ) -> Result<Vec<Value>, Cause> {
        let invocation = self
            .gemrealm
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .invocation
            .clone();
        let options = invocation.admission.options();
        let mut rooms = vec![];
        for page in 1..=5 {
            let packets = self.gem_query(30700, json!({"page_id":page})).await?;
            let v = domain::native(
                &self.codec,
                packets
                    .iter()
                    .find(|p| p.command == 30700)
                    .ok_or(Cause::ScopeChanged)?,
            )
            .map_err(|_| Cause::ScopeChanged)?;
            if v["page_id"] != page {
                return Err(Cause::ScopeChanged);
            }
            let mut seen = std::collections::BTreeSet::new();
            for row in domain::list(v, "hole_List").map_err(|_| Cause::ScopeChanged)? {
                let mut row = row.clone();
                row["page_id"] = json!(page);
                domain::location(&row, false).map_err(|_| Cause::ScopeChanged)?;
                if !seen.insert(domain::n(&row, "hole_id").map_err(|_| Cause::ScopeChanged)?) {
                    return Err(Cause::ScopeChanged);
                }
                rooms.push(row);
            }
        }
        let auto_policy = options.auto_occupy.as_ref().map(|auto| auto.policy(&before.role))
            .transpose().map_err(|_| Cause::ScopeChanged)?;
        let mut taken = std::collections::BTreeSet::new();
        if let Some(policy) = &auto_policy {
            if let Some(folder) = invocation.admission.source_folder() {
                taken = crate::settings::gemrealm_legacy::auto_claims(folder, &invocation.admission.role().server_id, before.now)
                    .map_err(|_| Cause::ScopeChanged)?;
            }
            rooms = policy.inspect(&before.state, &rooms, &taken)
                .map_err(|_| Cause::ScopeChanged)?.into_iter().cloned().collect();
        } else if let Some(care)=options.care.as_ref().filter(|c|c["allow_players"]!=true&&!options.assassinate){
            let tiers=domain::list(care,"tiers").map_err(|_|Cause::ScopeChanged)?;
            rooms.retain(|r|r["left_time"]==0&&domain::targets::tier(r).is_ok_and(|level|tiers.contains(&json!(level))));
            rooms.sort_by_key(|r|(tiers.iter().position(|v|v==&json!(domain::targets::tier(r).unwrap_or(0))).unwrap_or(99),domain::n(r,"page_id").unwrap_or(0),domain::n(r,"hole_id").unwrap_or(0)));
        }
        let mut count = 0;
        let mut candidates = vec![];
        for row in rooms {
            let loc = domain::location(&row, false).map_err(|_| Cause::ScopeChanged)?;
            if domain::owned(&before.state).map_err(|_| Cause::ScopeChanged)? == loc {
                continue;
            }
            let tier = domain::targets::tier(&row).map_err(|_| Cause::ScopeChanged)?;
            if !options.assassinate && !options.tiers.is_empty() && !options.tiers.contains(&tier) {
                continue;
            }
            if !options.target_name.is_empty()
                && !domain::targets::name_matches(
                    row["name"].as_str().ok_or(Cause::ScopeChanged)?,
                    &options.target_name,
                    options.exact,
                )
            {
                continue;
            }
            let action = options.max > 0 && (options.occupy || options.rob);
            let display = options.list_players
                && domain::n(&row, "left_time").map_err(|_| Cause::ScopeChanged)? > 0
                || options.detail;
            if !options.dry && !action && !display {
                continue;
            }
            if count >= options.scan {
                break;
            }
            if count % 6 == 0 {
                self.gem_query(1199, json!({})).await?;
            }
            let packets = self
                .gem_query(30706, json!({"page_id":loc.0,"hole_id":loc.1}))
                .await?;
            let t = domain::native(
                &self.codec,
                packets
                    .iter()
                    .find(|p| p.command == 30706)
                    .ok_or(Cause::ScopeChanged)?,
            )
            .map_err(|_| Cause::ScopeChanged)?
            .clone();
            domain::target(&t).map_err(|_| Cause::ScopeChanged)?;
            count += 1;
            if t["name"] != row["name"] {
                if options.auto_occupy.is_some() {
                    continue;
                }
                return Err(Cause::ScopeChanged);
            }
            if let Some(policy) = &auto_policy {
                if !policy.eligible(&before.state, &t, &taken).map_err(|_| Cause::ScopeChanged)?
                    || domain::location(&t, false).map_err(|_| Cause::ScopeChanged)? != loc
                {
                    continue;
                }
            }
            if domain::targets::allowed(
                options,
                domain::n(&before.role, "power").map_err(|_| Cause::ScopeChanged)?,
                &t,
                losses,
            )
            .map_err(|_| Cause::ScopeChanged)?
                && invocation
                    .admission
                    .allowed(&t)
                    .map_err(|_| Cause::ScopeChanged)?
            {
                candidates.push(t);
                if options.auto_occupy.is_some() || options
                    .care
                    .as_ref()
                    .is_some_and(|c| c["allow_players"] != true)
                    && !options.assassinate
                    && candidates.last().is_some_and(|t| t["rid"] == 0)
                {
                    break;
                }
            }
        }
        domain::targets::ordered(options, &candidates).map_err(|_| Cause::ScopeChanged)
    }
    async fn gem_battle(&mut self) -> Result<(), Cause> {
        loop {
            self.gem_check(false, true, false)?;
            let state = self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?;
            let battle = state.battle.as_mut().ok_or(Cause::ScopeChanged)?;
            if battle.settlement.is_some() {
                return Ok(());
            }
            if let Some((command, values, token)) = battle.controls.pop_front() {
                let body = self
                    .codec
                    .encode(command, &values)
                    .map_err(|_| Cause::InvalidPacket)?;
                let end = (Instant::now() + Duration::from_secs(6)).min(battle.end);
                state.control = Some((command, body.clone(), token));
                tokio::time::timeout_at(end, self.send(command, &body))
                    .await
                    .map_err(|_| Cause::Timeout)?
                    .map_err(|e| e.cause)?;
                self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?.control = None;
                continue;
            }
            let idle = battle.progress + Duration::from_secs(20);
            let end = battle.end;
            let invocation = state.invocation.clone();
            if Instant::now() >= idle {
                let round = battle.begin_probe().map_err(|_| Cause::Timeout)?;
                let floor = self.sequence;
                self.gem_query(
                    20060,
                    json!({"combat_type":invocation.admission.options().task.combat()}),
                )
                .await?;
                let state = self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?;
                let packets = state
                    .frames
                    .iter()
                    .filter(|p| p.sequence > floor)
                    .cloned()
                    .collect::<Vec<_>>();
                state
                    .battle
                    .as_mut()
                    .ok_or(Cause::ScopeChanged)?
                    .resume_probe(&self.codec, &packets, round, Instant::now())
                    .map_err(|_| Cause::ScopeChanged)?;
                continue;
            }
            let counter = self.stonedun_reads.input_counter();
            let stop = self.stop.clone();
            tokio::select! {biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(idle.min(end))=>{},packet=self.read_actor_observed_packet(&counter)=>{self.remember(packet.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
    }
    async fn gem_owned(
        &mut self,
        invocation: &Arc<Invocation>,
        report: &mut Report,
    ) -> Result<(), Cause> {
        let role = invocation.admission.role();
        let options = invocation.admission.options();
        let task = domain::Task::Gem;
        let identity = invocation
            .admission
            .identity()
            .map_err(|_| Cause::ScopeChanged)?;
        let journal = Journal::for_role(
            invocation.journal.path(),
            &identity,
            role.rid,
            &role.server_id,
        )
        .map_err(|_| Cause::ScopeChanged)?;
        if options.writes()
            && journal
                .gemrealm_pending()
                .map_err(|_| Cause::ScopeChanged)?
        {
            report.pending = true;
            return Ok(());
        }
        let (initial, _, _) = self.gem_snapshot(false, None).await?;
        report.last = Some(serde_json::to_value(&initial).map_err(|_| Cause::InvalidPacket)?);
        if let Some(auto) = &options.auto_occupy {
            let vip = auto.vip(&initial.role).map_err(|_| Cause::ScopeChanged)?;
            let held = domain::owned(&initial.state).map_err(|_| Cause::ScopeChanged)?;
            report.facts.push(json!({"vip":vip,"existingPage":held.0,"existingHole":held.1}));
            if held != (0, 0) {
                report.reason = Some(format!("VIP {vip}，保留已有占领（房间 {}，坑位 {}）", held.0, held.1));
                report.satisfied = true;
                report.idle = true;
                report.preview = options.dry;
                if options.writes() {
                    Self::gem_project_auto_claim(invocation, &initial, report);
                }
                return Ok(());
            }
        }
        if options.care.is_some()
            && !options.assassinate
            && domain::owned(&initial.state).map_err(|_| Cause::ScopeChanged)? != (0, 0)
        {
            report.satisfied = true;
            report.idle = true;
            return Ok(());
        }
        if domain::n(&initial.state, "end_time").map_err(|_| Cause::ScopeChanged)? <= initial.now {
            report.closed = true;
            report.satisfied = true;
            return Ok(());
        }
        let day = invocation
            .admission
            .day()
            .map_err(|_| Cause::ScopeChanged)?;
        let mut losses = journal
            .gemrealm_losses(day)
            .map_err(|_| Cause::ScopeChanged)?;
        if let Some(legacy) = &invocation.legacy {
            losses.extend(legacy.losses(day).map_err(|_| Cause::ScopeChanged)?);
        }
        let targets = self.gem_scan(&initial, &losses).await?;
        report
            .facts
            .push(json!({"fiveRoomsRead":true,"candidates":targets,"scanLimit":options.scan}));
        if let Some(auto) = &options.auto_occupy {
            let vip = auto.vip(&initial.role).map_err(|_| Cause::ScopeChanged)?;
            if let Some(target) = targets.first() {
                let (page, hole) = domain::location(target, false).map_err(|_| Cause::ScopeChanged)?;
                if options.dry {
                    report.reason = Some(format!("VIP {vip}，可选房间 {page}，坑位 {hole}，未执行"));
                }
            } else {
                report.satisfied = true;
                report.idle = true;
                report.reason = Some(format!("VIP {vip}，没有可确认的空闲守卫坑"));
            }
        }
        if options.dry {
            report.preview = true;
            return Ok(());
        }
        if !options.writes() {
            report.satisfied = true;
            report.idle = true;
            return Ok(());
        }
        if options.assassinate && targets.is_empty() {
            report.satisfied = true;
            report.idle = true;
            report.reason = Some("未确认符合条件的指定目标，未购买、退坑或改打其他目标".into());
            return Ok(());
        }
        let mut previous = None;
        for target in targets {
            if report.fights + report.resumed >= options.max
                || report.robs >= options.max_robs
                    && domain::owned(&initial.state).map_err(|_| Cause::ScopeChanged)? != (0, 0)
            {
                break;
            }
            for _ in 0..8 {
                let (before, packets, reads) = self.gem_snapshot(true, Some(&target)).await?;
                if let Some(old) = &previous {
                    let old: &domain::Snapshot = old;
                    if old.state != before.state
                        || old.resources != before.resources
                        || old.form != before.form
                    {
                        return Err(Cause::ScopeChanged);
                    }
                }
                if let Some(t) = &before.target {
                    if ["rid", "name", "occupy_begin_time"]
                        .iter()
                        .any(|k| t[*k] != target[*k])
                    {
                        return Err(Cause::ScopeChanged);
                    }
                    if let Some(auto) = &options.auto_occupy {
                        if auto.vip(&before.role).map_err(|_| Cause::ScopeChanged)?
                            != auto.vip(&initial.role).map_err(|_| Cause::ScopeChanged)?
                            || (domain::owned(&before.state).map_err(|_| Cause::ScopeChanged)? == (0, 0)
                                && !auto.policy(&before.role).and_then(|policy|
                                    policy.eligible(&before.state, t, &std::collections::BTreeSet::new()))
                                    .map_err(|_| Cause::ScopeChanged)?)
                        {
                            return Err(Cause::ScopeChanged);
                        }
                    }
                    if !domain::targets::allowed(
                        options,
                        domain::n(&before.role, "power").map_err(|_| Cause::ScopeChanged)?,
                        t,
                        &losses,
                    )
                    .map_err(|_| Cause::ScopeChanged)?
                        || !invocation
                            .admission
                            .allowed(t)
                            .map_err(|_| Cause::ScopeChanged)?
                    {
                        return Err(Cause::ScopeChanged);
                    }
                }
                let plan = if before.busy.as_ref().is_some_and(|v| v["type"] == 1) {
                    if options.auto_occupy.is_some() {
                        report.reason = Some("已有战斗未结算，未再次挑战".into());
                        report.idle = true;
                        report.satisfied = true;
                        return Ok(());
                    }
                    let read = reads
                        .iter()
                        .rev()
                        .find(|r| r.command == 20060)
                        .ok_or(Cause::ScopeChanged)?;
                    let frames = packets
                        .iter()
                        .filter(|p| {
                            p.command == 20013
                                && read.floor < p.sequence
                                && p.sequence <= read.through
                        })
                        .collect::<Vec<_>>();
                    if frames.len() != 1 {
                        return Err(Cause::ScopeChanged);
                    }
                    let target = before
                        .resume_target(
                            domain::native(&self.codec, frames[0])
                                .map_err(|_| Cause::ScopeChanged)?,
                        )
                        .map_err(|_| Cause::ScopeChanged)?;
                    Some(domain::Plan::Resume {
                        status_floor: read.floor,
                        resume_sequence: frames[0].sequence,
                        target,
                        rob_type: if domain::owned(&before.state)
                            .map_err(|_| Cause::ScopeChanged)?
                            == (0, 0)
                            && options.occupy
                        {
                            2
                        } else {
                            1
                        },
                    })
                } else {
                    before.select(options).map_err(|_| Cause::ScopeChanged)?
                };
                let Some(plan) = plan else {
                    if let Some(auto) = &options.auto_occupy {
                        let vip = auto.vip(&before.role).map_err(|_| Cause::ScopeChanged)?;
                        let held = domain::owned(&before.state).map_err(|_| Cause::ScopeChanged)?;
                        report.reason = Some(if held != (0, 0) {
                            format!("VIP {vip}，保留已有占领（房间 {}，坑位 {}）", held.0, held.1)
                        } else {
                            format!("VIP {vip}，未满足占领或购次条件")
                        });
                    }
                    if options.assassinate && domain::owned(&before.state).map_err(|_| Cause::ScopeChanged)? != (0, 0)
                        && before.target.as_ref().and_then(|target| target["left_time"].as_u64())
                            .is_some_and(|seconds| seconds as f64 >= options.cutoff * 3600.0)
                    {
                        report.reason = Some("目标剩余时间未低于阈值，保留现有占领".into());
                    }
                    report.satisfied = true;
                    report.idle = report.fights + report.resumed == 0;
                    return Ok(());
                };
                if matches!(plan, domain::Plan::Buy) && report.bought >= options.max_buy {
                    return Ok(());
                }
                let policy = if plan.cost() > 0 {
                    Some(
                        invocation
                            .admission
                            .policy()
                            .map_err(|_| Cause::ScopeChanged)?,
                    )
                } else {
                    None
                };
                let owner = Owner(Arc::new(Attempt {
                    invocation: invocation.clone(),
                    id: uuid::Uuid::new_v4(),
                    before,
                    plan,
                    policy,
                    packets,
                    reads,
                    selected: Instant::now(),
                    wire: AtomicU8::new(0),
                    ever: AtomicBool::new(false),
                }));
                gem_observed!("prepare-journal", invocation.admission.prepare_journal(&invocation.journal))
                    .map_err(|_| Cause::ScopeChanged)?;
                let permit = Arc::new(Mutex::new(
                    gem_observed!("reserve", journal.reserve_gemrealm(&owner))
                        .map_err(|_| Cause::ScopeChanged)?,
                ));
                {
                    let state = self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?;
                    state.owner = Some(owner.clone());
                    state.permit = Some(permit.clone());
                }
                let ack = if let domain::Plan::Resume {
                    resume_sequence, ..
                } = owner.plan()
                {
                    let p = owner
                        .packets()
                        .iter()
                        .find(|p| p.sequence == *resume_sequence)
                        .ok_or(Cause::ScopeChanged)?;
                    self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?.battle = Some(
                        domain::battle::Battle::resumed(
                            owner.plan(),
                            role,
                            task,
                            p,
                            Instant::now(),
                            options.wait,
                        )
                        .map_err(|_| Cause::ScopeChanged)?,
                    );
                    None
                } else {
                    let command = owner.plan().command(task);
                    let packets = gem_observed!("action", self
                        .gem_query(
                            command,
                            owner
                                .plan()
                                .values(task, owner.before())
                                .map_err(|_| Cause::InvalidPacket)?,
                        )
                        .await)?;
                    let p = packets
                        .iter()
                        .find(|p| p.command == command)
                        .ok_or(Cause::ScopeChanged)?
                        .clone();
                    if domain::n(
                        domain::native(&self.codec, &p).map_err(|_| Cause::InvalidPacket)?,
                        "code",
                    )
                    .map_err(|_| Cause::InvalidPacket)?
                        != 1
                    {
                        return Err(Cause::ScopeChanged);
                    }
                    Some(p)
                };
                if owner.plan().battle() {
                    gem_observed!("battle", self.gem_battle().await)?;
                }
                self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?.battle = None;
                let (after, after_packets, after_reads) =
                    self.gem_snapshot(false, Some(&target)).await?;
                let state = self.gemrealm.as_ref().ok_or(Cause::ScopeChanged)?;
                let history = state
                    .frames
                    .iter()
                    .filter(|p| owner.before().cursor < p.sequence && p.sequence <= after.cursor)
                    .cloned()
                    .collect::<Vec<_>>();
                let facts = gem_observed!("settlement", domain::battle::settled(
                    &self.codec,
                    owner.before(),
                    &after,
                    owner.plan(),
                    ack.as_ref(),
                    &history,
                    &after_reads,
                ))
                .map_err(|_| Cause::ScopeChanged)?;
                let controls = state.controls.clone();
                gem_observed!("complete", permit
                    .lock()
                    .map_err(|_| Cause::ScopeChanged)?
                    .complete(
                        &history,
                        &after_packets,
                        &after_reads,
                        &[],
                        &controls,
                        facts.clone(),
                    ))
                    .map_err(|_| Cause::ScopeChanged)?;
                match owner.plan() {
                    domain::Plan::Buy => report.bought += 1,
                    domain::Plan::Abandon { .. } => report.abandoned += 1,
                    domain::Plan::Formation { .. } => report.formations += 1,
                    domain::Plan::Challenge { rob_type, .. } => {
                        report.fights += 1;
                        if *rob_type == 1 {
                            report.robs += 1;
                        }
                    }
                    domain::Plan::Resume { .. } => report.resumed += 1,
                }
                if owner.plan().battle() {
                    if facts["result"] == 1 {
                        report.wins += 1;
                    } else {
                        report.losses += 1;
                        losses.insert((
                            domain::n(&target, "rid").map_err(|_| Cause::ScopeChanged)?,
                            domain::n(&target, "page_id").map_err(|_| Cause::ScopeChanged)?,
                            domain::n(&target, "hole_id").map_err(|_| Cause::ScopeChanged)?,
                        ));
                    }
                }
                report.facts.push(facts);
                report.last = Some(serde_json::to_value(&after).map_err(|_| Cause::InvalidPacket)?);
                previous = Some(after);
                let battle = owner.plan().battle();
                let state = self.gemrealm.as_mut().ok_or(Cause::ScopeChanged)?;
                state.owner = None;
                state.permit = None;
                state.controls.clear();
                if battle {
                    if report.losses > 0 {
                        report.reason = Some("本次未获胜，已确认消耗和失败，未重复目标".into());
                        report.satisfied = true;
                        return Ok(());
                    }
                    if matches!(
                        owner.plan(),
                        domain::Plan::Challenge { rob_type: 2, .. }
                            | domain::Plan::Resume { rob_type: 2, .. }
                    ) {
                        report.occupied += 1;
                        report.satisfied = true;
                        if let Some(auto) = &options.auto_occupy {
                            let vip = auto.vip(&initial.role).map_err(|_| Cause::ScopeChanged)?;
                            let (page, hole) = domain::location(&target, false).map_err(|_| Cause::ScopeChanged)?;
                            report.reason = Some(format!("VIP {vip}，已占领房间 {page}，坑位 {hole}"));
                            if let Some(after) = previous.as_ref() {
                                Self::gem_project_auto_claim(invocation, after, report);
                            }
                        }
                        return Ok(());
                    }
                    previous = None;
                    break;
                }
            }
        }
        report.satisfied = true;
        report.idle = report.fights + report.resumed == 0;
        Ok(())
    }
    pub(in crate::transport) async fn gemrealm_message(&mut self, input: Input) -> bool {
        let Input {
            admission,
            cancel,
            live,
            reply,
        } = input;
        let initialized = (|| {
            self.combined_socket_owner_exclusive(0)
                .map_err(|e| e.cause)?;
            if self.gemrealm.is_some()
                || self.crossarena.is_some()
                || self.interstellar.is_some()
                || self.crossladder.is_some()
                || self.labyrinth.is_some()
                || self.trial_training.is_some()
                || self.shop_purchase.is_some()
                || self.stargod_draw.is_some()
                || self.arena_team.is_some()
                || self.gemrealm.is_some()
                || self.pass_native_active()
                || self.stonedun_battle.is_active()
                || self.stargod_send.is_some()
                || self.arena235.is_some()
                || self.guildboss.is_some()
                || self.guildbox.is_some()
                || self.usegift.is_some()
                || self.helper.is_some()
                || self.story_sweep.is_some()
                || self.heaven.is_some()
                || self.element.is_some()
                || self.pyramid.is_some()
                || self.bossrealm.is_some()
                || self.endless2.is_some()
                || self.festivalclaim_send.is_some()
                || self.ordinary_free_send.is_some()
                || self.blackshop.is_some()
                || self.guildsecret.is_some()
                || self.recruit_action.is_some()
                || self.recruit_cleanup.is_some()
            {
                return Err(Cause::ScopeChanged);
            }
            admission.current().map_err(|_| Cause::ScopeChanged)?;
            let journal = DeferredJournalCustody::capture(&admission.journal_path())
                .map_err(|_| Cause::ScopeChanged)?;
            let legacy = if admission.options().writes() {
                Some(
                    crate::settings::gemrealm_legacy::Legacy::capture(
                        admission.source_folder().ok_or(Cause::ScopeChanged)?,
                        admission.role(),
                    )
                    .map_err(|_| Cause::ScopeChanged)?,
                )
            } else {
                None
            };
            Ok(Arc::new(Invocation {
                admission,
                cancel,
                live,
                run: uuid::Uuid::new_v4(),
                journal,
                legacy,
            }))
        })();
        let invocation = match initialized {
            Ok(v) => v,
            Err(e) => {
                let _ = reply.send(Err(Error::before(e)));
                return false;
            }
        };
        self.gemrealm = Some(State {
            invocation: invocation.clone(),
            cursor: self.sequence,
            frames: vec![],
            bytes: 0,
            reads: vec![],
            query: None,
            owner: None,
            permit: None,
            failure: None,
            battle: None,
            control: None,
            controls: vec![],
        });
        let mut report = Report::default();
        let result = gem_observed!(
            "owned-result",
            Box::pin(self.gem_owned(&invocation, &mut report)).await
        );
        if let Err(cause) = result {
            report.stopped = Some(cause.to_string());
            if let Some(state) = &self.gemrealm {
                if let (Some(owner), Some(permit)) = (&state.owner, &state.permit) {
                    let original = permit
                        .lock()
                        .map_err(|_| Cause::ScopeChanged)
                        .and_then(|p| p.confirmed_original().map_err(|_| Cause::ScopeChanged));
                    if let Ok(Some(facts)) = original {
                        match owner.plan() {
                            domain::Plan::Buy => report.bought += 1,
                            domain::Plan::Abandon { .. } => report.abandoned += 1,
                            domain::Plan::Formation { .. } => report.formations += 1,
                            domain::Plan::Challenge { .. } => report.fights += 1,
                            domain::Plan::Resume { .. } => report.resumed += 1,
                        }
                        report.facts.push(facts);
                    } else if !owner.0.ever.load(Ordering::SeqCst)
                        && owner.0.wire.load(Ordering::SeqCst) < 2
                    {
                        if permit.lock().map_or(true, |mut p| p.not_sent().is_err()) {
                            report.pending = true;
                        }
                    } else {
                        report.pending = true;
                    }
                }
            }
        }
        let fatal = result.is_err() || !self.buffer.is_empty();
        self.gemrealm = None;
        let _ = reply.send(Ok(report));
        fatal
    }
}
