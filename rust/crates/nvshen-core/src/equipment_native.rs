//! Positive native observations only. No allocation, quote or consuming authority.
use crate::{
    assets::{CoinSnapshot, SessionNonce, WalletSnapshot},
    codec::Codec,
    economic_callers::{EconomicRequest, EconomicSelection, ExecutionAdmission},
    economic_options::{EquipmentOptions, EquipmentSelection},
    economic_resources::complete_native_packet,
    equipment_planner::{EquipmentContract, NativeDaily, NativeLevel, NativePreview, PreviewStatus},
    inventory::{EquipmentCollection, EquipmentCompleteness, EquipmentInspection},
    legacy_admission::EconomicTask,
    login::gateway::Role,
    run_scope::{NativeClock, NativeTime, RunScope},
    transport::{Packet, Session},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};
use thiserror::Error;
use uuid::Uuid;

pub(crate) const HISTORY_LIMIT: usize = 128;
pub(crate) const HISTORY_BYTES: usize = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum NativeError {
    #[error("original equipment settings or source changed")]
    Settings,
    #[error("original native role, scope or service day changed")]
    Identity,
    #[error("equipment native clock lineage is stale or invalid")]
    Clock,
    #[error("native equipment history is incomplete or evicted")]
    History,
    #[error("native packet, schema or cached body disagrees")]
    Packet,
    #[error("native equipment collection or material metadata is invalid")]
    Inventory,
    #[error("native equipment daily objective is invalid")]
    Daily,
    #[error("fresh full native wallet and coin are not paired")]
    Wallet,
    #[error("ordered equipment preview ticket or reply is invalid")]
    Preview,
    #[error("a relevant native change invalidated the retained read")]
    Invalidated,
    #[error("the observation belongs to another actor")]
    Foreign,
}

fn hash(raw: &[u8]) -> String {
    format!("{:X}", Sha256::digest(raw))
}

fn source_hash(path: &Path) -> Result<Option<String>, NativeError> {
    crate::accounts::no_redirect(path).map_err(|_| NativeError::Settings)?;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(NativeError::Settings),
    };
    let before = file.metadata().map_err(|_| NativeError::Settings)?;
    if !before.is_file() || before.len() > SOURCE_BYTES {
        return Err(NativeError::Settings);
    }
    let mut bytes = Vec::new();
    file.take(SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| NativeError::Settings)?;
    let after = path.metadata().map_err(|_| NativeError::Settings)?;
    if bytes.len() as u64 > SOURCE_BYTES
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
    {
        return Err(NativeError::Settings);
    }
    crate::accounts::no_redirect(path).map_err(|_| NativeError::Settings)?;
    Ok(Some(hash(&bytes)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RootRule {
    pub(crate) id: u32,
    material: u32,
    quantity: u32,
    coin: u32,
}

struct Rules {
    contract: EquipmentContract,
    roots: Vec<RootRule>,
}

impl Rules {
    fn bundled() -> Result<Self, NativeError> {
        let contract = EquipmentContract::bundled().map_err(|_| NativeError::Packet)?;
        let document: Value =
            serde_json::from_str(include_str!("../../../data/economic-rules.json"))
                .map_err(|_| NativeError::Packet)?;
        let rows = document["equipment"]["recipes"]
            .as_array()
            .ok_or(NativeError::Packet)?;
        let mut roots = Vec::new();
        for id in contract.roots() {
            let row = rows
                .iter()
                .find(|row| row["id"].as_u64() == Some(u64::from(id)))
                .ok_or(NativeError::Packet)?;
            let number = |key| {
                row[key]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or(NativeError::Packet)
            };
            let rule = RootRule {
                id,
                material: number("material")?,
                quantity: number("quantity")?,
                coin: number("coin")?,
            };
            if rule.quantity != 3 || rule.coin != 1056 {
                return Err(NativeError::Packet);
            }
            roots.push(rule);
        }
        Ok(Self { contract, roots })
    }
}

#[derive(Clone)]
pub(crate) struct EquipmentReadAdmission {
    original: ExecutionAdmission,
    selected: EconomicSelection,
    role: Role,
    scope: RunScope,
    initial_clock: NativeTime,
    nonce: SessionNonce,
    started: i64,
    day: i64,
    options: EquipmentOptions,
    roots: Vec<RootRule>,
    source: Option<(PathBuf, Option<String>)>,
}

impl EquipmentReadAdmission {
    pub(crate) fn from_selected(
        session: &Session,
        role: &Role,
        scope: &RunScope,
        clock: &NativeTime,
        original: &ExecutionAdmission,
        selected: &EconomicSelection,
    ) -> Result<Self, NativeError> {
        original
            .recheck_selected_settings(selected)
            .map_err(|_| NativeError::Settings)?;
        let Some(EconomicRequest::Equipment(options)) =
            selected.request(EconomicTask::EquipmentDaily)
        else {
            return Err(NativeError::Settings);
        };
        let rules = Rules::bundled()?;
        if options.contract_revision() != rules.contract.revision() {
            return Err(NativeError::Settings);
        }
        let roots = match options.selection() {
            EquipmentSelection::Disabled => Vec::new(),
            EquipmentSelection::Automatic => rules.roots,
            EquipmentSelection::Root(root) => rules
                .roots
                .into_iter()
                .filter(|rule| rule.id == root.id())
                .collect(),
        };
        let started = scope
            .selected_start(session, role)
            .map_err(|_| NativeError::Identity)?;
        let day = crate::spending::server_day(started).map_err(|_| NativeError::Identity)?;
        let source = original
            .reward_admission()
            .legacy_source
            .as_ref()
            .map(|folder| {
                let path = folder.join("task_params.json");
                source_hash(&path).map(|fingerprint| (path, fingerprint))
            })
            .transpose()?;
        let admission = Self {
            original: original.clone(),
            selected: selected.clone(),
            role: role.clone(),
            scope: scope.clone(),
            initial_clock: clock.clone(),
            nonce: session.scope_nonce(),
            started,
            day,
            options: options.clone(),
            roots,
            source,
        };
        admission.check_session(session, clock)?;
        Ok(admission)
    }

    pub(crate) fn check_settings(&self) -> Result<(), NativeError> {
        self.original
            .recheck_selected_settings(&self.selected)
            .map_err(|_| NativeError::Settings)?;
        if let Some((path, expected)) = &self.source {
            if source_hash(path)? != *expected {
                return Err(NativeError::Settings);
            }
        }
        Ok(())
    }

    pub(crate) fn check_session(
        &self,
        session: &Session,
        clock: &NativeTime,
    ) -> Result<(), NativeError> {
        self.check_settings()?;
        if session.scope_nonce() != self.nonce
            || self.scope.selected_start(session, &self.role).ok() != Some(self.started)
        {
            return Err(NativeError::Identity);
        }
        clock.server_time(session).map_err(|_| NativeError::Clock)?;
        self.check_time(self.scope.equipment_observation_time(
            clock, session.native_role_sequence(),
        ).map_err(|_| NativeError::Clock)?)
    }

    fn check_time(&self, now: i64) -> Result<(), NativeError> {
        if now < self.started || crate::spending::server_day(now).ok() != Some(self.day) {
            return Err(NativeError::Identity);
        }
        Ok(())
    }

    pub(crate) fn check_actor(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
    ) -> Result<NativeTime, NativeError> {
        self.check_settings()?;
        if nonce != self.nonce {
            return Err(NativeError::Identity);
        }
        let role = role.ok_or(NativeError::Identity)?;
        NativeLevel::parse(codec, role, &self.role)
            .map_err(|_| NativeError::Identity)?;
        let clock = clock.ok_or(NativeError::Clock)?;
        let observation = clock
            .observation(nonce)
            .and_then(|observation| observation.continue_from(&self.initial_clock))
            .map_err(|_| NativeError::Clock)?;
        self.check_time(self.scope.equipment_observation_time(
            &observation, role.sequence,
        ).map_err(|_| NativeError::Clock)?)?;
        Ok(observation)
    }

    pub(crate) fn disabled(&self) -> bool {
        self.options.is_idle_before_reads()
    }

    pub(crate) fn execution_profile(&self) -> bool {
        self.options.requests_synthesis()
    }

    pub(crate) fn role(&self) -> &Role {
        &self.role
    }

    pub(crate) fn initial_clock(&self) -> &NativeTime {
        &self.initial_clock
    }

    fn evidence(&self) -> Value {
        json!({
            "settingsRevisionSha256":hash(self.original.settings_revision().unwrap_or("").as_bytes()),
            "sourceSha256":self.source.as_ref().and_then(|(_, fingerprint)| fingerprint.as_ref()),
            "requestedBase":self.options.requested_base_id(),
            "num":self.options.num(),"times":self.options.times(),
            "savedDryRun":self.options.dry_run(),"serviceDay":self.day,
            "executionProfileRetained":self.execution_profile(),"readOnlyOperation":true
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Disabled,
    DailyReady,
    CoinUnavailable,
    Observed,
}

#[derive(Clone, Debug)]
struct Ticket {
    operation: Uuid,
    ordinal: usize,
    root: RootRule,
    before: u64,
}

#[derive(Clone, Debug)]
struct RootReply {
    ticket: Ticket,
    packet: Packet,
    status: u8,
    ready: bool,
    capacity: u16,
    batch_coin: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct MaterialWitness {
    root: RootRule,
    instances: Value,
    observed_units: u64,
    packets: Value,
}

impl MaterialWitness {
    fn from_bag(root: &RootRule, bag: &EquipmentInspection) -> Result<Self, NativeError> {
        let mut instances = Vec::new();
        let mut observed_units = 0_u64;
        for (id, item) in bag.instances() {
            if item.base_id() != root.material || item.quantity() == 0 {
                continue;
            }
            if item.has_expiration_metadata() {
                return Err(NativeError::Inventory);
            }
            observed_units = observed_units
                .checked_add(u64::from(item.quantity()))
                .ok_or(NativeError::Inventory)?;
            instances.push(json!({
                "id":id,"storage":3,"native":serde_json::to_value(item).map_err(|_| NativeError::Inventory)?
            }));
        }
        Ok(Self {
            root: root.clone(),
            instances: Value::Array(instances),
            observed_units,
            packets: json!(bag.packets().iter().map(|packet| json!({
                "command":packet.command(),"sequence":packet.cursor(),"bodySha256":packet.body_sha256()
            })).collect::<Vec<_>>()),
        })
    }

    fn evidence(&self) -> Value {
        json!({
            "root":self.root.id,"material":self.root.material,
            "requiredUnits":self.root.quantity,"observedUnits":self.observed_units,
            "observedSufficient":self.observed_units >= u64::from(self.root.quantity),
            "configuredSingleCoin":self.root.coin,"instances":self.instances,
            "sourcePackets":self.packets,"completeCount":false,"allocationAuthority":false
        })
    }
}

struct Operation {
    id: Uuid,
    start: u64,
    roots: Vec<RootRule>,
    collector: Option<EquipmentCollection>,
    bag: Option<Arc<EquipmentInspection>>,
    prefix: Vec<RootReply>,
    pending: Option<Ticket>,
    frozen: bool,
    disposition: Disposition,
}

pub(crate) struct EquipmentTracker {
    nonce: SessionNonce,
    origin: Uuid,
    cursor: u64,
    floor: u64,
    bytes: usize,
    history: VecDeque<Packet>,
    failure: Option<NativeError>,
    role: Option<Packet>,
    daily: Option<Packet>,
    wallet: Option<Packet>,
    clock: Option<Packet>,
    wallet_updated: bool,
    operation: Option<Operation>,
    live: Arc<AtomicU64>,
}

impl EquipmentTracker {
    pub(crate) fn new(nonce: SessionNonce) -> Self {
        Self {
            nonce,
            origin: Uuid::new_v4(),
            cursor: 0,
            floor: 0,
            bytes: 0,
            history: VecDeque::new(),
            failure: None,
            role: None,
            daily: None,
            wallet: None,
            clock: None,
            wallet_updated: false,
            operation: None,
            live: Arc::new(AtomicU64::new(0)),
        }
    }

    fn invalidate(&mut self, error: NativeError) {
        if self.failure.is_none() {
            self.failure = Some(error);
        }
        self.changed();
    }

    fn changed(&mut self) {
        let previous = self.live.load(Ordering::SeqCst);
        if previous >= u64::MAX - 1 {
            self.failure = Some(NativeError::History);
            self.live.store(u64::MAX, Ordering::SeqCst);
        } else {
            self.live.store(previous + 1, Ordering::SeqCst);
        }
    }

    #[expect(
        clippy::collapsible_match,
        reason = "Preview acceptance mutates the operation before invalidation."
    )]
    pub(crate) fn remember(&mut self, codec: &Codec, packet: &Packet, _at: Instant) {
        if self.cursor.checked_add(1) != Some(packet.sequence) {
            self.invalidate(NativeError::History);
        }
        self.cursor = packet.sequence;
        self.bytes = self.bytes.saturating_add(packet.body.len());
        self.history.push_back(packet.clone());
        while self.history.len() > HISTORY_LIMIT || self.bytes > HISTORY_BYTES {
            if let Some(old) = self.history.pop_front() {
                self.bytes = self.bytes.saturating_sub(old.body.len());
                self.floor = old.sequence;
                self.changed();
            }
        }
        let relevant = matches!(
            packet.command,
            10102 | 10301 | 10302 | 10305 | 10310 | 10400 | 10501 | 10505 | 10510 | 10511
                | 10512 | 11079 | 1199
        );
        if relevant {
            self.changed();
            if complete_native_packet(codec, packet).is_err() {
                self.invalidate(NativeError::Packet);
                return;
            }
        }
        if let Some(operation) = &mut self.operation {
            if operation.frozen && relevant && packet.command != 11079 {
                self.invalidate(NativeError::Invalidated);
                return;
            }
            if let Some(collection) = &mut operation.collector {
                if collection.push(codec, packet).is_err() {
                    self.invalidate(NativeError::Inventory);
                    return;
                }
            } else if matches!(packet.command, 10501 | 10505 | 10510 | 10511 | 10512) {
                self.invalidate(NativeError::Invalidated);
                return;
            }
        }
        match packet.command {
            10301 => self.role = Some(packet.clone()),
            10400 => self.daily = Some(packet.clone()),
            10302 => {
                self.wallet = Some(packet.clone());
                self.wallet_updated = false;
            }
            10305 => self.wallet_updated = true,
            1199 | 10102 => self.clock = Some(packet.clone()),
            10310 => self.invalidate(NativeError::Invalidated),
            11079 if self.operation.is_some() => {
                if self.accept_preview(codec, packet).is_err() {
                    self.invalidate(NativeError::Preview);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn check(&self) -> Result<(), NativeError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if self.operation.as_ref().is_some_and(|operation| operation.start < self.floor) {
            return Err(NativeError::History);
        }
        Ok(())
    }

    pub(crate) fn invalidate_input(&mut self) {
        self.invalidate(NativeError::History);
    }

    pub(crate) fn begin(&mut self, admission: &EquipmentReadAdmission) -> Result<(), NativeError> {
        self.check()?;
        self.operation = Some(Operation {
            id: Uuid::new_v4(),
            start: self.cursor,
            roots: admission.roots.clone(),
            collector: None,
            bag: None,
            prefix: Vec::new(),
            pending: None,
            frozen: false,
            disposition: Disposition::Observed,
        });
        Ok(())
    }

    pub(crate) fn begin_bag(&mut self, epoch: u64) -> Result<(), NativeError> {
        self.check()?;
        let operation = self.operation.as_mut().ok_or(NativeError::History)?;
        if operation.collector.is_some() || operation.bag.is_some() || operation.frozen {
            return Err(NativeError::Inventory);
        }
        operation.collector = Some(EquipmentCollection::begin(self.nonce, self.cursor, epoch));
        Ok(())
    }

    pub(crate) fn freeze_bag(&mut self, epoch: u64) -> Result<(), NativeError> {
        self.check()?;
        let operation = self.operation.as_mut().ok_or(NativeError::History)?;
        let bag = operation
            .collector
            .take()
            .ok_or(NativeError::Inventory)?
            .finish(self.cursor, epoch, true, Instant::now())
            .map_err(|_| NativeError::Inventory)?;
        if bag.completeness() != EquipmentCompleteness::QuietWindowOnly
            || bag.require_complete().is_ok()
        {
            return Err(NativeError::Inventory);
        }
        operation.bag = Some(Arc::new(bag));
        operation.frozen = true;
        Ok(())
    }

    pub(crate) fn next_root(&self) -> Result<Option<u32>, NativeError> {
        self.check()?;
        let operation = self.operation.as_ref().ok_or(NativeError::History)?;
        if !operation.frozen || operation.pending.is_some() {
            return Err(NativeError::Preview);
        }
        if operation.prefix.last().is_some_and(|reply| reply.ready) {
            return Ok(None);
        }
        Ok(operation.roots.get(operation.prefix.len()).map(|root| root.id))
    }

    pub(crate) fn issue_ticket(&mut self, root: u32) -> Result<(), NativeError> {
        if self.next_root()? != Some(root) {
            return Err(NativeError::Preview);
        }
        let operation = self.operation.as_mut().ok_or(NativeError::History)?;
        operation.pending = Some(Ticket {
            operation: operation.id,
            ordinal: operation.prefix.len(),
            root: operation.roots[operation.prefix.len()].clone(),
            before: self.cursor,
        });
        Ok(())
    }

    fn accept_preview(&mut self, codec: &Codec, packet: &Packet) -> Result<(), NativeError> {
        let operation = self.operation.as_mut().ok_or(NativeError::Preview)?;
        let ticket = operation.pending.take().ok_or(NativeError::Preview)?;
        if ticket.operation != operation.id
            || ticket.ordinal != operation.prefix.len()
            || packet.sequence <= ticket.before
        {
            return Err(NativeError::Preview);
        }
        let rules = Rules::bundled()?;
        let preview = NativePreview::parse(codec, packet, ticket.root.id, &rules.contract)
            .map_err(|_| NativeError::Preview)?;
        let status = match preview.status() {
            PreviewStatus::Ready => 0,
            PreviewStatus::Native1 => 1,
            PreviewStatus::Native2 => 2,
            PreviewStatus::Native3 => 3,
        };
        operation.prefix.push(RootReply {
            ticket,
            packet: packet.clone(),
            status,
            ready: preview.ready(),
            capacity: preview.selected_capacity(),
            batch_coin: preview.batch_coin(),
        });
        Ok(())
    }

    pub(crate) fn finish(&mut self, disposition: Disposition) -> Result<(), NativeError> {
        self.check()?;
        let operation = self.operation.as_mut().ok_or(NativeError::History)?;
        if operation.pending.is_some() {
            return Err(NativeError::Preview);
        }
        if disposition == Disposition::Observed && self.next_root()?.is_some() {
            return Err(NativeError::Preview);
        }
        self.operation.as_mut().ok_or(NativeError::History)?.disposition = disposition;
        Ok(())
    }

    pub(crate) fn daily_ready(&self, codec: &Codec) -> Result<bool, NativeError> {
        let packet = self.daily.as_ref().ok_or(NativeError::Daily)?;
        let daily = NativeDaily::parse(codec, packet).map_err(|_| NativeError::Daily)?;
        let row = daily.fact().data()["quest_list"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"].as_u64() == Some(90024)))
            .ok_or(NativeError::Daily)?;
        let progress = row["progress"].as_array().ok_or(NativeError::Daily)?;
        if progress.len() > 1
            || progress.first().is_some_and(|entry| {
                entry["target"].as_u64() != Some(0)
                    || entry["target_val"].as_u64() != Some(1)
                    || entry["value"].as_u64().is_none_or(|value| value > 1)
            })
            || (daily.finish() == 0
                && (progress.len() != 1
                    || progress[0]["finish"].as_u64() != Some(0)
                    || progress[0]["value"].as_u64() != Some(0)))
            || (daily.finish() != 0
                && progress.first().is_some_and(|entry| entry["value"].as_u64() != Some(1)))
        {
            return Err(NativeError::Daily);
        }
        Ok(daily.ready())
    }

    pub(crate) fn snapshot(
        &self,
        coin: CoinSnapshot,
        wallet: WalletSnapshot,
    ) -> Result<NativeSnapshot, NativeError> {
        self.check()?;
        let operation = self.operation.as_ref();
        let prefix = operation.map(|operation| operation.prefix.clone()).unwrap_or_default();
        let bag = operation.and_then(|operation| operation.bag.clone());
        let material = match (prefix.last().filter(|reply| reply.ready), bag.as_ref()) {
            (Some(reply), Some(bag)) => Some(MaterialWitness::from_bag(&reply.ticket.root, bag)?),
            (Some(_), None) => return Err(NativeError::Inventory),
            _ => None,
        };
        if coin.session_nonce() != self.nonce
            || wallet.session_nonce() != self.nonce
            || coin.cursor() != self.cursor
        {
            return Err(NativeError::Wallet);
        }
        Ok(NativeSnapshot {
            nonce: self.nonce,
            origin: self.origin,
            cursor: self.cursor,
            revision: self.live.load(Ordering::SeqCst),
            live: Arc::clone(&self.live),
            history: self.history.clone(),
            role: self.role.clone(),
            wallet_packet: self.wallet.clone(),
            clock: self.clock.clone(),
            wallet_updated: self.wallet_updated,
            bag,
            prefix,
            material,
            coin,
            wallet,
            disposition: operation.map(|operation| operation.disposition),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NativeSnapshot {
    nonce: SessionNonce,
    origin: Uuid,
    cursor: u64,
    revision: u64,
    live: Arc<AtomicU64>,
    history: VecDeque<Packet>,
    role: Option<Packet>,
    wallet_packet: Option<Packet>,
    clock: Option<Packet>,
    wallet_updated: bool,
    bag: Option<Arc<EquipmentInspection>>,
    prefix: Vec<RootReply>,
    material: Option<MaterialWitness>,
    coin: CoinSnapshot,
    wallet: WalletSnapshot,
    disposition: Option<Disposition>,
}

impl NativeSnapshot {
    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn is_current(&self) -> bool {
        self.live.load(Ordering::SeqCst) == self.revision
    }

    pub(crate) fn same_tracker(&self, other: &Self) -> bool {
        self.nonce == other.nonce
            && self.origin == other.origin
            && Arc::ptr_eq(&self.live, &other.live)
    }

    pub(crate) fn validate_wallet(&self, codec: &Codec) -> Result<u32, NativeError> {
        let packet = self.wallet_packet.as_ref().ok_or(NativeError::Wallet)?;
        let data = complete_native_packet(codec, packet).map_err(|_| NativeError::Wallet)?;
        let coin = self.coin.values().ok_or(NativeError::Wallet)?;
        let wallet = self.wallet.values().ok_or(NativeError::Wallet)?;
        let point = coin.full_baseline();
        if self.wallet_updated
            || !crate::login::gateway::valid_assets(data)
            || self.role.as_ref().and_then(|role| role.data.as_ref()).and_then(|role| role["lev"].as_u64())
                != data["lev"].as_u64()
            || point.sequence() != packet.sequence
            || wallet.full_baseline() != point
            || coin.coin().observation() != point
            || wallet.gold().observation() != point
            || wallet.red_gold().observation() != point
            || data["coin"].as_u64() != Some(u64::from(coin.coin().value()))
            || data["gold"].as_u64() != Some(u64::from(wallet.gold().value()))
            || data["red_gold"].as_u64() != Some(u64::from(wallet.red_gold().value()))
            || self.coin.last_invalidation().is_some_and(|invalid| {
                invalid.observation().sequence() >= packet.sequence
            })
            || self.wallet.last_invalidation().is_some_and(|invalid| {
                invalid.observation().sequence() >= packet.sequence
            })
        {
            return Err(NativeError::Wallet);
        }
        Ok(coin.coin().value())
    }

    pub(crate) fn evidence(&self, admission: Option<&EquipmentReadAdmission>) -> Value {
        let fact = |packet: &Packet| json!({
            "command":packet.command,"sequence":packet.sequence,
            "bodySha256":hash(&packet.body),"data":packet.data
        });
        json!({
            "cursor":self.cursor,"originalAdmission":admission.map(EquipmentReadAdmission::evidence),
            "disposition":self.disposition.map(|value|format!("{value:?}")),
            "role10301":self.role.as_ref().map(fact),
            "wallet10302":self.wallet_packet.as_ref().map(fact),
            "clock1199":self.clock.as_ref().filter(|packet|packet.command==1199).map(fact),
            "clock10102":self.clock.as_ref().filter(|packet|packet.command==10102).map(fact),
            "equipment":self.bag.as_ref().map(|bag|json!({
                "requestCursor":bag.request_cursor(),"endCursor":bag.end_cursor(),
                "volume":bag.header().volume(),"openTimes":bag.header().open_times(),
                "instances":bag.instances(),"completeness":"QuietWindowOnly",
                "complete":false
            })),
            "orderedRoots":self.prefix.iter().map(|reply|json!({
                "ticket":reply.ticket.operation.to_string(),"ordinal":reply.ticket.ordinal,
                "root":reply.ticket.root.id,"num":1,"requestCursor":reply.ticket.before,
                "reply":fact(&reply.packet),"nativeType":reply.status,"ready":reply.ready,
                "capacity":reply.capacity,"batchCoin":reply.batch_coin,
                "configuredSingleCoin":reply.ticket.root.coin
            })).collect::<Vec<_>>(),
            "selectedRoot":self.prefix.last().filter(|reply|reply.ready).map(|reply|reply.ticket.root.id),
            "materialWitness":self.material.as_ref().map(MaterialWitness::evidence),
            "retainedFrames":self.history.iter().map(fact).collect::<Vec<_>>(),
            "readOnly":true,"confirmedItems":0,"inventoryCompleteness":"QuietWindowOnly",
            "allocationAuthority":false,"mutationAuthorized":false,
            "settlementAuthorized":false,"anotherAttemptAuthorized":false
        })
    }
}

#[cfg(test)]
#[path = "equipment_native_tests.rs"]
mod tests;
