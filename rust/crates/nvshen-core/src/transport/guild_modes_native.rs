//! One sealed original guild_modes invocation on the existing Actor/socket.
use super::*;
use crate::{
    economic::{guild_modes::GuildModesPermit, Journal},
    guild_modes as domain,
    login::service::guild_modes::GuildModesAdmission,
    settings::recruit::DeferredJournalCustody,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicU8},
    Arc, Mutex,
};

#[cfg(all(test, windows))]
type GuildModesHook = (&'static str, Box<dyn FnOnce(CancellationToken)>);
#[cfg(all(test, windows))]
thread_local! {static HOOK:std::cell::RefCell<Option<GuildModesHook>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test, windows))]
pub(crate) fn set_test_hook(point: &'static str, hook: Box<dyn FnOnce(CancellationToken)>) {
    HOOK.with(|slot| *slot.borrow_mut() = Some((point, hook)));
}
#[cfg(all(test, windows))]
pub(crate) fn test_point(point: &'static str, owner: &GuildModesOwner) {
    let hook = HOOK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(target, _)| *target == point) {
            slot.take()
        } else {
            None
        }
    });
    let original = OWNER_HOOK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(target, _)| *target == point) {
            slot.take()
        } else {
            None
        }
    });
    if let Some((_, hook)) = original {
        hook(owner);
    }
    if let Some((_, hook)) = hook {
        hook(owner.admission().cancel().clone());
    }
}

// Original Result observation only; success objects and guards are never printed.
macro_rules! guild_modes_observed {
    ($point:literal,$rid:expr,$result:expr) => {{
        let result = $result;
        #[cfg(all(test, windows))]
        if let Err(error) = &result {
            eprintln!(
                "[guild_modes-first-refusal] point={} rid={:?} error={:?}",
                $point, $rid, error
            );
        }
        result
    }};
}
struct Invocation {
    admission: GuildModesAdmission,
    cancel: CancellationToken,
    live: Arc<AtomicBool>,
    run: uuid::Uuid,
    journal: DeferredJournalCustody,
}
impl Invocation {
    fn original(&self) -> Result<(), String> {
        guild_modes_observed!(
            "invocation-admission-original",
            self.admission.role().rid,
            self.admission.original()
        )?;
        guild_modes_observed!(
            "invocation-journal-original",
            self.admission.role().rid,
            self.journal.original()
        )?;

        Ok(())
    }
    fn current(&self) -> Result<(), String> {
        self.original()?;
        if self.cancel.is_cancelled() || !self.live.load(Ordering::SeqCst) {
            return guild_modes_observed!(
                "invocation-caller-ended",
                self.admission.role().rid,
                Err("Original guild_modes caller ended".into())
            );
        }
        guild_modes_observed!(
            "invocation-admission-current",
            self.admission.role().rid,
            self.admission.current()
        )?;
        guild_modes_observed!(
            "invocation-journal-current",
            self.admission.role().rid,
            self.journal.current()
        )?;

        Ok(())
    }
}
struct OriginalUse {
    invocation: Arc<Invocation>,
    attempt: uuid::Uuid,
    snapshot: domain::Snapshot,
    plan: domain::Plan,
    policy: Option<crate::spending::Policy>,
    weekly: Value,
    packets: Vec<Packet>,
    reads: Vec<domain::Read>,
    collected: Instant,
    selected: Instant,
    wire: AtomicU8,
}
#[derive(Clone)]
pub(crate) struct GuildModesOwner(Arc<OriginalUse>);
impl GuildModesOwner {
    pub(crate) fn original(&self) -> Result<(), String> {
        self.0.invocation.original()
    }
    pub(crate) fn current(&self) -> Result<(), String> {
        self.0.invocation.current()
    }
    pub(crate) fn never_entered(&self) -> Result<(), String> {
        self.original()?;
        if self.0.wire.load(Ordering::SeqCst) > 1 {
            return Err("GuildModes wire may already have entered".into());
        }
        Ok(())
    }
    pub(crate) fn attempt(&self) -> uuid::Uuid {
        self.0.attempt
    }
    pub(crate) fn run(&self) -> uuid::Uuid {
        self.0.invocation.run
    }
    pub(crate) fn admission(&self) -> &GuildModesAdmission {
        &self.0.invocation.admission
    }
    pub(crate) fn snapshot(&self) -> &domain::Snapshot {
        &self.0.snapshot
    }
    pub(crate) fn plan(&self) -> &domain::Plan {
        &self.0.plan
    }
    pub(crate) fn policy(&self) -> Option<&crate::spending::Policy> {
        self.0.policy.as_ref()
    }
    pub(crate) fn policy_current_in(
        &self,
        db: &rusqlite::Connection,
    ) -> Result<(), crate::economic::Error> {
        use crate::economic::Error as EconomicError;
        self.current().map_err(|_| EconomicError::Proof)?;
        if self.plan().total == 0 {
            return Ok(());
        }
        let original = self.0.policy.as_ref().ok_or(EconomicError::Proof)?;
        let current = self
            .admission()
            .policy()
            .map_err(|_| EconomicError::Proof)?;
        if serde_json::to_value(original).ok() != serde_json::to_value(&current).ok() {
            return Err(EconomicError::Changed);
        }
        let identity = self
            .admission()
            .identity()
            .map_err(|_| EconomicError::Proof)?;
        let day = self.admission().day().map_err(|_| EconomicError::Proof)?;
        let(total,merchant):(u64,u64)=db.query_row("SELECT COALESCE(SUM(spent),0),COALESCE(SUM(CASE WHEN category='guildboss' THEN spent ELSE 0 END),0) FROM entries WHERE identity=? AND day=? AND state IN ('confirmed','accounted')",
            rusqlite::params![identity,day],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|_|EconomicError::Storage)?;
        if total
            .checked_add(u64::from(self.plan().total))
            .is_none_or(|sum| sum > current.day_limit)
            || merchant
                .checked_add(u64::from(self.plan().total))
                .is_none_or(|sum| sum > current.categories.get("guildboss").copied().unwrap_or(0))
        {
            return Err(EconomicError::Changed);
        }
        self.current().map_err(|_| EconomicError::Proof)
    }
    pub(crate) fn packets(&self) -> &[Packet] {
        &self.0.packets
    }
    pub(crate) fn reads(&self) -> &[domain::Read] {
        &self.0.reads
    }
    pub(crate) fn weekly_evidence(&self) -> Result<Value, String> {
        self.original()?;
        Ok(self.0.weekly.clone())
    }
    pub(crate) fn path(&self) -> &std::path::Path {
        self.0.invocation.journal.path()
    }
    pub(crate) fn journal_current(&self) -> Result<(), String> {
        self.original()?;
        self.0.invocation.journal.current()
    }
}
struct Query {
    command: u16,
    body: Vec<u8>,
    floor: u64,
    began: Instant,
    replies: Vec<Packet>,
    written: bool,
    wire: Option<Vec<u8>>,
    last_received: Option<(u64, Instant)>,
}
pub(in crate::transport) struct GuildModesState {
    invocation: Arc<Invocation>,
    cursor: u64,
    frames: Vec<Packet>,
    bytes: usize,
    failure: Option<Cause>,
    query: Option<Query>,
    reads: Vec<domain::Read>,
    owner: Option<GuildModesOwner>,
    permit: Option<Arc<Mutex<GuildModesPermit>>>,
    battle: Option<domain::battle::Battle>,
    control: Option<(u16, Vec<u8>, u64)>,
    controls: Vec<domain::Control>,
}
impl GuildModesState {
    pub(in crate::transport) fn remember(
        &mut self,
        codec: &Codec,
        packet: &Packet,
        received_at: Instant,
    ) {
        let result = (|| {
            guild_modes_observed!(
                "remember-original",
                self.invocation.admission.role().rid,
                self.invocation.original()
            )
            .map_err(|_| Cause::ScopeChanged)?;
            if self.cursor.checked_add(1) != Some(packet.sequence) || self.frames.len() >= 8192 {
                return Err(Cause::ScopeChanged);
            }
            self.cursor = packet.sequence;
            self.bytes = self
                .bytes
                .checked_add(packet.body.len() + 6)
                .filter(|n| *n <= 32 * 1024 * 1024)
                .ok_or(Cause::ScopeChanged)?;
            guild_modes_observed!(
                "remember-complete-packet",
                self.invocation.admission.role().rid,
                crate::economic_resources::complete_native_packet(codec, packet)
            )
            .map_err(|_| Cause::InvalidPacket)?;
            self.frames.push(packet.clone());
            if let Some(query) = self
                .query
                .as_mut()
                .filter(|query| query.written && packet.sequence > query.floor)
            {
                query.last_received = Some((packet.sequence, received_at));
            }
            if matches!(packet.command, 10310 | 10102) {
                return Err(Cause::ScopeChanged);
            }
            let related = match packet.command {
                21309
                    if self
                        .owner
                        .as_ref()
                        .is_some_and(|o| o.plan().command() == 21317) =>
                {
                    Some(21317)
                }
                10301 | 10302 => Some(10300),
                10504 => Some(10500),
                10505 => Some(10501),
                c if domain::PAGES.contains(&c)
                    || domain::MUTATIONS.contains(&c)
                    || matches!(c, 1199 | 10500..=10503) =>
                {
                    Some(c)
                }
                _ => None,
            };
            if let Some(command) = related {
                let query = self.query.as_mut().ok_or(Cause::ScopeChanged)?;
                if query.command == command && query.written && packet.sequence > query.floor {
                    if !matches!(packet.command, 10504 | 10505 | 21317 | 21309 | 11025)
                        && query
                            .replies
                            .iter()
                            .any(|old| old.command == packet.command)
                        || matches!(packet.command, 10504 | 10505)
                            && !query.replies.iter().any(|old| {
                                old.command
                                    == if packet.command == 10504 {
                                        10500
                                    } else {
                                        10501
                                    }
                            })
                    {
                        return Err(Cause::ScopeChanged);
                    }
                    query.replies.push(packet.clone());
                } else if !matches!(query.command, 21312 | 21317 | 21308 | 24202 | 24221)
                    || domain::MUTATIONS.contains(&command)
                {
                    return Err(Cause::ScopeChanged);
                }
            }
            if self
                .owner
                .as_ref()
                .is_some_and(|owner| domain::ack_matches(owner.plan(), packet.command))
            {
                let owner = self.owner.as_ref().ok_or(Cause::ScopeChanged)?;
                if owner.0.wire.load(Ordering::SeqCst) != 2 {
                    return Err(Cause::ScopeChanged);
                }
                let observed = self
                    .frames
                    .iter()
                    .filter(|p| {
                        p.sequence > owner.snapshot().cursor
                            && domain::ack_matches(owner.plan(), p.command)
                    })
                    .count();
                if observed == 1 {
                    self.permit
                        .as_ref()
                        .ok_or(Cause::ScopeChanged)?
                        .try_lock()
                        .map_err(|_| Cause::ScopeChanged)?
                        .ack(packet)
                        .map_err(|_| Cause::ScopeChanged)?;
                } else if owner.plan().command() != 21317
                    || observed > 2 * owner.plan().quote.frames as usize
                {
                    return Err(Cause::ScopeChanged);
                }
                if matches!(packet.command, 24202 | 21308)
                    && packet.data.as_ref().is_some_and(|v| v["code"] == 1)
                {
                    self.battle = Some(
                        domain::battle::Battle::accepted(
                            owner.admission().role(),
                            owner.plan(),
                            packet.sequence,
                            received_at,
                            if packet.command == 24202 {
                                owner.admission().options().wait
                            } else {
                                180
                            },
                        )
                        .map_err(|_| Cause::ScopeChanged)?,
                    );
                }
            } else if let Some(battle) = &mut self.battle {
                battle
                    .observe(codec, packet, received_at)
                    .map_err(|_| Cause::ScopeChanged)?;
            }
            Ok(())
        })();
        if let Err(cause) = guild_modes_observed!(
            "remember-stored-first",
            self.invocation.admission.role().rid,
            result
        ) {
            self.failure.get_or_insert(cause);
        }
    }
}
pub(in crate::transport) struct GuildModesMessage {
    admission: GuildModesAdmission,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<GuildModesReport, Error>>,
    live: Arc<AtomicBool>,
}
impl GuildModesMessage {
    pub(in crate::transport) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
#[derive(Default)]
pub(crate) struct GuildModesReport {
    pub(crate) used: u32,
    pub(crate) progress: Option<domain::Progress>,
    pub(crate) planned: Vec<Value>,
    pub(crate) pending: bool,
    pub(crate) stopped: Option<String>,
    pub(crate) last: Option<Value>,
    pub(crate) facts: Vec<Value>,
    pub(crate) failed: Vec<String>,
    pub(crate) preview: bool,
    pub(crate) disabled: bool,
}

impl Session {
    pub(crate) async fn run_guild_modes(
        &self,
        admission: GuildModesAdmission,
        cancel: &CancellationToken,
    ) -> Result<GuildModesReport, Error> {
        guild_modes_observed!(
            "session-admission-current",
            admission.role().rid,
            admission.current()
        )
        .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled() || self.scope_nonce() != admission.nonce() || !self.is_connected()
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let live = Arc::new(AtomicBool::new(true));
        let _caller = CallerLife(live.clone());
        let (reply, received) = oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::GuildModes(Box::new(GuildModesMessage {admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        received
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}
impl Actor {
    fn guild_modes_check(
        &mut self,
        control: bool,
        refresh: bool,
        drain: bool,
    ) -> Result<(), Cause> {
        let state = self.guild_modes.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause) = state.failure {
            return guild_modes_observed!(
                "check-stored-failure",
                state.invocation.admission.role().rid,
                Err(cause)
            );
        }
        let invocation = state.invocation.clone();
        if invocation.cancel.is_cancelled()
            || invocation.admission.cancel().is_cancelled()
            || !invocation.live.load(Ordering::SeqCst)
            || self.stop.is_cancelled()
        {
            return Err(Cause::Cancelled);
        }
        guild_modes_observed!(
            "check-invocation-current",
            invocation.admission.role().rid,
            invocation.current()
        )
        .map_err(|_| Cause::ScopeChanged)?;
        if drain {
            guild_modes_observed!(
                "check-drain",
                invocation.admission.role().rid,
                self.drain_recruit_input().map_err(|e| e.cause)
            )?;
        }
        let state = self.guild_modes.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor != self.sequence || drain && !self.buffer.is_empty() {
            return guild_modes_observed!(
                "check-cursor-buffer",
                invocation.admission.role().rid,
                Err(Cause::ScopeChanged)
            );
        }
        if let Some(cause) = state.failure {
            return guild_modes_observed!(
                "check-stored-failure",
                state.invocation.admission.role().rid,
                Err(cause)
            );
        }
        guild_modes_observed!(
            "check-actor",
            invocation.admission.role().rid,
            invocation.admission.clock_after_current(
                &self.codec,
                self.session_nonce,
                self.latest_role.as_ref(),
                self.native_clock.as_ref(),
                self.activity_epoch.load(Ordering::SeqCst),
                control,
                refresh
            )
        ).map_err(|cause|{#[cfg(test)]eprintln!("[guild-modes-clock-actor-context] control={control} refresh={refresh} drain={drain} cursor={} native_age={:?} query={:?} owner={:?}",self.sequence,self.native_clock.as_ref().map(|c|c.original_sampled_at().elapsed()),self.guild_modes.as_ref().and_then(|s|s.query.as_ref()).map(|q|(q.command,q.floor,q.began.elapsed(),q.written)),self.guild_modes.as_ref().and_then(|s|s.owner.as_ref()).map(|o|(o.plan().command(),o.0.collected.elapsed(),o.0.selected.elapsed(),o.0.wire.load(Ordering::SeqCst))));cause})?;
        if Instant::now() >= invocation.admission.deadline()? {
            return guild_modes_observed!(
                "check-deadline",
                invocation.admission.role().rid,
                Err(Cause::ScopeChanged)
            );
        }
        guild_modes_observed!(
            "check-final-current",
            invocation.admission.role().rid,
            invocation.current()
        )
        .map_err(|_| Cause::ScopeChanged)
    }
    fn guild_modes_final(
        &mut self,
        owner: &GuildModesOwner,
        own_output: bool,
    ) -> Result<(), Cause> {
        guild_modes_observed!(
            "owner-current",
            owner.admission().role().rid,
            owner.current()
        )
        .map_err(|_| Cause::ScopeChanged)?;
        self.guild_modes_check(true, false, true)?;
        let current_role = self
            .latest_role
            .as_ref()
            .and_then(|packet| packet.data.as_ref())
            .ok_or(Cause::ScopeChanged)?;
        if current_role["gid"] != owner.snapshot().role["gid"]
            || current_role["gsrv_id"] != owner.snapshot().role["gsrv_id"]
        {
            return Err(Cause::ScopeChanged);
        }
        let state = self.guild_modes.as_ref().ok_or(Cause::ScopeChanged)?;
        if state
            .owner
            .as_ref()
            .is_none_or(|held| !Arc::ptr_eq(&held.0, &owner.0))
            || !state.invocation.admission.same(owner.admission())
            || self.sequence != owner.0.packets.last().ok_or(Cause::ScopeChanged)?.sequence
            || !self.buffer.is_empty()
            || owner.0.collected.elapsed() >= Duration::from_secs(15)
            || owner.0.selected.elapsed() >= Duration::from_secs(10)
            || !own_output && owner.0.wire.load(Ordering::SeqCst) != 0
        {
            return guild_modes_observed!(
                "final-window-ownership",
                owner.admission().role().rid,
                Err(Cause::ScopeChanged)
            );
        }
        if let Some(query) = &state.query {
            if query.command != owner.plan().command()
                || query.floor != self.sequence
                || query.body
                    != self
                        .codec
                        .encode(owner.plan().command(), &owner.plan().values())
                        .map_err(|_| Cause::InvalidPacket)?
                || Instant::now() >= query.began + Duration::from_secs(6)
            {
                return guild_modes_observed!(
                    "final-query-window",
                    owner.admission().role().rid,
                    Err(Cause::ScopeChanged)
                );
            }
        }
        let now = owner.admission().control_time_actor(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
        )?;
        if owner.plan().quote.expiry > 0 && now >= i64::from(owner.plan().quote.expiry) {
            return Err(Cause::ScopeChanged);
        }
        guild_modes_observed!(
            "final-current",
            owner.admission().role().rid,
            owner.current()
        )
        .map_err(|_| Cause::ScopeChanged)
    }
    pub(in crate::transport) fn guild_modes_before_send(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<Option<crate::accounts::SendPermit>, Failure> {
        let Some(state) = &self.guild_modes else {
            return if command == 24202 {
                Err(Cause::ScopeChanged.into())
            } else {
                Ok(None)
            };
        };
        if let Some((held, bytes, _)) = &state.control {
            if command != *held || body != bytes {
                return Err(Cause::ScopeChanged.into());
            }
            let admission = state.invocation.admission.clone();
            state
                .battle
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .live(Instant::now())
                .map_err(|_| Cause::Timeout)?;
            self.guild_modes_check(true, false, false)
                .map_err(Failure::from)?;
            return admission
                .send_permit()
                .map(Some)
                .map_err(|_| Cause::ScopeChanged.into());
        }
        let query = state
            .query
            .as_ref()
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        if query.command != command
            || query.body != body
            || query.floor != self.sequence
            || query.written
        {
            return Err(Cause::ScopeChanged.into());
        }
        let admission = state.invocation.admission.clone();
        if domain::MUTATIONS.contains(&command) {
            let owner = state
                .owner
                .clone()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
            self.guild_modes_final(&owner, false)
                .map_err(Failure::from)?;
        } else {
            self.guild_modes_check(false, command == 1199, false)
                .map_err(Failure::from)?;
        }
        admission
            .send_permit()
            .map(Some)
            .map_err(|_| Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn guild_modes_sending(
        &mut self,
        command: u16,
        body: &[u8],
        wire: &[u8],
        floor: u64,
    ) -> Result<(), Failure> {
        let Some(state) = &self.guild_modes else {
            return if domain::MUTATIONS.contains(&command) {
                Err(Cause::ScopeChanged.into())
            } else {
                Ok(())
            };
        };
        if let Some((held, bytes, token)) = &state.control {
            if command != *held || body != bytes || *token > floor {
                return Err(Cause::ScopeChanged.into());
            }
            let control = domain::Control {
                command,
                token: *token,
                floor,
                body: body.to_vec(),
                wire: wire.to_vec(),
            };
            let permit = state.permit.clone().ok_or(Cause::ScopeChanged)?;
            permit
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .control(&control)
                .map_err(|_| Cause::ScopeChanged)?;
            self.guild_modes
                .as_mut()
                .ok_or(Cause::ScopeChanged)?
                .controls
                .push(control);
            return Ok(());
        }
        if domain::MUTATIONS.contains(&command) {
            let owner = state
                .owner
                .clone()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
            let permit = state
                .permit
                .clone()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
            if owner
                .0
                .wire
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return Err(Cause::ScopeChanged.into());
            }
            permit
                .lock()
                .map_err(|_| Failure::from(Cause::ScopeChanged))?
                .wire(floor, body, wire)
                .map_err(|_| Failure::from(Cause::ScopeChanged))?;
            self.guild_modes_final(&owner, true)
                .map_err(Failure::from)?;
        } else {
            self.guild_modes_check(false, command == 1199, false)
                .map_err(Failure::from)?;
        }
        let query = self
            .guild_modes
            .as_mut()
            .and_then(|state| state.query.as_mut())
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        if query.floor != floor || query.body != body || query.wire.is_some() {
            return Err(Cause::ScopeChanged.into());
        }
        query.wire = Some(wire.to_vec());
        Ok(())
    }
    pub(in crate::transport) fn guild_modes_written(
        &mut self,
        command: u16,
    ) -> Result<(), Failure> {
        let Some(state) = &mut self.guild_modes else {
            return if domain::MUTATIONS.contains(&command) {
                Err(Cause::ScopeChanged.into())
            } else {
                Ok(())
            };
        };
        if let Some((held, _, _)) = &state.control {
            if command != *held {
                return Err(Cause::ScopeChanged.into());
            }
            return Ok(());
        }
        let query = state
            .query
            .as_mut()
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        if query.command != command || query.written {
            return Err(Cause::ScopeChanged.into());
        }
        query.written = true;
        if domain::MUTATIONS.contains(&command)
            && state
                .owner
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .0
                .wire
                .compare_exchange(3, 2, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err(Cause::ScopeChanged.into());
        }
        Ok(())
    }
    async fn guild_modes_clock_turn(&mut self) -> Result<(), Cause> {
        let sampled = self
            .native_clock
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .original_sampled_at();
        let end = (sampled + Duration::from_secs(1)).min(
            self.guild_modes
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .invocation
                .admission
                .deadline()?,
        );
        while Instant::now() < end {
            self.guild_modes_check(false, true, true)?;
            let invocation = self
                .guild_modes
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .invocation
                .clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.guild_modes_check(false, true, true)
    }
    async fn guild_modes_query(
        &mut self,
        command: u16,
        values: Value,
    ) -> Result<Vec<Packet>, Cause> {
        if !domain::MUTATIONS.contains(&command)
            && !domain::query_allowed(
                self.guild_modes
                    .as_ref()
                    .ok_or(Cause::ScopeChanged)?
                    .invocation
                    .admission
                    .options(),
                command,
                &values,
            )
            .map_err(|_| Cause::ScopeChanged)?
        {
            return Err(Cause::ScopeChanged);
        }
        guild_modes_observed!(
            "query-entry-check",
            self.guild_modes
                .as_ref()
                .map(|state| state.invocation.admission.role().rid),
            self.guild_modes_check(domain::MUTATIONS.contains(&command), command == 1199, true)
        )?;
        let began = Instant::now();
        let body = self
            .codec
            .encode(command, &values)
            .map_err(|_| Cause::InvalidPacket)?;
        let state = self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some() {
            return Err(Cause::ScopeChanged);
        }
        let invocation = state.invocation.clone();
        let span = if command == 21317 {
            Duration::from_millis(u64::from(invocation.admission.options().wait))
        } else {
            Duration::from_secs(6)
        };
        let end = (began + span).min(invocation.admission.deadline()?);
        state.query = Some(Query {
            command,
            body: body.clone(),
            floor: self.sequence,
            began,
            replies: Vec::new(),
            written: false,
            wire: None,
            last_received: None,
        });
        let stop = self.stop.clone();
        if command == 10500 || command == 10501 {
            let packets = tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            };
            self.guild_modes_check(false, false, true)?;
            let query = self
                .guild_modes
                .as_ref()
                .and_then(|state| state.query.as_ref())
                .ok_or(Cause::ScopeChanged)?;
            if query.replies.len() != packets.len()
                || query.replies.iter().zip(&packets).any(|(a, b)| {
                    a.sequence != b.sequence || a.command != b.command || a.body != b.body
                })
            {
                return Err(Cause::ScopeChanged);
            }
        } else {
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
            let expected = if command == 10300 {
                vec![10301, 10302]
            } else {
                vec![command]
            };
            let mut last = None;
            loop {
                self.guild_modes_check(false, command == 1199 && last.is_none(), false)?;
                if Instant::now() >= end {
                    return Err(Cause::Timeout);
                }
                let ready = self
                    .guild_modes
                    .as_ref()
                    .and_then(|state| state.query.as_ref())
                    .is_some_and(|query| {
                        expected.iter().all(|command| {
                            query.replies.iter().any(|packet| {
                                packet.command == *command
                                    || *command == 21317 && packet.command == 21309
                            })
                        })
                    });
                if ready && matches!(command, 24202 | 21308) {
                    break;
                }
                if ready {
                    let received = self
                        .guild_modes
                        .as_ref()
                        .and_then(|state| state.query.as_ref())
                        .and_then(|query| query.last_received)
                        .ok_or(Cause::ScopeChanged)?
                        .1;
                    let at = *last.get_or_insert(received);
                    if Instant::now() >= at + Duration::from_millis(250) {
                        break;
                    }
                }
                let due = last
                    .map_or(end, |at| at + Duration::from_millis(250))
                    .min(end);
                let input = self.stonedun_reads.input_counter();
                tokio::select! {biased;
                    _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                    _=stop.cancelled()=>return Err(Cause::Disconnected),
                    _=tokio::time::sleep_until(due),if ready=>{},
                    value=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                        self.remember(value.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?).map_err(|e|e.cause)?;last=self.guild_modes.as_ref().and_then(|state|state.query.as_ref()).and_then(|query|query.last_received).map(|(_,at)|at);
                    },
                }
            }
            self.guild_modes_check(false, false, true)?;
        }
        let state = self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?;
        let query = state.query.take().ok_or(Cause::ScopeChanged)?;
        if !domain::MUTATIONS.contains(&command) {
            state.reads.push(domain::Read {
                command,
                floor: query.floor,
                through: self.sequence,
                body: query.body,
                wire: query.wire.ok_or(Cause::ScopeChanged)?,
            });
        }
        Ok(query.replies)
    }
    async fn guild_modes_snapshot(
        &mut self,
    ) -> Result<(domain::Snapshot, Vec<Packet>, Vec<domain::Read>, Instant), Cause> {
        let collected = Instant::now();
        guild_modes_observed!(
            "snapshot-clock-turn",
            self.guild_modes
                .as_ref()
                .map(|state| state.invocation.admission.role().rid),
            self.guild_modes_clock_turn().await
        )?;
        let floor = self.sequence;
        let start = self
            .guild_modes
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .reads
            .len();
        let options = self
            .guild_modes
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .invocation
            .admission
            .options()
            .clone();
        for (command, values) in domain::query_specs(&options).map_err(|_| Cause::ScopeChanged)? {
            if command == 1199 {
                self.guild_modes_clock_turn().await?;
            }
            self.guild_modes_query(command, values).await?;
        }
        loop {
            let fresh = self
                .guild_modes
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .frames
                .iter()
                .filter(|p| p.sequence > floor)
                .cloned()
                .collect::<Vec<_>>();
            let extra = domain::extra_specs(&options, &fresh).map_err(|_| Cause::ScopeChanged)?;
            if extra.is_empty() {
                break;
            }
            for (command, values) in extra {
                if command == 1199 {
                    self.guild_modes_clock_turn().await?;
                }
                self.guild_modes_query(command, values).await?;
            }
        }
        self.guild_modes_check(false, false, true)?;
        let state = self.guild_modes.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets = state
            .frames
            .iter()
            .filter(|packet| packet.sequence > floor)
            .cloned()
            .collect::<Vec<_>>();
        let reads = state.reads[start..].to_vec();
        let (mut snapshot, time) = guild_modes_observed!(
            "snapshot-model",
            state.invocation.admission.role().rid,
            domain::native_snapshot(
                &self.codec,
                state.invocation.admission.role(),
                state.invocation.admission.options(),
                &packets,
                &reads
            )
        )
        .map_err(|_| Cause::ScopeChanged)?;
        if crate::spending::server_day(i64::from(time)).ok()
            != Some(state.invocation.admission.day()?)
            || collected.elapsed() >= Duration::from_secs(15)
        {
            return guild_modes_observed!(
                "snapshot-day-window",
                state.invocation.admission.role().rid,
                Err(Cause::ScopeChanged)
            );
        }

        Ok((snapshot, packets, reads, collected))
    }
    pub(in crate::transport) fn guild_modes_expand_wire(
        &self,
        command: u16,
        body: &[u8],
        wire: Vec<u8>,
    ) -> Result<Vec<u8>, Failure> {
        if command != 21317 || self.guild_modes.is_none() {
            return Ok(wire);
        }
        let state = self.guild_modes.as_ref().ok_or(Cause::ScopeChanged)?;
        let owner = state.owner.as_ref().ok_or(Cause::ScopeChanged)?;
        if owner.plan().command() != 21317
            || self
                .codec
                .encode(command, &owner.plan().values())
                .map_err(|_| Cause::InvalidPacket)?
                != body
        {
            return Err(Cause::ScopeChanged.into());
        }
        domain::repeat_wire(&self.codec, command, body, &wire, owner.plan().quote.frames)
            .map_err(|_| Cause::ScopeChanged.into())
    }
    async fn guild_modes_battle(&mut self) -> Result<(), Cause> {
        loop {
            if self
                .native_clock
                .as_ref()
                .is_none_or(|clock| clock.original_sampled_at().elapsed() >= Duration::from_secs(1))
            {
                Box::pin(self.guild_modes_query(1199, json!({}))).await?;
            }
            self.guild_modes_check(true, false, false)?;
            let state = self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?;
            let battle = state.battle.as_mut().ok_or(Cause::ScopeChanged)?;
            battle.live(Instant::now()).map_err(|_| Cause::Timeout)?;
            if battle.settlement.is_some()
                && (state
                    .owner
                    .as_ref()
                    .is_some_and(|owner| owner.plan().command() != 21308)
                    || state
                        .frames
                        .iter()
                        .any(|p| p.sequence > battle.floor && p.command == 21309))
            {
                return Ok(());
            }
            if let Some((command, values, token)) = battle.controls.pop_front() {
                let body = self
                    .codec
                    .encode(command, &values)
                    .map_err(|_| Cause::InvalidPacket)?;
                let end = (Instant::now() + Duration::from_secs(6)).min(battle.end);
                state.control = Some((command, body.clone(), token));
                let invocation = state.invocation.clone();
                let stop = self.stop.clone();
                tokio::select! {biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,}
                self.guild_modes
                    .as_mut()
                    .ok_or(Cause::ScopeChanged)?
                    .control = None;
                continue;
            }
            let idle = battle.progress + Duration::from_secs(20);
            let end = battle.end;
            let invocation = state.invocation.clone();
            if Instant::now() >= idle || Instant::now() >= end {
                return Err(Cause::Timeout);
            }
            let due = (Instant::now() + Duration::from_secs(1)).min(idle).min(end);
            let counter = self.stonedun_reads.input_counter();
            let stop = self.stop.clone();
            tokio::select! {biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due)=>{},packet=self.read_actor_observed_packet(&counter)=>{self.remember(packet.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
    }
    async fn guild_modes_owned(
        &mut self,
        invocation: &Arc<Invocation>,
        report: &mut GuildModesReport,
    ) -> Result<(), Cause> {
        let role = invocation.admission.role();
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
        let options = invocation.admission.options();
        if options.no_query() {
            report.disabled = true;
            return Ok(());
        }
        if options.writes()
            && journal
                .guild_modes_pending()
                .map_err(|_| Cause::ScopeChanged)?
        {
            report.pending = true;
            return Ok(());
        }
        let mut progress: Option<domain::Progress> = None;
        let mut previous: Option<domain::Snapshot> = None;
        loop {
            let (before, packets, reads, collected) = Box::pin(self.guild_modes_snapshot()).await?;
            if let Some(old) = &previous {
                if !domain::continues(old, &before, options).map_err(|_| Cause::ScopeChanged)? {
                    return Err(Cause::ScopeChanged);
                }
            }
            let current =
                progress.get_or_insert(before.seed(options).map_err(|_| Cause::ScopeChanged)?);
            report.last = Some(before.evidence());
            report.progress = Some(current.clone());
            if options.dry {
                report.planned = before
                    .quotes(options)
                    .map_err(|_| Cause::ScopeChanged)?
                    .iter()
                    .map(|q| json!(q))
                    .collect();
                report.preview = true;
                return Ok(());
            }
            let Some(plan) = before
                .plan(options, current)
                .map_err(|_| Cause::ScopeChanged)?
            else {
                return Ok(());
            };
            let policy = if plan.total > 0 {
                Some(
                    invocation
                        .admission
                        .policy()
                        .map_err(|_| Cause::ScopeChanged)?,
                )
            } else {
                None
            };
            let owner = GuildModesOwner(Arc::new(OriginalUse {
                invocation: invocation.clone(),
                attempt: uuid::Uuid::new_v4(),
                snapshot: before,
                plan,
                policy,
                weekly: Value::Null,
                packets,
                reads,
                collected,
                selected: Instant::now(),
                wire: AtomicU8::new(0),
            }));
            self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?.owner = Some(owner.clone());
            invocation
                .journal
                .ensure_present()
                .map_err(|_| Cause::ScopeChanged)?;
            let permit = journal
                .reserve_guild_modes(&owner, || {
                    self.guild_modes_final(&owner, false)
                        .map_err(|e| e.to_string())
                })
                .map_err(|error| {
                    #[cfg(all(test, windows))]
                    eprintln!(
                        "[guild-modes-native-original-refusal] phase=reserve error={error:?}"
                    );
                    Cause::ScopeChanged
                })?;
            let permit = Arc::new(Mutex::new(permit));
            self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?.permit = Some(permit.clone());

            permit
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .handed(|| {
                    self.guild_modes_final(&owner, false)
                        .map_err(|e| e.to_string())
                })
                .map_err(|error| {
                    #[cfg(all(test, windows))]
                    eprintln!("[guild-modes-native-original-refusal] phase=handed error={error:?}");
                    Cause::ScopeChanged
                })?;
            let replies =
                Box::pin(self.guild_modes_query(owner.plan().command(), owner.plan().values()))
                    .await?;
            let acks = replies
                .iter()
                .filter(|p| domain::ack_matches(owner.plan(), p.command))
                .collect::<Vec<_>>();
            if acks.is_empty()
                || owner.plan().command() != 21317 && acks.len() != 1
                || acks.len() > 2 * owner.plan().quote.frames as usize
            {
                return Err(Cause::ScopeChanged);
            }
            if matches!(owner.plan().command(), 24202 | 21308)
                && acks[0].data.as_ref().is_some_and(|v| v["code"] == 1)
            {
                Box::pin(self.guild_modes_battle()).await?;
            }
            let (after, after_packets, after_reads, after_at) =
                Box::pin(self.guild_modes_snapshot()).await?;
            let cursor = self.sequence;
            let history = self
                .guild_modes
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .frames
                .iter()
                .filter(|p| p.sequence > owner.snapshot().cursor)
                .cloned()
                .collect::<Vec<_>>();
            let facts = domain::delivered(
                &self.codec,
                owner.snapshot(),
                &after,
                owner.plan(),
                acks[0],
                &history,
                owner.snapshot().cursor,
                &after_reads,
                &self
                    .guild_modes
                    .as_ref()
                    .ok_or(Cause::ScopeChanged)?
                    .controls,
            )
            .map_err(|error| {
                #[cfg(all(test, windows))]
                eprintln!("[guild-modes-native-original-refusal] phase=delivery error={error:?}");
                Cause::ScopeChanged
            })?;
            let durable_controls = self
                .guild_modes
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .controls
                .clone();
            let battle_reads = self
                .guild_modes
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .reads
                .iter()
                .filter(|r| {
                    r.floor > owner.snapshot().cursor
                        && r.through <= after_reads.first().map_or(0, |r| r.floor)
                })
                .cloned()
                .collect::<Vec<_>>();
            permit
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .complete(
                    &history,
                    &after_packets,
                    &after_reads,
                    &battle_reads,
                    &durable_controls,
                    facts.clone(),
                    || {
                        self.guild_modes_check(false, false, true)
                            .map_err(|e| e.to_string())?;
                        if self.sequence != cursor || after_at.elapsed() >= Duration::from_secs(15)
                        {
                            return Err(domain::bad());
                        }
                        invocation.current()
                    },
                )
                .map_err(|error| {
                    #[cfg(all(test, windows))]
                    eprintln!(
                        "[guild-modes-native-original-refusal] phase=complete error={error:?}"
                    );
                    Cause::ScopeChanged
                })?;
            let confirmed = permit
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .confirmed_original()
                .map_err(|_| Cause::ScopeChanged)?
                .ok_or(Cause::ScopeChanged)?;
            if confirmed.0 != facts || confirmed.1 != after.evidence() {
                return Err(Cause::ScopeChanged);
            }
            if facts["rejected"] == true {
                report
                    .failed
                    .push("服务端明确拒绝，已独立确认原状态与资源未变".into());
                report.last = Some(confirmed.1);
                report.facts.push(confirmed.0);
                let state = self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?;
                state.owner = None;
                state.permit = None;
                state.battle = None;
                state.controls.clear();
                return Ok(());
            }
            *current = current
                .advanced(owner.plan(), &owner.attempt().simple().to_string())
                .map_err(|_| Cause::ScopeChanged)?;
            if owner.plan().command() == 24202 && facts["result"] == 1 {
                current.wins += 1;
            }
            report.used = current.units;
            report.progress = Some(current.clone());
            report.last = Some(confirmed.1);
            report.facts.push(confirmed.0);

            previous = Some(after);
            let state = self.guild_modes.as_mut().ok_or(Cause::ScopeChanged)?;
            state.owner = None;
            state.permit = None;
            state.battle = None;
            state.controls.clear();
        }
    }
    pub(in crate::transport) async fn guild_modes_message(
        &mut self,
        message: GuildModesMessage,
    ) -> bool {
        let GuildModesMessage {
            admission,
            cancel,
            reply,
            live,
        } = message;
        let initialized = (|| {
            self.combined_socket_owner_exclusive(0)
                .map_err(|e| e.cause)?;
            if self.stargod_draw.is_some()
                || self.shop_purchase.is_some()
                || self.arena_team.is_some()
                || self.practise_primus.is_some()
                || self.elitematch.is_some()
                || self.gemrealm.is_some()
                || self.guild_modes.is_some()
                || self.blackshop.is_some()
                || self.crossarena.is_some()
                || self.crossladder.is_some()
                || self.interstellar.is_some()
                || self.labyrinth.is_some()
                || self.trial_training.is_some()
                || self.pass_native_active()
                || self.stonedun_battle.is_active()
                || self.stargod_send.is_some()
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
                || self.guildsecret.is_some()
                || self.recruit_action.is_some()
                || self.recruit_cleanup.is_some()
            {
                return Err(Cause::ScopeChanged);
            }
            guild_modes_observed!(
                "message-admission-current",
                admission.role().rid,
                admission.current()
            )
            .map_err(|_| Cause::ScopeChanged)?;
            let journal = guild_modes_observed!(
                "message-journal-capture",
                admission.role().rid,
                DeferredJournalCustody::capture(&admission.journal_path())
            )
            .map_err(|_| Cause::ScopeChanged)?;
            let options = admission.options();

            Ok(Arc::new(Invocation {
                admission,
                cancel,
                live,
                run: uuid::Uuid::new_v4(),
                journal,
            }))
        })();
        let invocation = match initialized {
            Ok(value) => value,
            Err(cause) => {
                let _ = reply.send(Err(Error::before(cause)));
                return false;
            }
        };
        self.guild_modes = Some(GuildModesState {
            invocation: invocation.clone(),
            cursor: self.sequence,
            frames: Vec::new(),
            bytes: 0,
            failure: None,
            query: None,
            reads: Vec::new(),
            owner: None,
            permit: None,
            battle: None,
            control: None,
            controls: vec![],
        });
        let mut report = GuildModesReport::default();
        let result = guild_modes_observed!(
            "owned-original-result",
            invocation.admission.role().rid,
            Box::pin(self.guild_modes_owned(&invocation, &mut report)).await
        );
        let mut entered = false;
        if let Some(state) = &self.guild_modes {
            if let Some(owner) = &state.owner {
                entered = owner.0.wire.load(Ordering::SeqCst) > 1;
                if result.is_err() {
                    let observed = (|| {
                        let role = owner.admission().role();
                        let identity = owner
                            .admission()
                            .identity()
                            .map_err(|_| Cause::ScopeChanged)?;
                        let journal =
                            Journal::for_role(owner.path(), &identity, role.rid, &role.server_id)
                                .map_err(|_| Cause::ScopeChanged)?;
                        journal
                            .recover_guild_modes(owner)
                            .map_err(|_| Cause::ScopeChanged)
                    })();
                    match observed {
                        Ok(Some(mut original)) => match original.confirmed_original() {
                            Ok(Some((facts, last))) => {
                                if facts["rejected"] == true {
                                    report
                                        .failed
                                        .push("服务端明确拒绝，原资源与状态未变".into());
                                    report.last = Some(last);
                                    report.facts.push(facts);
                                } else {
                                    let progress = owner.plan().progress.advanced(
                                        owner.plan(),
                                        &owner.attempt().simple().to_string(),
                                    );
                                    let already_counted =
                                        report.progress.as_ref().is_some_and(|progress| {
                                            progress
                                                .completed
                                                .contains(&owner.attempt().simple().to_string())
                                        });
                                    match progress {
                                        Ok(mut progress) => {
                                            if owner.plan().command() == 24202
                                                && facts["result"] == 1
                                            {
                                                progress.wins += 1;
                                            }
                                            report.used = progress.units;
                                            report.progress = Some(progress);
                                            report.last = Some(last);
                                            if !already_counted {
                                                report.facts.push(facts);
                                            }
                                        }
                                        Err(_) => report.pending = true,
                                    }
                                }
                            }
                            Ok(None) if !entered => {
                                if original.not_sent().is_err() {
                                    report.pending = true;
                                }
                            }
                            _ => report.pending = true,
                        },
                        Ok(None) if !entered => {}
                        _ => report.pending = true,
                    }
                }
            }
        }
        if let Err(cause) = result {
            report.stopped = Some(cause.to_string());
        }
        let unfinished_query = self
            .guild_modes
            .as_ref()
            .is_some_and(|state| state.query.is_some());
        let polluted = self
            .guild_modes
            .as_ref()
            .is_some_and(|state| state.failure.is_some())
            || !self.buffer.is_empty();
        let fatal = entered && report.stopped.is_some()
            || unfinished_query
            || polluted
            || matches!(result, Err(Cause::InvalidPacket | Cause::Disconnected));
        self.guild_modes = None;
        let _ = reply.send(Ok(report));
        fatal
    }
}

impl Actor {
    pub(in crate::transport) fn guild_modes_socket_guard(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<Option<crate::economic::guild_modes::GuildModesSocketGuard>, Failure> {
        let Some(state) = self.guild_modes.as_ref() else {
            return Ok(None);
        };
        if let Some((held, bytes, _)) = &state.control {
            if command != *held || body != bytes {
                return Err(Cause::ScopeChanged.into());
            }
            let owner = state.owner.clone().ok_or(Cause::ScopeChanged)?;
            let permit = state.permit.clone().ok_or(Cause::ScopeChanged)?;
            let guard = permit
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .control_socket(command, self.sequence, body, || owner.current())
                .map_err(|_| Cause::ScopeChanged)?;
            self.guild_modes_check(true, false, true)
                .map_err(Failure::from)?;
            self.guild_modes
                .as_ref()
                .and_then(|s| s.battle.as_ref())
                .ok_or(Cause::ScopeChanged)?
                .live(Instant::now())
                .map_err(|_| Cause::Timeout)?;
            return Ok(Some(guard));
        }
        if !domain::MUTATIONS.contains(&command) {
            return Ok(None);
        }
        let owner = state
            .owner
            .clone()
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        let permit = state
            .permit
            .clone()
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test, windows))]
        test_point("socket-before-lock", &owner);
        let guard = permit
            .lock()
            .map_err(|_| Failure::from(Cause::ScopeChanged))?
            .socket_guard(command, self.sequence, body, || owner.current())
            .map_err(|_| Failure::from(Cause::ScopeChanged))?;
        self.guild_modes_final(&owner, true)
            .map_err(Failure::from)?;
        Ok(Some(guard))
    }
}

impl Actor {
    pub(in crate::transport) fn guild_modes_socket_enter(
        &mut self,
        command: u16,
    ) -> Result<(), Failure> {
        if !domain::MUTATIONS.contains(&command) {
            return Ok(());
        }
        let owner = self
            .guild_modes
            .as_ref()
            .and_then(|state| state.owner.clone())
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test, windows))]
        test_point("before-socket-enter", &owner);
        self.guild_modes_final(&owner, true)
            .map_err(Failure::from)?;
        if owner.plan().command() != command
            || owner
                .0
                .wire
                .compare_exchange(1, 3, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err(Cause::ScopeChanged.into());
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
thread_local! {static PARTIAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(all(test, windows))]
pub(crate) fn partial_next() {
    PARTIAL.with(|value| value.set(true));
}
#[cfg(all(test, windows))]
pub(crate) fn take_partial(command: u16, bytes: &[u8]) -> Option<usize> {
    if !domain::MUTATIONS.contains(&command) || !PARTIAL.with(|value| value.replace(false)) {
        return None;
    }
    let signature = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    let prefix = bytes.len().checked_sub(1).unwrap();
    assert!(signature + 4 < prefix && prefix < bytes.len());
    Some(prefix)
}

#[cfg(all(test, windows))]
type OwnerHook = (&'static str, Box<dyn FnOnce(&GuildModesOwner)>);
#[cfg(all(test, windows))]
thread_local! {static OWNER_HOOK:std::cell::RefCell<Option<OwnerHook>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test, windows))]
pub(crate) fn set_owner_test_hook(point: &'static str, hook: Box<dyn FnOnce(&GuildModesOwner)>) {
    OWNER_HOOK.with(|slot| assert!(slot.borrow_mut().replace((point, hook)).is_none()));
}
#[cfg(all(test, windows))]
pub(crate) struct GuildModesHookReset;
#[cfg(all(test, windows))]
impl Drop for GuildModesHookReset {
    fn drop(&mut self) {
        HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
        OWNER_HOOK.with(|slot| {
            slot.borrow_mut().take();
        });
        PARTIAL.with(|flag| flag.set(false));
    }
}

impl Actor{
    pub(in crate::transport) fn guild_modes_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.guild_modes else{return Ok(None);};let control=if let Some((held,bytes,_))=&state.control{if *held!=command||bytes!=body{return Err(Cause::ScopeChanged.into());}true}else{let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;if query.command!=command||query.body!=body||query.written||query.floor!=self.sequence{return Err(Cause::ScopeChanged.into());}domain::MUTATIONS.contains(&command)};
        state.invocation.admission.signing_time(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }
}
