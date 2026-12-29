//! Fixed read messages on the original transport Actor. No gameplay write is added.
use super::*;
use crate::{
    dispatch_execute::{
        bag::{Page, PageCollection},
        Context as DispatchContext, Draft, ListTransition, OrderList,
    },
    dispatch_plan::{rules::Rules, Entry},
    economic_callers::dispatch_plan::{read_admission::ReadAdmission, SavedDispatchPlan},
    receipts::dispatch_claim::mutations::{
        AfterSqlCheck, MutationHandoff, StructuralPostSqlWindow,
    },
    run_scope::dispatch_execute_wire::WireBinding,
};
use std::sync::atomic::AtomicBool;

#[path = "dispatch_actor_read_actor.rs"]
mod actor;
#[path = "dispatch_actor_resources.rs"]
mod resources;
#[path = "dispatch_actor_read_state.rs"]
mod state;
pub(crate) use resources::{NativeResources, OriginalActorCompletion, OriginalActorCosts};
#[path = "dispatch_actor_finish.rs"]
mod finish;
pub(crate) use finish::{FinishOwnership, FinishReport};
#[path = "dispatch_actor_action.rs"]
mod action;
pub(crate) use action::{
    ActionCheck, ActionObserver, ActionProgress, ActionReport, Invocation, LoopFacts, LoopReport,
    PhaseGuard,
};
#[path = "dispatch_actor_monitor.rs"]
mod monitor;
pub(crate) use monitor::MonitorSnapshot;

const HISTORY_LIMIT: usize = 2048;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;
const QUIET: std::time::Duration = std::time::Duration::from_millis(250);

struct ReadOrigin {
    nonce: crate::assets::SessionNonce,
    version: AtomicU64,
    closed: AtomicBool,
}

#[derive(Clone)]
struct OriginalSend {
    serial: u64,
    cursor: u64,
    command: u16,
    body: Arc<[u8]>,
}

#[derive(Clone)]
struct Retained {
    packet: Packet,
    at: std::time::Instant,
    epoch: u64,
}

pub(super) struct DispatchReadState {
    origin: Arc<ReadOrigin>,
    cursor: u64,
    epoch: u64,
    floor: u64,
    bytes: usize,
    at: Option<std::time::Instant>,
    send_serial: u64,
    send_bytes: usize,
    sends: VecDeque<Arc<OriginalSend>>,
    history: VecDeque<Retained>,
    failure: Option<Cause>,
    finished_bag: Option<NativeBagQuiet>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    Clock,
    Bag,
    Initial,
    Daily,
    Roster,
    Activity,
    List,
    IdlePool,
}

impl Read {
    fn command(self) -> u16 {
        match self {
            Self::Clock => 1199,
            Self::Bag => 10500,
            Self::Initial => 10300,
            Self::Daily => 10400,
            Self::Roster => 11000,
            Self::Activity => 23805,
            Self::List => 23800,
            Self::IdlePool => 13017,
        }
    }

    fn responses(self) -> &'static [u16] {
        match self {
            Self::Initial => &[10301, 10302],
            Self::Bag => &[10500],
            Self::Clock => &[1199],
            Self::Daily => &[10400],
            Self::Roster => &[11000],
            Self::Activity => &[23805],
            Self::List => &[23800],
            Self::IdlePool => &[13017],
        }
    }

    fn spec(self) -> RequestSpec {
        RequestSpec {
            command: self.command(),
            expected: *self
                .responses()
                .last()
                .expect("All fixed reads have a response"),
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(if self == Self::Bag { 20 } else { 6 }),
        }
    }
}

struct PendingRead {
    actor: Arc<ReadOrigin>,
    admission: ReadAdmission,
    query_owner: Arc<()>,
    read: Read,
    cursor: u64,
    serial: u64,
    epoch: u64,
}

struct SentRead {
    pending: PendingRead,
    sent: Arc<OriginalSend>,
}

#[derive(Clone)]
struct ReadStamp {
    actor: Arc<ReadOrigin>,
    admission: ReadAdmission,
    query_owner: Arc<()>,
    read: Read,
    sent: Arc<OriginalSend>,
    responses: Vec<Packet>,
    end_cursor: u64,
}

#[derive(Clone)]
struct Current {
    actor: Arc<ReadOrigin>,
    version: u64,
}

impl Current {
    fn check(&self) -> Result<(), Cause> {
        if self.actor.closed.load(Ordering::SeqCst)
            || self.actor.version.load(Ordering::SeqCst) != self.version
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
}

pub(super) struct BagHook {
    pending: Option<PendingRead>,
    sent: Option<SentRead>,
    collection: Option<PageCollection>,
    packets: Vec<Packet>,
    last_related: Option<std::time::Instant>,
}

#[derive(Clone)]
pub(crate) struct NativeBagQuiet {
    stamp: ReadStamp,
    page: Arc<Page>,
    epoch: u64,
    quiet_at: std::time::Instant,
    last_related: std::time::Instant,
}

impl NativeBagQuiet {
    pub(crate) fn page(&self) -> &Page {
        &self.page
    }
    pub(crate) fn request_cursor(&self) -> u64 {
        self.stamp.sent.cursor
    }
    pub(crate) fn end_cursor(&self) -> u64 {
        self.stamp.end_cursor
    }
    pub(crate) fn inventory_epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn observed_quiet(&self) -> std::time::Duration {
        self.quiet_at.saturating_duration_since(self.last_related)
    }
}

#[derive(Clone)]
pub(crate) struct NativeDaily {
    admission: ReadAdmission,
    stamp: ReadStamp,
    row: Value,
}

impl NativeDaily {
    pub(crate) fn check_admission(&self, admission: &ReadAdmission) -> Result<(), String> {
        if !self.admission.same(admission)
            || !self.stamp.admission.same(admission)
            || self.stamp.read != Read::Daily
            || self.stamp.responses.len() != 1
            || self.stamp.sent.command != 10400
            || self.stamp.responses[0].sequence <= self.stamp.sent.cursor
            || self.stamp.actor.nonce != admission.nonce()
        {
            return Err(
                "The daily progress is not this original actor's independently requested read"
                    .into(),
            );
        }
        admission.recheck()
    }

    pub(crate) fn planner_row(&self) -> &Value {
        &self.row
    }
}

#[derive(Clone)]
pub(crate) struct BeforeRead {
    admission: ReadAdmission,
    saved: SavedDispatchPlan,
    context: DispatchContext,
    bag: NativeBagQuiet,
    daily: Option<NativeDaily>,
    queries: Vec<ReadStamp>,
    current: Current,
    cursor: u64,
    clock: NativeTime,
    diamonds: crate::assets::diamond_history::DiamondSnapshot,
}

impl BeforeRead {
    pub(crate) fn context(&self) -> &DispatchContext {
        &self.context
    }
    pub(crate) fn saved(&self) -> &SavedDispatchPlan {
        &self.saved
    }
    pub(crate) fn bag(&self) -> &NativeBagQuiet {
        &self.bag
    }
    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn require_receipt_owners(
        &self,
        selection: &crate::economic_callers::dispatch_plan::receipts::ReceiptSelection,
        wire: &WireBinding,
    ) -> Result<(), String> {
        self.admission.recheck_plan(&self.saved)?;
        selection.require_checked_saved(&self.saved)?;
        selection
            .draft()
            .require_read_capture(&self.context, self.saved.plan())?;
        wire.receipt_scope(selection.draft())?;
        Ok(())
    }

    pub(crate) fn spending_gate(
        &self,
        selection: &crate::economic_callers::dispatch_plan::receipts::ReceiptSelection,
        wire: &WireBinding,
    ) -> Result<(crate::spending::Gate, u32, bool), String> {
        self.require_receipt_owners(selection, wire)?;
        let plan = self.saved.plan();
        if selection.draft().kind() != crate::dispatch_execute::ActionKind::DiamondRefresh30
            || !plan.paid_refresh_allowed()
        {
            return Err("This saved dispatch action does not authorize thirty diamonds".into());
        }
        let policy = plan.spending();
        let gate = crate::spending::Gate::new(
            &selection.stored().source.join("diamond_spending.sqlite3"),
            self.admission.account(),
            self.admission.channel(),
            self.admission.role().rid,
            &self.admission.role().server_id,
            crate::spending::Policy {
                day_limit: u64::from(policy.day_limit),
                reserve: u64::from(policy.reserve),
                categories: policy
                    .categories
                    .iter()
                    .map(|(k, v)| (k.clone(), u64::from(*v)))
                    .collect(),
            },
        )
        .map_err(|error| error.to_string())?
        .with_full_approval(crate::spending::is_full_approval_active());
        let balance = self
            .context
            .assets()
            .data
            .as_ref()
            .and_then(|row| row["gold"].as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("Original gold balance is missing")?;
        let unlimited = if self.admission.entry() == Entry::Maintenance {
            plan.care().unlimited
        } else {
            plan.options().unlimited
        };
        Ok((gate, balance, unlimited))
    }

    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        self.current.check().map_err(|error| error.to_string())?;
        self.admission.check_session(session)?;
        self.admission.recheck_plan(&self.saved)?;
        self.clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

/// Issued only after the original Actor's receipt SQL wait and actual socket drain.
/// This is one execution prerequisite, not permission to send or settle a mutation.
pub(crate) struct PostSqlRead {
    before: Box<BeforeRead>,
    draft: Draft,
    binding: WireBinding,
    checked: AfterSqlCheck,
    structural: StructuralPostSqlWindow,
    current: Current,
    cursor: u64,
    clock: NativeTime,
}

pub(crate) enum AttemptPreparation {
    Ready(Box<PostSqlRead>),
    NotSent {
        proof: crate::receipts::dispatch_claim::mutations::ActorBeforeWire,
        cause: Cause,
    },
}

pub(crate) struct OriginalActorUnsent {
    saved: SavedDispatchPlan,
    draft: Draft,
    binding: WireBinding,
    reason: String,
}

pub(crate) struct OriginalActorAck {
    saved: SavedDispatchPlan,
    draft: Draft,
    binding: WireBinding,
    wire_cursor: u64,
    packet: Packet,
}
impl OriginalActorAck {
    pub(crate) fn into_inputs(self) -> (SavedDispatchPlan, Draft, WireBinding, u64, Packet) {
        (
            self.saved,
            self.draft,
            self.binding,
            self.wire_cursor,
            self.packet,
        )
    }
}

impl OriginalActorUnsent {
    pub(crate) fn into_original_inputs(self) -> (SavedDispatchPlan, Draft, WireBinding, String) {
        (self.saved, self.draft, self.binding, self.reason)
    }
}

impl PostSqlRead {
    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        self.current.check().map_err(|error| error.to_string())?;
        self.before.admission.check_session(session)?;
        self.before.admission.recheck_plan(&self.before.saved)?;
        self.draft
            .require_read_capture(&self.before.context, self.before.saved.plan())?;
        self.binding.receipt_scope(&self.draft)?;
        self.checked.recheck_observed()?;
        self.clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind": "dispatch-original-actor-post-sql-drain",
            "structural": self.structural.evidence(),
            "cursor": self.cursor,
            "originalActorDrainEstablished": true,
            "grantsWireAuthority": false,
            "resourceConfirmed": false,
            "durableReceiptConfirmed": false,
        })
    }
}

#[derive(Clone)]
pub(crate) struct AfterRead {
    before: Box<BeforeRead>,
    draft: Draft,
    binding: WireBinding,
    ack: Packet,
    query: ReadStamp,
    transition: ListTransition,
    history: VecDeque<Packet>,
    current: Current,
    clock: NativeTime,
    observed_time: i64,
}

impl AfterRead {
    pub(crate) fn receipt_fact(
        &self,
        selection: &crate::economic_callers::dispatch_plan::receipts::ReceiptSelection,
        binding: &WireBinding,
    ) -> Result<(&ListTransition, &VecDeque<Packet>, i64), String> {
        if !selection.uses_saved(&self.before.saved)
            || !selection.draft().same(&self.draft)
            || !binding.receipt_same_lineage(&self.binding)
            || !self.transition.belongs_to(selection.draft())
        {
            return Err("The independent native list is foreign to the original receipt".into());
        }
        Ok((&self.transition, &self.history, self.observed_time))
    }
    pub(crate) fn transition(&self) -> &ListTransition {
        &self.transition
    }
    pub(crate) fn history(&self) -> &VecDeque<Packet> {
        &self.history
    }

    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        self.current.check().map_err(|error| error.to_string())?;
        self.before.admission.check_result_session(session)?;
        self.before.admission.check_result_plan(&self.before.saved)?;
        self.clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(crate) fn same_action(
        &self,
        draft: &Draft,
        binding: &WireBinding,
        transition: &ListTransition,
    ) -> bool {
        self.draft.same(draft)
            && self.binding.read_same_lineage(binding)
            && self.transition.same(transition)
            && self.query.read == Read::List
            && self.query.sent.cursor >= self.ack.sequence
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_actor_read_fixture.rs"]
mod fixture;
#[cfg(all(test, windows))]
#[path = "dispatch_actor_read_tests.rs"]
mod tests;
#[cfg(all(test, windows))]
pub(crate) use fixture::stonedun_clock_fixture;

enum ReadQuery {
    Monitor {
        admission: ReadAdmission,
        saved: SavedDispatchPlan,
        rules: Arc<Rules>,
    },
    Loop(Box<action::ActionInput>),
    Action(Box<action::ActionInput>),
    Finish(Box<FinishOwnership>),
    Before {
        admission: ReadAdmission,
        rules: Arc<Rules>,
    },
    PostSql {
        before: BeforeRead,
        draft: Draft,
        binding: WireBinding,
        handoff: MutationHandoff,
    },
    After {
        before: BeforeRead,
        draft: Draft,
        binding: WireBinding,
        ack: Packet,
        rules: Arc<Rules>,
    },
    Resources {
        after: Box<AfterRead>,
    },
    PrepareAttempt {
        before: BeforeRead,
        draft: Draft,
        binding: WireBinding,
        handoff: MutationHandoff,
    },
}

enum ReadReply {
    // Keep the channel payload pointer-sized rather than copying the largest
    // original observation through every oneshot send and poll.
    Monitor(Box<MonitorSnapshot>),
    Loop(Box<LoopReport>),
    Action(Box<ActionReport>),
    Finished(Box<FinishReport>),
    Before(Box<BeforeRead>),
    After(Box<AfterRead>),
    PostSql(Box<PostSqlRead>),
    Resources(Box<NativeResources>),
    Preparation(Box<AttemptPreparation>),
}

pub(super) struct DispatchReadMessage {
    query: ReadQuery,
    cancel: CancellationToken,
    reply: oneshot::Sender<Result<ReadReply, Error>>,
}

impl DispatchReadMessage {
    pub(super) fn disconnected(self) {
        let _ = self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}

impl Session {
    pub(crate) async fn capture_dispatch_before(
        &self,
        admission: ReadAdmission,
        rules: Arc<Rules>,
        cancel: &CancellationToken,
    ) -> Result<BeforeRead, Error> {
        admission
            .require_execution()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        admission
            .check_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match self
            .dispatch_read_message(ReadQuery::Before { admission, rules }, cancel)
            .await?
        {
            ReadReply::Before(observed) => {
                observed
                    .check_current(self)
                    .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
                Ok(*observed)
            }
            ReadReply::Monitor(_)
            | ReadReply::Loop(_)
            | ReadReply::After(_)
            | ReadReply::PostSql(_)
            | ReadReply::Resources(_)
            | ReadReply::Preparation(_)
            | ReadReply::Finished(_)
            | ReadReply::Action(_) => Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly)),
        }
    }

    pub(crate) async fn capture_dispatch_after(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        ack: &Packet,
        rules: Arc<Rules>,
        cancel: &CancellationToken,
    ) -> Result<AfterRead, Error> {
        before
            .admission
            .check_result_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        draft
            .require_read_capture(&before.context, before.saved.plan())
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match self
            .dispatch_read_message(
                ReadQuery::After {
                    before: before.clone(),
                    draft: draft.clone(),
                    binding: binding.clone(),
                    ack: ack.clone(),
                    rules,
                },
                cancel,
            )
            .await?
        {
            ReadReply::After(observed) => {
                observed
                    .check_current(self)
                    .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
                Ok(*observed)
            }
            ReadReply::Monitor(_)
            | ReadReply::Loop(_)
            | ReadReply::Before(_)
            | ReadReply::PostSql(_)
            | ReadReply::Resources(_)
            | ReadReply::Preparation(_)
            | ReadReply::Finished(_)
            | ReadReply::Action(_) => Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly)),
        }
    }

    pub(crate) async fn prepare_dispatch_attempt(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        handoff: MutationHandoff,
        cancel: &CancellationToken,
    ) -> Result<AttemptPreparation, Error> {
        before
            .admission
            .check_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        handoff
            .require_read_owners(&before.saved, draft, binding)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match self
            .dispatch_read_message(
                ReadQuery::PrepareAttempt {
                    before: before.clone(),
                    draft: draft.clone(),
                    binding: binding.clone(),
                    handoff,
                },
                cancel,
            )
            .await?
        {
            ReadReply::Preparation(outcome) => {
                if let AttemptPreparation::Ready(observed) = &*outcome {
                    observed
                        .check_current(self)
                        .map_err(|_| Error::before(Cause::ScopeChanged))?;
                }
                Ok(*outcome)
            }
            _ => Err(Error::before(Cause::InvalidPacket)),
        }
    }

    pub(crate) async fn capture_dispatch_resources(
        &self,
        after: &AfterRead,
        cancel: &CancellationToken,
    ) -> Result<NativeResources, Error> {
        after
            .before
            .admission
            .check_result_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match self
            .dispatch_read_message(
                ReadQuery::Resources {
                    after: Box::new(after.clone()),
                },
                cancel,
            )
            .await?
        {
            ReadReply::Resources(observed) => {
                observed
                    .check_current(self)
                    .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
                Ok(*observed)
            }
            _ => Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly)),
        }
    }

    pub(crate) async fn recheck_dispatch_post_sql(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
        handoff: MutationHandoff,
        cancel: &CancellationToken,
    ) -> Result<PostSqlRead, Error> {
        before
            .admission
            .check_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        handoff
            .require_read_owners(&before.saved, draft, binding)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match self
            .dispatch_read_message(
                ReadQuery::PostSql {
                    before: before.clone(),
                    draft: draft.clone(),
                    binding: binding.clone(),
                    handoff,
                },
                cancel,
            )
            .await?
        {
            ReadReply::PostSql(observed) => {
                observed
                    .check_current(self)
                    .map_err(|_| Error::before(Cause::ScopeChanged))?;
                Ok(*observed)
            }
            _ => Err(Error::before(Cause::InvalidPacket)),
        }
    }

    async fn dispatch_read_message(
        &self,
        query: ReadQuery,
        cancel: &CancellationToken,
    ) -> Result<ReadReply, Error> {
        if cancel.is_cancelled() {
            return Err(Error::before(Cause::Cancelled));
        }
        if !self.is_connected() {
            return Err(Error::before(Cause::Disconnected));
        }
        let effect = if matches!(&query, ReadQuery::Action(_) | ReadQuery::Loop(_)) {
            Effect::Mutation
        } else {
            Effect::ReadOnly
        };
        let (reply, receive) = oneshot::channel();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::before(Cause::Cancelled)),
            sent = self.messages.send(Message::DispatchRead(Box::new(DispatchReadMessage {
                query, cancel:cancel.clone(), reply,
            }))) => sent.map_err(|_| Error::before(Cause::Disconnected))?,
        }
        receive
            .await
            .unwrap_or_else(|_| Err(Error::after(Cause::Disconnected, effect)))
    }
}

#[cfg(all(test,windows))]
pub(crate) async fn joint_unknown_replacement_fixture(idle:bool)->tempfile::TempDir{
    Box::pin(fixture::joint_unknown_replacement_donor(idle)).await
}

#[cfg(all(test,windows))]
pub(crate) use fixture::idle_confirm_wait::Donor as IdleConfirmWaitDonor;
#[cfg(all(test,windows))]
pub(crate) async fn idle_confirm_wait_replacement_fixture(standalone:bool,before_raw:bool)->IdleConfirmWaitDonor{
    let change=if before_raw{crate::receipts::idle_confirm_wait_fixture::Change::BeforeRaw}else{crate::receipts::idle_confirm_wait_fixture::Change::Cycle};
    Box::pin(fixture::idle_confirm_wait::scenario(standalone,change)).await
}
