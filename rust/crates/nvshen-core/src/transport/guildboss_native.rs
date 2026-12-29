//! One original queued Actor invocation; returned data cannot mint a sender.
use super::*;
use crate::{
    economic::{guildboss::Permit, Journal},
    guildboss as domain,
    legacy_admission::guildboss::GuildGuard,
    login::service::guildboss::Admission,
    settings::recruit::JournalCustody,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8},
        Arc, Mutex,
    },
};
#[cfg(all(test, windows))]
thread_local! {static SQL_HOOK:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const {std::cell::RefCell::new(None)};}
#[cfg(all(test, windows))]
pub(crate) fn set_sql_hook(hook: Box<dyn FnOnce()>) {
    SQL_HOOK.with(|slot| {
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = Some(hook);
    });
}
#[cfg(all(test, windows))]
pub(crate) fn sql_point() {
    if let Some(hook) = SQL_HOOK.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
}
#[cfg(all(test, windows))]
thread_local! {
    static RESERVE_CHECK:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const {std::cell::RefCell::new(None)};
    static COMPLETE_CHECK:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const {std::cell::RefCell::new(None)};
}
#[cfg(all(test, windows))]
pub(crate) fn set_commit_check(complete: bool, hook: Box<dyn FnOnce()>) {
    if complete {
        COMPLETE_CHECK.with(|s| {
            assert!(s.borrow().is_none());
            *s.borrow_mut() = Some(hook);
        });
    } else {
        RESERVE_CHECK.with(|s| {
            assert!(s.borrow().is_none());
            *s.borrow_mut() = Some(hook);
        });
    }
}
#[cfg(all(test, windows))]
pub(crate) fn commit_check(complete: bool, count: u32) {
    if count != 4 {
        return;
    }
    let hook = if complete {
        COMPLETE_CHECK.with(|s| s.borrow_mut().take())
    } else {
        RESERVE_CHECK.with(|s| s.borrow_mut().take())
    };
    if let Some(hook) = hook {
        hook();
    }
}
#[cfg(all(test, windows))]
pub(crate) fn clear_checks() {
    SQL_HOOK.with(|s| {
        s.borrow_mut().take();
    });
    RESERVE_CHECK.with(|s| {
        s.borrow_mut().take();
    });
    COMPLETE_CHECK.with(|s| {
        s.borrow_mut().take();
    });
}
// Read-only fixture observations: actual Actor deadlines and rejected quiet
// boundaries. They never change a deadline, clock, body, sender or permission.
#[cfg(all(test, windows))]
thread_local! {
    static QUERY_BOUNDS:std::cell::RefCell<Option<(u16,Instant,Instant)>>=const {std::cell::RefCell::new(None)};
    static QUIET_REJECTS:std::cell::RefCell<Vec<u16>>=const {std::cell::RefCell::new(Vec::new())};
}
#[cfg(all(test, windows))]
pub(crate) fn query_test_deadline(command:u16)->Instant {
    QUERY_BOUNDS.with(|slot| {
        let (actual,_,end)=slot.borrow().expect("actual native query has begun");
        assert_eq!(actual,command);end
    })
}
#[cfg(all(test, windows))]
pub(crate) fn take_quiet_rejections()->Vec<u16> {
    QUIET_REJECTS.with(|slot|std::mem::take(&mut *slot.borrow_mut()))
}
#[cfg(all(test, windows))]
#[path = "guildboss_cost_diagnostics.rs"]
mod cost_diagnostics;
#[cfg(all(test, windows))]
pub(crate) use cost_diagnostics::{span as cost_test, Context as CostContext};
struct Invocation {
    #[cfg(all(test, windows))]
    costs: cost_diagnostics::Costs,
    admission: Admission,
    cancel: CancellationToken,
    reply_live: Arc<AtomicBool>,
    run: uuid::Uuid,
    journal: Option<JournalCustody>,
    path: PathBuf,
    legacy: Option<GuildGuard>,
    asset_source: AssetRead,
    recheck: Option<String>,
}
impl Invocation {
    #[cfg(all(test, windows))]
    fn cost_context(&self) -> CostContext { self.costs.enter() }
    fn original(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        let _deep_context = self.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("invocation.original");
        self.admission.original()?;
        if let Some(journal) = &self.journal {
            journal.original()?;
        }
        if let Some(g) = &self.legacy {
            g.original(&self.admission.identity()?)?;
        }
        Ok(())
    }
    fn current(&self) -> Result<(), String> {
        #[cfg(all(test, windows))]
        let _deep_context = self.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("invocation.current");
        self.original()?;
        if self.cancel.is_cancelled() || !self.reply_live.load(Ordering::SeqCst) {
            return Err("Original guildboss call ended".into());
        }
        #[cfg(all(test, windows))]
        let _deep_admission = crate::transport::guildboss::cost_test("invocation.admission.current");
        self.admission.current()?;
        #[cfg(all(test, windows))]
        drop(_deep_admission);
        if let Some(journal) = &self.journal {
            #[cfg(all(test, windows))]
            let _deep_journal = crate::transport::guildboss::cost_test("invocation.journal.current");
            journal.current()?;
            #[cfg(all(test, windows))]
            drop(_deep_journal);
        } else {
            crate::accounts::no_redirect(&self.path).map_err(|e| e.to_string())?;
            if self.path.try_exists().map_err(|e| e.to_string())? {
                return Err("Original preview journal appeared during query".into());
            }
        }
        if let Some(g) = &self.legacy {
            #[cfg(all(test, windows))]
            let _deep_legacy = crate::transport::guildboss::cost_test("invocation.legacy.current");
            g.current(&self.admission.identity()?)?;
            #[cfg(all(test, windows))]
            drop(_deep_legacy);
        }
        Ok(())
    }
}
struct OriginalAttempt {
    invocation: Arc<Invocation>,
    id: uuid::Uuid,
    before: domain::Before,
    packets: Vec<Packet>,
    reads: Vec<Value>,
    plan: domain::Plan,
    bought: u32,
    collected_at: Instant,
    selected_at: Instant,
    wire: AtomicU8,
    policy: Option<crate::spending::Policy>,
}
#[derive(Clone)]
pub(crate) struct AttemptOwner(Arc<OriginalAttempt>);
impl AttemptOwner {
    #[cfg(all(test, windows))]
    pub(crate) fn cost_context(&self) -> CostContext { self.0.invocation.cost_context() }
    pub(crate) fn original(&self) -> Result<(), String> {
        self.0.invocation.original()
    }
    fn current(&self) -> Result<(), String> {
        self.0.invocation.current()
    }
    pub(crate) fn never_entered(&self) -> Result<(), String> {
        self.original()?;
        if self.0.wire.load(Ordering::SeqCst) != 0 {
            return Err("Original guildboss wire may have entered".into());
        }
        Ok(())
    }
    pub(crate) fn role(&self) -> &crate::login::gateway::Role {
        self.0.invocation.admission.role()
    }
    pub(crate) fn account(&self) -> &str {
        self.0.invocation.admission.account()
    }
    pub(crate) fn channel(&self) -> &str {
        self.0.invocation.admission.channel()
    }
    pub(crate) fn identity(&self) -> Result<String, String> {
        self.0.invocation.admission.identity()
    }
    pub(crate) fn source(&self) -> Result<Value, String> {
        self.0.invocation.admission.evidence()
    }
    pub(crate) fn options(&self) -> &Value {
        self.0.invocation.admission.options()
    }
    pub(crate) fn day(&self) -> Result<i64, String> {
        self.0.invocation.admission.day().map_err(|e| e.to_string())
    }
    pub(crate) fn path(&self) -> &Path {
        &self.0.invocation.path
    }
    pub(crate) fn attempt(&self) -> uuid::Uuid {
        self.0.id
    }
    pub(crate) fn run(&self) -> uuid::Uuid {
        self.0.invocation.run
    }
    pub(crate) fn bought(&self) -> u32 {
        self.0.bought
    }
    pub(crate) fn packets(&self) -> &[Packet] {
        &self.0.packets
    }
    pub(crate) fn reads(&self) -> &[Value] {
        &self.0.reads
    }
    pub(crate) fn plan(&self) -> &domain::Plan {
        &self.0.plan
    }
    pub(crate) fn policy(&self) -> Option<&crate::spending::Policy> {
        self.0.policy.as_ref()
    }
    pub(crate) fn balance(&self) -> Result<u32, String> {
        self.0.before.wallet["gold"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| "Original guildboss wallet invalid".into())
    }
}
struct Query {
    command: u16,
    body: Vec<u8>,
    floor: u64,
    began: Instant,
    expected: Vec<u16>,
    replies: Vec<Packet>,
    written: bool,
    wire: Option<Vec<u8>>,
}
pub(in crate::transport) struct State {
    invocation: Arc<Invocation>,
    frames: Vec<Packet>,
    bytes: usize,
    cursor: u64,
    query: Option<Query>,
    attempt: Option<AttemptOwner>,
    permit: Option<Arc<Mutex<Permit>>>,
    controls: VecDeque<(u16, Vec<u8>)>,
    control: Option<(u16, Vec<u8>)>,
    control_end: Option<Instant>,
    failure: Option<Cause>,
    registration_error: Option<String>,
    reads: Vec<Value>,
    initialized: bool,
    acknowledged: bool,
}
impl State {
    pub(in crate::transport) fn remember(&mut self, codec: &Codec, packet: &Packet) {
        let result = (|| {
            self.invocation
                .original()
                .map_err(|_| Cause::ScopeChanged)?;
            if self.cursor.checked_add(1) != Some(packet.sequence) || self.frames.len() >= 4096 {
                return Err(Cause::ScopeChanged);
            }
            domain::native(codec, packet).map_err(|_| Cause::InvalidPacket)?;
            self.cursor = packet.sequence;
            self.bytes = self
                .bytes
                .checked_add(packet.body.len() + 6)
                .filter(|v| *v <= 16 * 1024 * 1024)
                .ok_or(Cause::ScopeChanged)?;
            self.frames.push(packet.clone());
            if packet.command == 10310 {
                return Err(Cause::Disconnected);
            }
            if let Some(q) = &mut self.query {
                if q.expected.contains(&packet.command) {
                    if !q.written || packet.sequence <= q.floor {
                        return Err(Cause::ScopeChanged);
                    }
                    if q.replies.iter().any(|p| p.command == packet.command)
                        && !matches!(packet.command, 21300 | 11025 | 11000)
                    {
                        return Err(Cause::InvalidPacket);
                    }
                    q.replies.push(packet.clone());
                }
            }
            let entered = self
                .attempt
                .as_ref()
                .is_some_and(|o| o.0.wire.load(Ordering::SeqCst) == 2);
            if entered {
                let owner = self.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
                if packet.command == owner.plan().command() {
                    if self.acknowledged {
                        return Err(Cause::InvalidPacket);
                    }
                    self.acknowledged = true;
                    self.permit
                        .as_ref()
                        .ok_or(Cause::ScopeChanged)?
                        .try_lock()
                        .map_err(|_| Cause::ScopeChanged)?
                        .ack(packet)
                        .map_err(|_| Cause::ScopeChanged)?;
                }
                if owner.plan().action == domain::Action::Fight {
                    let data = packet.data.as_ref().ok_or(Cause::InvalidPacket)?;
                    let next = match packet.command {
                        20027 | 20020 => Some(20001),
                        20013 => Some(20028),
                        20002 => Some(20019),
                        20004 => Some(20005),
                        _ => None,
                    };
                    if let Some(next) = next {
                        if data["combat_type"] != 9 || self.controls.len() >= 256 {
                            return Err(Cause::ScopeChanged);
                        }
                        if matches!(packet.command, 20027 | 20020 | 20013) {
                            self.initialized = true;
                        } else if !self.initialized {
                            return Err(Cause::ScopeChanged);
                        }
                        self.controls.push_back((next, Vec::new()));
                    }
                    if packet.command == 10957 {
                        if self.controls.len() >= 256 {
                            return Err(Cause::ScopeChanged);
                        }
                        self.controls.push_back((
                            10958,
                            codec
                                .encode(10958, &json!({"combat_msg":"[fight_type:9]"}))
                                .map_err(|_| Cause::InvalidPacket)?,
                        ));
                    }
                } else if matches!(
                    packet.command,
                    20000 | 20002 | 20004 | 20006 | 20013 | 20020 | 20027
                ) {
                    return Err(Cause::ScopeChanged);
                }
            } else if matches!(
                packet.command,
                21308 | 21317 | 20000 | 20002 | 20004 | 20006 | 20013 | 20020 | 20027
            ) {
                return Err(Cause::ScopeChanged);
            }
            Ok(())
        })();
        if let Err(cause) = result {
            self.failure.get_or_insert(cause);
        }
    }
}
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) confirmed_attempts: std::collections::BTreeSet<String>,
    pub(crate) recorded_at: Option<i64>,
    pub(crate) fought: u32,
    pub(crate) swept: u32,
    pub(crate) bought: u32,
    pub(crate) gold: u32,
    pub(crate) pending: bool,
    pub(crate) facts: Vec<Value>,
    pub(crate) stopped: Option<String>,
    pub(crate) daily_complete: bool,
    pub(crate) goal_reached: bool,
    pub(crate) preview: bool,
}
pub(in crate::transport) struct MessageGuild {
    recheck: Option<String>,
    admission: Admission,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<Report, Error>>,
    reply_live: Arc<AtomicBool>,
}
impl MessageGuild {
    pub(in crate::transport) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}
struct ReplyLife(Arc<AtomicBool>);
impl Drop for ReplyLife {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
impl Session {
    pub(crate) async fn run_guildboss(
        &self,
        admission: Admission,
        cancel: &CancellationToken,
    ) -> Result<Report, Error> {
        self.guild_message(admission,cancel,None).await
    }
    pub(crate) async fn recheck_daily_guildboss(&self, admission:Admission, cancel:&CancellationToken, attempt:String)->Result<(),String>{
        let report=self.guild_message(admission,cancel,Some(attempt)).await.map_err(|e|e.to_string())?;
        if let Some(reason)=report.stopped {return Err(reason);}
        if report.pending || !report.goal_reached {return Err("未确认原公会首领操作".into());}
        Ok(())
    }
    async fn guild_message(&self, admission:Admission, cancel:&CancellationToken, recheck:Option<String>)->Result<Report,Error>{
        if cancel.is_cancelled() || admission.cancel().is_cancelled() || self.stop.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        admission
            .current()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if self.scope_nonce() != admission.nonce() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let live = Arc::new(AtomicBool::new(true));
        let _life = ReplyLife(live.clone());
        let (reply, receive) = oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Guildboss(Box::new(MessageGuild {admission,recheck,cancel:cancel.clone(),reply,reply_live:live})))=>
                sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, Effect::Mutation)))
    }
}
impl Actor {
    #[cfg(all(test, windows))]
    pub(in crate::transport) fn guildboss_cost_test(&self, label: &'static str) -> Option<cost_diagnostics::Span> {
        self.guildboss.as_ref().map(|s| s.invocation.costs.span(label))
    }
    fn guild_check(&mut self, control: bool, refresh: bool, drain: bool) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_context = self.guildboss.as_ref().map(|s| s.invocation.cost_context());
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("actor.check");
        let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(c) = s.failure {
            return Err(c);
        }
        let invocation = s.invocation.clone();
        if invocation.cancel.is_cancelled()
            || invocation.admission.cancel().is_cancelled()
            || !invocation.reply_live.load(Ordering::SeqCst)
            || self.stop.is_cancelled()
        {
            return Err(Cause::Cancelled);
        }
        invocation.current().map_err(|_| Cause::ScopeChanged)?;
        if drain {
            self.drain_recruit_input().map_err(|e| e.cause)?;
            if !self.buffer.is_empty() {
                return Err(Cause::ScopeChanged);
            }
        }
        let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
        if s.cursor != self.sequence {
            return Err(Cause::ScopeChanged);
        }
        if let Some(c) = s.failure {
            return Err(c);
        }
        invocation.admission.check_actor(
            &self.codec,
            self.session_nonce,
            self.latest_role.as_ref(),
            self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst),
            control,
            refresh,
        )?;
        if Instant::now() >= invocation.admission.deadline()? {
            return Err(Cause::ScopeChanged);
        }
        invocation.current().map_err(|_| Cause::ScopeChanged)
    }
    fn guild_final(&mut self, owner: &AttemptOwner, entered: bool) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_context = self.guildboss.as_ref().map(|s| s.invocation.cost_context());
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("actor.final");
        owner.current().map_err(|_| Cause::ScopeChanged)?;
        self.guild_check(true, false, true)?;
        let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
        if !s.invocation.admission.same(&owner.0.invocation.admission)
            || s.attempt
                .as_ref()
                .is_none_or(|o| !Arc::ptr_eq(&o.0, &owner.0))
            || self.sequence != owner.0.before.cursor
            || !self.buffer.is_empty()
            || owner.0.collected_at.elapsed() >= crate::run_scope::live_window(15, 30)
            || owner.0.selected_at.elapsed() >= crate::run_scope::live_window(10, 15)
            || !entered && owner.0.wire.load(Ordering::SeqCst) != 0
        {
            return Err(Cause::ScopeChanged);
        }
        if let Some(q) = &s.query {
            if q.command != owner.plan().command()
                || q.floor != self.sequence
                || q.body
                    != self
                        .codec
                        .encode(q.command, &owner.plan().values())
                        .map_err(|_| Cause::InvalidPacket)?
                || Instant::now() >= q.began + crate::run_scope::live_window(6, 10)
            {
                return Err(Cause::ScopeChanged);
            }
        }
        owner.current().map_err(|_| Cause::ScopeChanged)
    }
    pub(in crate::transport) fn guildboss_before_send(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<Option<crate::accounts::SendPermit>, Failure> {
        #[cfg(all(test, windows))]
        let _deep_context = self.guildboss.as_ref().map(|s| s.invocation.cost_context());
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("send.account-and-final");
        let Some(s) = &self.guildboss else {
            return Ok(None);
        };
        let invocation = s.invocation.clone();
        if let Some((c, b)) = &s.control {
            if *c != command || b != body || s.control_end.is_none_or(|e| Instant::now() >= e) {
                return Err(Cause::ScopeChanged.into());
            }
            self.guild_check(true, false, false)
                .map_err(Failure::from)?;
        } else {
            let q = s
                .query
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
            if q.command != command || q.body != body || q.floor != self.sequence || q.written {
                return Err(Cause::ScopeChanged.into());
            }
            if matches!(command, 21308 | 21317) {
                let owner = s
                    .attempt
                    .as_ref()
                    .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                    .clone();
                self.guild_final(&owner, false).map_err(Failure::from)?;
            } else {
                self.guild_check(false, command == 1199, false)
                    .map_err(Failure::from)?;
            }
        }
        invocation
            .admission
            .send_permit()
            .map(Some)
            .map_err(|_| Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn guildboss_sending(
        &mut self,
        command: u16,
        body: &[u8],
        wire: &[u8],
        floor: u64,
    ) -> Result<(), Failure> {
        #[cfg(all(test, windows))]
        let _deep_context = self.guildboss.as_ref().map(|s| s.invocation.cost_context());
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("send.durable-wire-and-final");
        let Some(s) = &self.guildboss else {
            return Ok(());
        };
        if s.control.is_some() {
            return self.guild_check(true, false, false).map_err(Failure::from);
        }
        if matches!(command, 21308 | 21317) {
            let owner = s
                .attempt
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .clone();
            let permit = s
                .permit
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .clone();
            // No bytes can leave this actor before the durable wire transition succeeds.
            if owner.0.wire.load(Ordering::SeqCst) != 0 {
                return Err(Cause::ScopeChanged.into());
            }
            let registration = permit.lock()
                .map_err(|_| Failure::from(Cause::ScopeChanged))?
                .wire(floor, body, wire);
            if let Err(error) = registration {
                if let Some(state) = self.guildboss.as_mut() {
                    state.registration_error = Some(format!(
                        "公会发送凭据登记失败（选定后 {} 毫秒）：{error}",
                        owner.0.selected_at.elapsed().as_millis()
                    ));
                }
                return Err(Cause::ScopeChanged.into());
            }
            if owner
                .0
                .wire
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return Err(Cause::ScopeChanged.into());
            }
            // Recheck exact original bytes and input after the real SQLite wait.
            self.guild_final(&owner, true).map_err(|e|{Failure::from(e)})
        } else {
            self.guild_check(false, command == 1199, false)
                .map_err(Failure::from)?;
            let q = self
                .guildboss
                .as_mut()
                .and_then(|s| s.query.as_mut())
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
            if q.floor != floor || q.body != body || q.wire.is_some() {
                return Err(Cause::ScopeChanged.into());
            }
            q.wire = Some(wire.to_vec());
            Ok(())
        }
    }
    pub(in crate::transport) fn guildboss_written(&mut self, command: u16) -> Result<(), Failure> {
        #[cfg(all(test, windows))]
        let _deep_context = self.guildboss.as_ref().map(|s| s.invocation.cost_context());
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("send.written");
        let Some(s) = &mut self.guildboss else {
            return Ok(());
        };
        if let Some((c, _)) = &s.control {
            if *c != command {
                return Err(Cause::ScopeChanged.into());
            }
            s.control = None;
            s.control_end = None;
            return Ok(());
        }
        let q = s
            .query
            .as_mut()
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        if q.command != command || q.written {
            return Err(Cause::ScopeChanged.into());
        }
        q.written = true;
        if matches!(command, 21308 | 21317)
            && s.attempt
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .0
                .wire
                .compare_exchange(1, 2, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return Err(Cause::ScopeChanged.into());
        }
        Ok(())
    }
    async fn guild_receive(&mut self, end: Instant) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_cost = self.guildboss_cost_test("phase.receive");
        let refresh = self
            .guildboss
            .as_ref()
            .and_then(|s| s.query.as_ref())
            .is_some_and(|q| q.command == 1199 && !q.replies.iter().any(|p| p.command == 1199));
        self.guild_check(false, refresh, false)?;
        let invocation = self
            .guildboss
            .as_ref()
            .ok_or(Cause::ScopeChanged)?
            .invocation
            .clone();
        let stop = self.stop.clone();
        let input = self.stonedun_reads.input_counter();
        let end = end.min(invocation.admission.deadline()?);
        let packet = tokio::select! {biased;
            _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
            _=stop.cancelled()=>return Err(Cause::Disconnected),
            result=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>
                match result {Ok(result)=>result.map_err(|e|e.cause)?,Err(_)=>return Err(Cause::Timeout)},
        };
        self.remember(packet).map_err(|e| e.cause)?;
        self.guild_check(false, false, false)
    }
    async fn guild_query(&mut self, command: u16, values: Value) -> Result<Vec<Packet>, Cause> {
        self.guild_query_bound(command, values, None).await
    }
    async fn guild_query_bound(
        &mut self,
        command: u16,
        values: Value,
        bound: Option<Instant>,
    ) -> Result<Vec<Packet>, Cause> {
        if command==1199 && self.guildboss.as_ref().is_some_and(|s|s.invocation.recheck.is_some() || s.invocation.admission.daily_owner().is_some()){
            let invocation=self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            if let Some(clock)=&self.native_clock {
                let next=clock.original_sampled_at()+Duration::from_millis(4800);
                if next>=invocation.admission.deadline()? || bound.is_some_and(|end|next>=end) {return Err(Cause::Timeout);}
                if next>Instant::now(){
                    tokio::select!{biased;
                        _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                        _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                        _=tokio::time::sleep_until(next)=>{}
                    }
                }
            }
        }
        #[cfg(all(test, windows))]
        let _deep_cost = self.guildboss_cost_test("query.all");
        #[cfg(all(test, windows))]
        let _deep_command = self.guildboss_cost_test(match command {
            1199 => "query.1199", 10400 => "query.10400", 21300 => "query.21300",
            20030 => "query.20030", 10300 => "query.10300", 11211 => "query.11211",
            11025 => "query.11025", 11000 => "query.11000", 21308 => "query.21308",
            21317 => "query.21317", _ => "query.other",
        });
        let expected = match command {
            10300 => vec![10301, 10302],
            1199 | 10400 | 21300 | 20030 | 11211 | 11025 | 11000 | 21308 | 21317 => vec![command],
            _ => return Err(Cause::ScopeChanged),
        };
        self.guild_check(matches!(command, 21308 | 21317), command == 1199, false)?;
        let body = self
            .codec
            .encode(command, &values)
            .map_err(|_| Cause::InvalidPacket)?;
        let began = Instant::now();
        let floor = self.sequence;
        let s = self.guildboss.as_mut().ok_or(Cause::ScopeChanged)?;
        if s.query.is_some() || s.control.is_some() {
            return Err(Cause::ScopeChanged);
        }
        s.query = Some(Query {
            command,
            body: body.clone(),
            floor,
            began,
            expected,
            replies: Vec::new(),
            written: false,
            wire: None,
        });
        let seconds = if matches!(command, 11025 | 11000) {
            10
        } else {
            6
        };
        let mutation=matches!(command,21308|21317);
        let send_window=if mutation {crate::run_scope::live_window(6,10)} else {Duration::from_secs(seconds)};
        let mut end=(began+send_window).min(s.invocation.admission.deadline()?);
        if let Some(bound) = bound {
            end = end.min(bound);
        }
        if Instant::now() >= end {
            return Err(Cause::Timeout);
        }
        let invocation = s.invocation.clone();
        let stop = self.stop.clone();
        #[cfg(all(test, windows))]
        QUERY_BOUNDS.with(|slot|*slot.borrow_mut()=Some((command,began,end)));
        // Never settle a paid sweep from the unchanged login wallet. Some
        // servers push the debit immediately; others only return it on read.
        let assets = if command == 10300 && s.attempt.as_ref().is_some_and(|owner| {
            owner.plan().action == domain::Action::PaidSweep &&
            !s.frames.iter().any(|p| p.sequence > owner.0.before.cursor && match p.command {
                10302 => true,
                10305 => p.data.as_ref().and_then(|v|v["assets"].as_array())
                    .is_some_and(|rows| rows.iter().any(|r| r["label"]==3)),
                _ => false,
            })
        }) { AssetRead::Server } else { invocation.asset_source };
        tokio::select! {biased;
            _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
            _=stop.cancelled()=>return Err(Cause::Disconnected),
            result=tokio::time::timeout_at(end,Box::pin(self.send_inner(command,&body,assets)))=>result.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
        }
        if mutation {
            // Local journal contention must not consume the response window.
            // Keep the original selection, clock, battle and invocation bounds.
            end=(Instant::now()+Duration::from_secs(6)).min(invocation.admission.deadline()?)
                .min(began+crate::run_scope::live_window(6,16));
            if let Some(bound)=bound {end=end.min(bound);}
        }
        let multipart = matches!(command, 21300 | 11025 | 11000);
        let quiet = Duration::from_millis(if multipart { 600 } else { 250 });
        let mut last = None;
        loop {
            if command == 21308 {
                self.guild_controls(end).await?;
            }
            let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
            let q = s.query.as_ref().ok_or(Cause::ScopeChanged)?;
            let ready = q
                .expected
                .iter()
                .all(|c| q.replies.iter().any(|p| p.command == *c));
            let expired = Instant::now() >= end;
            let quiet_complete = ready && self.buffer.is_empty()
                && last.is_some_and(|at:Instant| Instant::now() >= at + quiet && at + quiet <= end);
            if expired || quiet_complete {
                // Primary roster fallback is allowed only for a complete absence,
                // on the same stream, with no partial bytes or malformed reply.
                let missing_primary =
                    command == 11025 && q.replies.is_empty() && self.buffer.is_empty();
                if !quiet_complete && !missing_primary {
                    #[cfg(all(test, windows))]
                    if ready { QUIET_REJECTS.with(|slot|slot.borrow_mut().push(command)); }
                    return Err(Cause::Timeout);
                }
                if !self.buffer.is_empty() {
                    return Err(Cause::InvalidPacket);
                }
                self.guild_check(false, missing_primary, false)?;
                let s = self.guildboss.as_mut().ok_or(Cause::ScopeChanged)?;
                let q = s.query.take().ok_or(Cause::ScopeChanged)?;
                if !matches!(command, 21308 | 21317) {
                    s.reads.push(json!({"command":command,"body":q.body,"wire":q.wire.ok_or(Cause::ScopeChanged)?,
                    "floor":q.floor,"through":self.sequence,"written":q.written}));
                }
                return Ok(q.replies);
            }
            if ready {
                last.get_or_insert(Instant::now());
            }
            let wait = if ready && self.buffer.is_empty() {
                last.ok_or(Cause::ScopeChanged)? + quiet
            } else {
                end
            };
            tokio::select! {biased;
                _=tokio::time::sleep_until(wait.min(end))=>{},
                received=self.guild_receive(end)=>{received?;if ready {last=Some(Instant::now());}},
            }
        }
    }
    async fn guild_before(&mut self) -> Result<domain::Before, Cause> {
        #[cfg(all(test, windows))]
        let _deep_cost = self.guildboss_cost_test("phase.before");
        for c in [1199, 10400, 21300, 20030, 10300, 1199] {
            self.guild_query(c, json!({})).await?;
        }
        self.guild_check(false, false, true)?;
        let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
        let since = s
            .reads
            .iter()
            .rev()
            .nth(5)
            .and_then(|r| r["floor"].as_u64())
            .ok_or(Cause::ScopeChanged)?;
        let packets = s
            .frames
            .iter()
            .filter(|p| p.sequence > since)
            .cloned()
            .collect::<Vec<_>>();
        domain::Before::observe(&self.codec, s.invocation.admission.role(), &packets)
            .map_err(|_| Cause::InvalidPacket)
    }
    async fn guild_idle(&mut self) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_cost = self.guildboss_cost_test("phase.idle");
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if Instant::now() >= end {
                return Err(Cause::Timeout);
            }
            if !self.guildboss.as_ref().is_some_and(|s|s.invocation.admission.daily_owner().is_some())
                || !self.native_clock.as_ref().is_some_and(|clock|clock.recent_for(crate::run_scope::NativeClockUse::MutationPreparation)) {
                self.guild_query_bound(1199, json!({}), Some(end)).await?;
            }
            let p = self.guild_query_bound(20030, json!({}), Some(end)).await?;
            let v = p
                .iter()
                .find(|p| p.command == 20030)
                .and_then(|p| p.data.as_ref())
                .and_then(|v| v["is_in_combat"].as_u64())
                .ok_or(Cause::InvalidPacket)?;
            if v == 0 {
                return Ok(());
            }
            if v != 1 {
                return Err(Cause::InvalidPacket);
            }
            let invocation = self
                .guildboss
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .invocation
                .clone();
            tokio::select! {biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
            _=tokio::time::sleep_until((Instant::now()+Duration::from_millis(250)).min(end))=>{},}
        }
    }
    async fn guild_controls(&mut self, original_end: Instant) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_cost = self.guildboss_cost_test("phase.controls");
        loop {
            let s = self.guildboss.as_mut().ok_or(Cause::ScopeChanged)?;
            let Some((c, b)) = s.controls.pop_front() else {
                return Ok(());
            };
            s.control = Some((c, b.clone()));
            let end = (Instant::now() + Duration::from_secs(6))
                .min(original_end)
                .min(s.invocation.admission.deadline()?);
            if Instant::now() >= end {
                return Err(Cause::Timeout);
            }
            s.control_end = Some(end);
            let invocation = s.invocation.clone();
            let stop = self.stop.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                sent=tokio::time::timeout_at(end,self.send(c,&b))=>sent.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
        }
    }
    async fn guild_battle(&mut self) -> Result<(), Cause> {
        #[cfg(all(test, windows))]
        let _deep_cost = self.guildboss_cost_test("phase.battle");
        let end = Instant::now() + Duration::from_secs(70);
        let mut progress = Instant::now();
        let mut last_heartbeat = Instant::now();
        loop {
            self.guild_check(false, false, false)?;
            let idle = (progress + Duration::from_secs(20)).min(end);
            self.guild_controls(idle).await?;
            let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
            let o = s.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
            if s.frames.iter().any(|p| {
                p.sequence > o.0.before.cursor
                    && p.command == 20006
                    && p.data.as_ref().is_some_and(|v| v["combat_type"] == 9)
            }) {
                return Ok(());
            }
            let refresh = self
                .native_clock
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .observation(self.session_nonce)?
                .original_sampled_at()
                + Duration::from_secs(6);
            let next_ping = refresh.min(last_heartbeat + Duration::from_secs(15));
            if Instant::now() >= next_ping {
                self.guild_query_bound(1199, json!({}), Some(idle)).await?;
                last_heartbeat = Instant::now();
                self.guild_controls(idle).await?;
                continue;
            }
            tokio::select! {biased;
                _=tokio::time::sleep_until(next_ping.min(idle))=>{
                    if Instant::now()>=idle {return Err(Cause::Timeout);}
                    self.guild_query_bound(1199,json!({}),Some(idle)).await?;
                    last_heartbeat = Instant::now();
                    self.guild_controls(idle).await?;
                },
                received=self.guild_receive(idle)=>{
                    received?;
                    progress=Instant::now();
                    self.guild_controls(idle).await?;
                },
            }
        }
    }
    pub(in crate::transport) async fn guildboss_message(&mut self, m: MessageGuild) -> bool {
        #[cfg(all(test, windows))]
        let _deep_report = cost_diagnostics::InvocationReport::new();
        let MessageGuild {
            recheck,
            admission,
            cancel,
            reply,
            reply_live,
        } = m;
        let initialized = (|| {
            #[cfg(all(test, windows))]
            let _deep_context = _deep_report.costs().enter();
            #[cfg(all(test, windows))]
            let _deep_cost = crate::transport::guildboss::cost_test("phase.initialize");
            if cancel.is_cancelled()
                || admission.cancel().is_cancelled()
                || !reply_live.load(Ordering::SeqCst)
                || self.stop.is_cancelled()
            {
                return Err(Cause::Cancelled);
            }
            if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.guildboss.is_some()
                || self.heaven.is_some()
                || self.arena235.is_some()
                || self.recruit_action.is_some()
                || self.recruit_cleanup.is_some()
            {
                return Err(Cause::ScopeChanged);
            }
            admission.current().map_err(|_| Cause::ScopeChanged)?;
            let options = admission
                .effective_options()
                .map_err(|_| Cause::InvalidPacket)?;
            if options.want == 0 && recheck.is_none() {
                return Ok(None);
            }
            let legacy = admission.source_guard().map_err(|_| Cause::ScopeChanged)?;
            let path = admission.journal_path();
            let journal = if options.dry {
                if path.try_exists().map_err(|_| Cause::ScopeChanged)? {
                    Some(JournalCustody::capture_existing(&path).map_err(|_| Cause::ScopeChanged)?)
                } else {
                    None
                }
            } else {
                Some(JournalCustody::capture(&path).map_err(|_| Cause::ScopeChanged)?)
            };
            Ok(Some(Arc::new(Invocation {
                #[cfg(all(test, windows))]
                costs: _deep_report.costs(),
                admission,
                cancel,
                reply_live,
                run: uuid::Uuid::new_v4(),
                journal,
                path,
                legacy,
                recheck,
                asset_source: if self.latest_role.is_some() && self.latest_assets.as_ref().is_some_and(|s|s.data.is_some()){
                    AssetRead::SessionPair
                } else { AssetRead::Server },
            })))
        })();
        let invocation = match initialized {
            Ok(Some(v)) => v,
            Ok(None) => {
                let _ = reply.send(Ok(Report {
                    goal_reached: true,
                    ..Default::default()
                }));
                return false;
            }
            Err(c) => {
                let _ = reply.send(Err(Error::before(c)));
                return false;
            }
        };
        self.guildboss = Some(State {
            invocation: invocation.clone(),
            frames: Vec::new(),
            bytes: 0,
            cursor: self.sequence,
            query: None,
            attempt: None,
            permit: None,
            controls: VecDeque::new(),
            control: None,
            control_end: None,
            failure: None,
            registration_error: None,
            reads: Vec::new(),
            initialized: false,
            acknowledged: false,
        });
        let mut report = Report::default();
        let result = if let Some(id)=invocation.recheck.as_deref() {
            self.guild_recheck(&invocation,id,&mut report).await
        } else {self.guild_owned(&invocation, &mut report).await};
        let mut entered = false;
        if let Some(s) = &self.guildboss {
            entered = s
                .attempt
                .as_ref()
                .is_some_and(|o| o.0.wire.load(Ordering::SeqCst) != 0);
            if result.is_err() {
                if !entered {
                    if let Some(p) = &s.permit {
                        let _ = p.lock().map(|mut p| p.not_sent());
                    }
                }
                if let Some(owner) = &s.attempt {
                    let identity = owner.identity();
                    let journal = identity.and_then(|id| {
                        Journal::for_role(
                            owner.path(),
                            &id,
                            owner.role().rid,
                            &owner.role().server_id,
                        )
                        .map_err(|e| e.to_string())
                    });
                    match journal {
                        Ok(journal) => {
                            if !entered && s.permit.is_none() {
                                let _ = journal.cancel_unentered_guildboss(owner);
                            }
                            match journal.observe_guildboss(owner) {
                                Ok(Some((state, facts))) => {
                                    report.pending =
                                        !matches!(state.as_str(), "complete" | "not_sent");
                                    if state == "complete"
                                        && report
                                            .confirmed_attempts
                                            .insert(owner.attempt().simple().to_string())
                                    {
                                        if let Some(facts) = facts {
                                            match owner.plan().action {
                                                domain::Action::Fight => report.fought += 1,
                                                domain::Action::FreeSweep => report.swept += 1,
                                                domain::Action::PaidSweep => {
                                                    if let Some(gold) = facts["goldSpent"]
                                                        .as_u64()
                                                        .and_then(|n| u32::try_from(n).ok())
                                                        .filter(|n| *n <= 20)
                                                    {
                                                        report.swept += 1;
                                                        report.bought += 1;
                                                        report.gold += gold;
                                                    } else {
                                                        report.pending = true;
                                                    }
                                                }
                                            }
                                            report.daily_complete =
                                                facts["dailyAfter"]["complete"] == true;
                                            report.facts.push(facts);
                                        } else {
                                            report.pending = true;
                                        }
                                    }
                                }
                                Ok(None) => report.pending = entered,
                                Err(_) => report.pending = true,
                            }
                        }
                        Err(_) => report.pending = true,
                    }
                } else {
                    report.pending = entered;
                }
            }
        }
        if let Err(c) = result {
            #[cfg(all(test,windows))]
            if let Some(state)=&self.guildboss {
                eprintln!("[guildboss-runtime] cause={c:?} wire={} collected_ms={:?} selected_ms={:?} query={:?} query_ms={:?} native_clock_ms={:?} buffer_bytes={}",
                    state.attempt.as_ref().map_or(0,|owner|owner.0.wire.load(Ordering::SeqCst)),
                    state.attempt.as_ref().map(|owner|owner.0.collected_at.elapsed().as_millis()),
                    state.attempt.as_ref().map(|owner|owner.0.selected_at.elapsed().as_millis()),
                    state.query.as_ref().map(|query|query.command),state.query.as_ref().map(|query|query.began.elapsed().as_millis()),
                    self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_millis()),self.buffer.len());
            }
            if report.stopped.is_none() {
                let state=self.guildboss.as_ref();
                let stage=state.and_then(|s|s.query.as_ref()).map(|q|format!("请求 {}",q.command))
                    .or_else(||state.and_then(|s|s.reads.last()).map(|r|format!("读取 {} 后",r["command"])))
                    .unwrap_or_else(||"准备".into());
                report.stopped = Some(state.and_then(|s| s.registration_error.clone())
                    .unwrap_or_else(|| format!("{stage}：{c}")));
            }
        }
        let unfinished_query = self.guildboss.as_ref().is_some_and(|state| state.query.is_some());
        let polluted = self.guildboss.as_ref().is_some_and(|state| state.failure.is_some()) || !self.buffer.is_empty();
        let mutation_fatal = entered && report.stopped.is_some();
        let fatal = mutation_fatal || unfinished_query || polluted
            || matches!(result, Err(Cause::InvalidPacket | Cause::Disconnected));
        self.guildboss = None;
        if mutation_fatal && self.diagnostic.get().is_none() {
            let _: Result<(), Error> = self.terminal_result(
                ClosePhase::Request,
                RequestSpec {
                    command: 21317,
                    expected: 21317,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(6),
                },
                Err(TerminalFailure::after(
                    Cause::ScopeChanged.into(),
                    Effect::Mutation,
                )),
            );
        }
        let _ = reply.send(Ok(report));
        fatal
    }
    async fn guild_recheck(&mut self, invocation:&Arc<Invocation>, id:&str, report:&mut Report)->Result<(),Cause>{
        let day=invocation.admission.day()?;
        let role=invocation.admission.role();
        let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        if invocation.legacy.as_ref().is_some_and(|guard|guard.blocks_day(day)) {return Err(Cause::ScopeChanged);}
        let journal=Journal::for_role(&invocation.path,&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        let started=Instant::now();
        let after=self.guild_before().await?;
        let state=self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.clone();
        let reads=state.reads.clone();
        journal.recheck_paid_guildboss(day,id,&packets,&reads,||{
            self.guild_check(false,false,true).map_err(|e|e.to_string())?;
            if self.sequence!=after.cursor || started.elapsed()>=Duration::from_secs(20){return Err("公会首领复核读数已变化".into());}
            invocation.current()
        }).map_err(|e|{report.stopped=Some(e);Cause::ScopeChanged})?;
        report.daily_complete=after.daily.complete;
        report.goal_reached=true;
        Ok(())
    }
    async fn guild_owned(
        &mut self,
        invocation: &Arc<Invocation>,
        report: &mut Report,
    ) -> Result<(), Cause> {
        let options = invocation
            .admission
            .effective_options()
            .map_err(|_| Cause::InvalidPacket)?;
        if options.want == 0 {
            report.goal_reached = true;
            return Ok(());
        }
        report.preview = options.dry;
        let day=invocation.admission.day()?;
        if invocation.legacy.as_ref().is_some_and(|guard|guard.blocks_day(day)) {
            report.pending = true;
            if !options.dry {
                return Ok(());
            }
        }
        let identity = invocation
            .admission
            .identity()
            .map_err(|_| Cause::ScopeChanged)?;
        let role = invocation.admission.role();
        let journal = Journal::for_role(&invocation.path, &identity, role.rid, &role.server_id)
            .map_err(|_| Cause::ScopeChanged)?;
        let journal = if !options.dry && invocation.admission.daily_owner().is_some() {
            journal.daily_guild_scope(day)
        } else { journal };
        { // diagnostic-sync-pending-begin
        #[cfg(all(test, windows))]
        let _deep_pending_context = invocation.cost_context();
        if journal
            .guildboss_pending()
            .map_err(|_| Cause::ScopeChanged)?
        {
            report.pending = true;
            if !options.dry {
                return Ok(());
            }
        }
        } // diagnostic-sync-pending-end
        // Decode shared history before collecting the short-lived battle snapshot.
        // The reservation still checks the live transaction independently.
        if !options.dry && invocation.admission.daily_owner().is_some() {
            if let Err(reason) = journal.guild_history_preflight(day) {
                report.stopped = Some(format!("公會Boss跨任务预检未通过：{reason}，未发起挑战"));
                // No guild action was reserved. Keep the foreign blocker in stopped.
                return Ok(());
            }
        }
        if invocation.admission.daily_owner().is_none() ||
            !self.native_clock.as_ref().is_some_and(|clock|clock.recent_for(crate::run_scope::NativeClockUse::MutationPreparation)) {
            self.guild_query(1199, json!({})).await?;
        }
        report.recorded_at = Some(
            self.native_clock
                .as_ref()
                .and_then(|c| c.server_time())
                .ok_or(Cause::ScopeChanged)?,
        );
        let daily = self.guild_query(10400, json!({})).await?;
        let mut current = domain::Daily::read(
            daily
                .iter()
                .find(|p| p.command == 10400)
                .and_then(|p| p.data.as_ref())
                .ok_or(Cause::InvalidPacket)?,
        )
        .map_err(|_| Cause::InvalidPacket)?;
        if current.complete {
            report.facts.push(json!({"status":"daily-already-complete","command":10400,"daily":current,"grantsReplay":false}));
            report.daily_complete = true;
            report.goal_reached = true;
            return Ok(());
        }
        let quota = self.guild_query(21300, json!({})).await?;
        let initial = quota
            .iter()
            .rev()
            .find(|p| p.command == 21300)
            .and_then(|p| p.data.as_ref())
            .ok_or(Cause::InvalidPacket)?
            .clone();
        domain::validate_quota(&initial).map_err(|_| Cause::InvalidPacket)?;
        let boss = initial["info"]
            .as_array()
            .and_then(|r| r.first())
            .and_then(|r| r["boss_id"].as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
            .ok_or(Cause::InvalidPacket)?;
        if options.dry {
            report.preview = true;
            report
                .facts
                .push(json!({"status":"preview","daily":current,"quota":initial,
                "maxAttempts":options.want.min(3-current.value),"grantsReplay":false}));
            return Ok(());
        }
        let first_dps = initial["combat_info"]
            .as_array()
            .ok_or(Cause::InvalidPacket)?
            .iter()
            .find(|r| r["boss_id"] == boss)
            .and_then(|r| r["dps"].as_u64())
            .unwrap_or(0);
        let first_count = initial["count"].as_u64().ok_or(Cause::InvalidPacket)?;
        if first_count == 0 {
            if first_dps == 0 {
                report.stopped = Some("公會Boss没有免费挑战次数，未购买".into());
                return Ok(());
            }
            if options.buy_limit == 0 || initial["buy_count"] != 0 {
                return Ok(());
            }
        }
        let limit = options.want.min(3 - current.value);
        for _ in 0..limit {
            self.guild_idle().await?;
            let floor = self.sequence;
            let read_floor = self
                .guildboss
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .reads
                .len();
            let mut collected_at = Instant::now();
            let dps = initial["combat_info"]
                .as_array()
                .ok_or(Cause::InvalidPacket)?
                .iter()
                .find(|r| r["boss_id"] == boss)
                .and_then(|r| r["dps"].as_u64())
                .unwrap_or(0);
            let squad = if dps == 0 && report.fought == 0 {
                let saved = self.guild_query(11211, json!({"type":4})).await?;
                let mut command = 11025;
                let mut group = self.guild_query(11025, json!({})).await?;
                if group.is_empty() {
                    self.guild_query(1199, json!({})).await?;
                    command = 11000;
                    group = self.guild_query(11000, json!({})).await?;
                }
                let form = saved
                    .iter()
                    .find(|p| p.command == 11211)
                    .and_then(|p| p.data.as_ref())
                    .ok_or(Cause::InvalidPacket)?;
                Some(
                    domain::squad(
                        form,
                        &domain::partners(&self.codec, &group, command)
                            .map_err(|_| Cause::InvalidPacket)?,
                    )
                    .map_err(|_| Cause::InvalidPacket)?,
                )
            } else {
                None
            };
            let mut before = self.guild_before().await?;
            if before.quota["fid"] != initial["fid"]
                || before.daily != current
                || !before.quota["info"]
                    .as_array()
                    .ok_or(Cause::InvalidPacket)?
                    .iter()
                    .any(|r| r["boss_id"] == boss)
            {
                return Err(Cause::ScopeChanged);
            }
            let action =
                if before.dps(boss).map_err(|_| Cause::InvalidPacket)? == 0 && report.fought == 0 {
                    if before.count().map_err(|_| Cause::InvalidPacket)? == 0 {
                        return Ok(());
                    }
                    domain::Action::Fight
                } else if before.count().map_err(|_| Cause::InvalidPacket)? > 0 {
                    domain::Action::FreeSweep
                } else {
                    if options.buy_limit == 0
                        || report.bought > 0
                        || before.bought().map_err(|_| Cause::InvalidPacket)? > 0
                    {
                        return Ok(());
                    }
                    let previous = before;
                    let at = Instant::now();
                    if invocation.admission.daily_owner().is_some() {
                        if collected_at.elapsed()>=Duration::from_secs(15){return Err(Cause::ScopeChanged);}
                        collected_at=at;
                    }
                    before = self.guild_before().await?;
                    previous
                        .paid_compatible(&before, at.elapsed().into(), boss)
                        .map_err(|_| Cause::ScopeChanged)?;
                    domain::Action::PaidSweep
                };
            let plan = domain::Plan {
                action,
                boss,
                squad: if action == domain::Action::Fight {
                    squad
                } else {
                    None
                },
            };
            plan.allowed(&before, &options, report.bought)
                .map_err(|_| Cause::ScopeChanged)?;
            let policy = if action == domain::Action::PaidSweep {
                Some(
                    invocation
                        .admission
                        .policy()
                        .map_err(|_| Cause::ScopeChanged)?,
                )
            } else {
                None
            };
            let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
            let packets = s
                .frames
                .iter()
                .filter(|p| p.sequence > floor)
                .cloned()
                .collect::<Vec<_>>();
            let reads = s.reads[read_floor..].to_vec();
            let owner = AttemptOwner(Arc::new(OriginalAttempt {
                invocation: invocation.clone(),
                id: uuid::Uuid::new_v4(),
                before,
                packets,
                reads,
                plan,
                bought: report.bought,
                collected_at,
                selected_at: Instant::now(),
                wire: AtomicU8::new(0),
                policy,
            }));
            self.guildboss.as_mut().ok_or(Cause::ScopeChanged)?.attempt = Some(owner.clone());
            let mut failed_check = None;
            let reserved = journal.reserve_guildboss(&owner, || {
                self.guild_final(&owner, false).map_err(|e| {
                    let reason = if owner.0.collected_at.elapsed() >= crate::run_scope::live_window(15, 30) {
                        "快照已过期"
                    } else if owner.0.selected_at.elapsed() >= crate::run_scope::live_window(10, 15) {
                        "选择已过期"
                    } else if self.sequence != owner.0.before.cursor || !self.buffer.is_empty() {
                        "收到新数据"
                    } else { "执行条件变化" };
                    failed_check = Some(reason);
                    e.to_string()
                })
            });
            let p = match reserved {
                Ok(permit) => permit,
                Err(error) => {
                    report.stopped = Some(format!("公會Boss登记失败（{}）：{error}；已确认进度保留", failed_check.unwrap_or("账本校验")));
                    return Err(Cause::ScopeChanged);
                }
            };
            let p = Arc::new(Mutex::new(p));
            self.guildboss.as_mut().ok_or(Cause::ScopeChanged)?.permit = Some(p.clone());
            self.guild_final(&owner, false)?;
            let ack = self
                .guild_query(owner.plan().command(), owner.plan().values())
                .await?;
            if ack
                .iter()
                .find(|p| p.command == owner.plan().command())
                .and_then(|p| p.data.as_ref())
                .is_none_or(|v| v["code"] != 1)
            {
                return Err(Cause::ScopeChanged);
            }
            if action == domain::Action::Fight {
                self.guild_battle().await?;
            }
            let after_floor = self.sequence;
            let after_read_floor = self
                .guildboss
                .as_ref()
                .ok_or(Cause::ScopeChanged)?
                .reads
                .len();
            let after_at = Instant::now();
            let after = self.guild_before().await?;
            let s = self.guildboss.as_ref().ok_or(Cause::ScopeChanged)?;
            let history = s
                .frames
                .iter()
                .filter(|p| p.sequence > owner.0.before.cursor)
                .cloned()
                .collect::<Vec<_>>();
            let after_packets = s
                .frames
                .iter()
                .filter(|p| p.sequence > after_floor)
                .cloned()
                .collect::<Vec<_>>();
            let after_reads = s.reads[after_read_floor..].to_vec();
            let facts =
                domain::settle(&self.codec, &owner.0.before, owner.plan(), &history, &after)
                    .map_err(|why| {report.stopped=Some(format!("公会首领结算：{why}"));Cause::ScopeChanged})?;
            let cursor = self.sequence;
            p.lock()
                .map_err(|_| Cause::ScopeChanged)?
                .complete(
                    &history,
                    &after_packets,
                    &after_reads,
                    facts.clone(),
                    || {
                        self.guild_check(false, false, true)
                            .map_err(|e| e.to_string())?;
                        if self.sequence != cursor || after_at.elapsed() >= Duration::from_secs(15)
                        {
                            return Err("Original guildboss postread changed or aged".into());
                        }
                        invocation.current()
                    },
                )
                .map_err(|why| {report.stopped=Some(format!("公会首领结算入账：{why}"));Cause::ScopeChanged})?;
            match action {
                domain::Action::Fight => report.fought += 1,
                domain::Action::FreeSweep => report.swept += 1,
                domain::Action::PaidSweep => {
                    report.swept += 1;
                    report.bought += 1;
                    report.gold += facts["goldSpent"]
                        .as_u64()
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or(Cause::InvalidPacket)?;
                }
            }
            report
                .confirmed_attempts
                .insert(owner.attempt().simple().to_string());
            report.facts.push(facts);
            report.recorded_at = Some(i64::from(after.now));
            current = after.daily;
            report.daily_complete = current.complete;
            let s = self.guildboss.as_mut().ok_or(Cause::ScopeChanged)?;
            s.attempt = None;
            s.permit = None;
            s.controls.clear();
            s.acknowledged = false;
            s.initialized = false;
            if current.complete {
                report.goal_reached = true;
                return Ok(());
            }
        }
        report.goal_reached = report.fought + report.swept == limit;
        Ok(())
    }
}

impl Actor {
    pub(in crate::transport) fn guildboss_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        let Some(state)=self.guildboss.as_ref() else{return Ok(None);};let Some(owner)=state.attempt.clone() else{return Ok(None);};
        if owner.plan().command()!=command&&state.control.as_ref().is_none_or(|(held,_)|*held!=command){return Ok(None);}
        let role=owner.role();let identity=owner.identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point(if state.control.is_some(){"guildboss-control-lease-before-lock"}else{"guildboss-lease-before-lock"},owner.path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point(if state.control.is_some(){"guildboss-control-lease-before-lock"}else{"guildboss-lease-before-lock"},owner.path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,command,self.sequence,body)).map_err(|e|{Failure::from(Cause::ScopeChanged)})?;
        if owner.plan().command()==command{self.guild_final(&owner,true).map_err(|e|{Failure::from(e)})?;}else{
            self.guild_check(true,false,true).map_err(Failure::from)?;
            let state=self.guildboss.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if state.control.as_ref().is_none_or(|(held,_)|*held!=command)||state.control_end.is_none_or(|end|Instant::now()>=end){return Err(Cause::ScopeChanged.into());}
        }
        Ok(Some(guard))
    }
}
