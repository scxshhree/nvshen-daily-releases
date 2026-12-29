//! Pure native recruit cleanup observations and deterministic selection.
//! No request sender, deletion authority, journal settlement, or completeness flag.
use crate::{assets::SessionNonce, codec::Codec, economic_resources::complete_native_packet, transport::Packet};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[path = "native_roster.rs"]
mod native_roster;
pub(crate) use native_roster::{NativeRosterObservation, SolicitedDetail, OwnedRowSource, RosterSources};

const CONTRACT: &str = include_str!("../../../../data/recruit-protection-contract.json");
type Result<T> = std::result::Result<T, ProtectionError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProtectionError {
    Contract,
    NativePacket,
    ActorChanged,
    InvalidWindow,
    Interrupted,
    Bound,
    Sequence,
    MissingDomain(Domain),
    DuplicateDomain(Domain),
    UnexpectedRelevant(u16),
    Malformed(&'static str),
    Duplicate(&'static str),
    UnknownTemplate(u32),
    NonOwnedReference { domain: Domain, id: u32 },
    ConflictingRoster,
    StaleSnapshot,
    InvalidPendingSlots,
    MissingNativeDetail(u32),
    UnexpectedNativeDetail(u32),
}

impl std::fmt::Display for ProtectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}
impl std::error::Error for ProtectionError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Domain {
    Access,
    OwnedRoster,
    MainArenaTeam,
    EliteNormal,
    EliteKing,
    CrossDefense,
    PeakDefense,
    Resonance,
    Love,
}

impl Domain {
    fn accepts(self, command: u16) -> bool {
        match self {
            Self::Access => matches!(command, 10301 | 10905),
            Self::OwnedRoster => command == 11000,
            Self::MainArenaTeam => command == 11213,
            Self::EliteNormal | Self::EliteKing => command == 24920,
            Self::CrossDefense => command == 25605,
            Self::PeakDefense => command == 27726,
            Self::Resonance => command == 26425,
            Self::Love => command == 10353,
        }
    }

    fn feature(self) -> Option<Feature> {
        match self {
            Self::EliteNormal | Self::EliteKing => Some(Feature::Elite),
            Self::CrossDefense => Some(Feature::CrossDefense),
            Self::PeakDefense => Some(Feature::PeakDefense),
            _ => None,
        }
    }
}

const REQUIRED: [Domain; 8] = [
    Domain::OwnedRoster,
    Domain::MainArenaTeam,
    Domain::EliteNormal,
    Domain::EliteKing,
    Domain::CrossDefense,
    Domain::PeakDefense,
    Domain::Resonance,
    Domain::Love,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Feature {
    Elite,
    CrossDefense,
    PeakDefense,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActorIdentity {
    rid: u32,
    srv_id: String,
    session_nonce: SessionNonce,
    source_revision: String,
}

impl ActorIdentity {
    pub(crate) fn new(
        rid: u32,
        srv_id: &str,
        session_nonce: SessionNonce,
        source_revision: &str,
    ) -> Result<Self> {
        if rid == 0 || srv_id.is_empty() || srv_id.len() > 256
            || source_revision.is_empty() || source_revision.len() > 256
        {
            return Err(ProtectionError::ActorChanged);
        }
        Ok(Self { rid, srv_id: srv_id.into(), session_nonce, source_revision: source_revision.into() })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActorCursor {
    pub(crate) actor: ActorIdentity,
    pub(crate) sequence: u64,
    pub(crate) observed_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowEnd {
    ObservedQuiet,
    Deadline,
    Interrupted,
}

/// Measurements retained by the original transport actor, never deserialized from UI JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowBoundary {
    pub(crate) request_floor: u64,
    pub(crate) through_sequence: u64,
    pub(crate) requested_at_ms: u64,
    pub(crate) last_packet_at_ms: u64,
    pub(crate) observed_until_ms: u64,
    pub(crate) buffered_bytes: usize,
    pub(crate) end: WindowEnd,
}

#[derive(Clone, Debug)]
pub(crate) struct ObservedWindow {
    pub(crate) domain: Domain,
    pub(crate) actor: ActorIdentity,
    pub(crate) boundary: WindowBoundary,
    /// Entire consecutive receive interval, including unrelated native packets.
    pub(crate) packets: Vec<Packet>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Template {
    camp: u8,
    initial_star: u8,
    maximum_star: u8,
    sp: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ProtectionContract {
    revision: String,
    templates: BTreeMap<u32, Template>,
    layouts: BTreeMap<u8, BTreeSet<u8>>,
    contribution_positions: BTreeSet<u32>,
    resonance_slot_maximum: u32,
    love_positions: BTreeSet<u32>,
    gates: BTreeMap<Feature, (u16, u16)>,
    bounds: ObservationBounds,
}

#[derive(Clone, Debug)]
struct ObservationBounds {
    max_roster_groups: usize,
    max_owned_rows: usize,
    max_aggregate_bytes: usize,
    max_window_packets: usize,
    max_window_ms: u64,
    min_quiet_ms: u64,
}

impl ProtectionContract {
    pub(crate) fn bundled() -> Result<Self> {
        Self::parse(CONTRACT)
    }

    fn parse(raw: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(raw).map_err(|_| ProtectionError::Contract)?;
        let root = object(&value)?;
        if number(root, "schema")? != 1
            || root.get("templates_columns") != Some(&serde_json::json!([
                "bid", "camp", "initial_star", "maximum_star"
            ]))
        {
            return Err(ProtectionError::Contract);
        }
        let revision = text(root, "revision")?.to_owned();
        let policy = child(root, "policy")?;
        if number(policy, "keep_eligible_per_camp")? != 10
            || number(policy, "max_batch")? != 15 || number(policy, "max_quick_star")? != 3
            || text(policy, "equipment_scope")? != "ordinary-eqms-and-artifacts-only"
            || policy.get("protect_resonance_contributors") != Some(&Value::Bool(true))
        {
            return Err(ProtectionError::Contract);
        }
        let mut templates = BTreeMap::new();
        for value in array(root, "templates")? {
            let tuple = value.as_array().filter(|v| v.len() == 4).ok_or(ProtectionError::Contract)?;
            let bid = value_u32(&tuple[0])?;
            let camp = u8::try_from(value_u32(&tuple[1])?).map_err(|_| ProtectionError::Contract)?;
            let initial_star = u8::try_from(value_u32(&tuple[2])?).map_err(|_| ProtectionError::Contract)?;
            let maximum_star = u8::try_from(value_u32(&tuple[3])?).map_err(|_| ProtectionError::Contract)?;
            if bid == 0 || !(1..=5).contains(&camp) || !(1..=5).contains(&initial_star)
                || maximum_star < initial_star || maximum_star > 13
                || templates.insert(bid, Template { camp, initial_star, maximum_star, sp: false }).is_some()
            {
                return Err(ProtectionError::Contract);
            }
        }
        let mut sp_ids = BTreeSet::new();
        for value in array(root, "sp_templates")? {
            let bid = value_u32(value)?;
            if !sp_ids.insert(bid) { return Err(ProtectionError::Contract); }
            templates.get_mut(&bid).ok_or(ProtectionError::Contract)?.sp = true;
        }
        let mut layouts = BTreeMap::new();
        for value in array(root, "formation_layouts")? {
            let row = object(value)?;
            let id = small(row, "id")?;
            let slots = positive_set(array(row, "positions")?)?;
            let boards = positive_set(array(row, "board_positions")?)?;
            if id == 0 || slots.is_empty() || slots.len() > 6 || slots.len() != boards.len()
                || boards.iter().any(|p| *p > 9)
                || slots.iter().copied().ne(1..=u32::try_from(slots.len()).map_err(|_| ProtectionError::Contract)?)
            {
                return Err(ProtectionError::Contract);
            }
            let slots = slots.into_iter().map(|p| u8::try_from(p).map_err(|_| ProtectionError::Contract))
                .collect::<Result<BTreeSet<_>>>()?;
            if layouts.insert(id, slots).is_some() { return Err(ProtectionError::Contract); }
        }
        let contribution_positions = positive_set(array(root, "resonance_contribution_positions")?)?;
        let love_positions = positive_set(array(root, "love_binding_positions")?)?;
        let resonance_slot_maximum = number(root, "resonance_slot_maximum")?;
        let level_gates = child(root, "feature_level_gates")?;
        let mut gates = BTreeMap::new();
        for (feature, name) in [(Feature::Elite, "elite"), (Feature::CrossDefense, "cross_defense"), (Feature::PeakDefense, "peak_defense")] {
            let row = child(level_gates, name)?;
            gates.insert(feature, (medium(row, "personal")?, medium(row, "world")?));
        }
        let bounds = child(root, "observation_bounds")?;
        let bounds = ObservationBounds {
            max_roster_groups: size(bounds, "max_roster_groups")?,
            max_owned_rows: size(bounds, "max_owned_rows")?,
            max_aggregate_bytes: size(bounds, "max_aggregate_bytes")?,
            max_window_packets: size(bounds, "max_window_packets")?,
            max_window_ms: u64::from(number(bounds, "max_window_ms")?),
            min_quiet_ms: u64::from(number(bounds, "min_quiet_ms")?),
        };
        if templates.is_empty() || layouts.is_empty() || contribution_positions.is_empty()
            || love_positions.is_empty() || resonance_slot_maximum == 0
            || bounds.max_roster_groups == 0 || bounds.max_roster_groups > 64
            || bounds.max_owned_rows == 0 || bounds.max_owned_rows > usize::from(u16::MAX)
            || bounds.max_aggregate_bytes == 0 || bounds.max_aggregate_bytes > 16 * 1024 * 1024
            || bounds.max_window_packets == 0 || bounds.max_window_packets > 4096
            || bounds.max_window_ms == 0 || bounds.max_window_ms > 15000
            || bounds.min_quiet_ms < 250 || bounds.min_quiet_ms >= bounds.max_window_ms
        {
            return Err(ProtectionError::Contract);
        }
        Ok(Self { revision, templates, layouts, contribution_positions, resonance_slot_maximum, love_positions, gates, bounds })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ProtectionReason {
    OutsideQuickStars(u8),
    TemplateStarMismatch { observed: u8, initial: u8, maximum: u8 },
    WireLock { lock_type: u32, value: u8 },
    Empowered(u32),
    ResonantLevel(u32),
    ResonantBreakLevel(u32),
    SpTemplate(u32),
    SpBoundTo(u32),
    SpReferencedBy(u32),
    OrdinaryEquipment { id: u32, slot: u32 },
    Artifact { id: u32, position: u8 },
    Formation { domain: Domain, mode: u8, order: u8, position: u8 },
    ResonanceSlot(u32),
    ResonanceContributor(u32),
    LoveBinding { template_bid: u32, position: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnedPartner {
    pub(crate) instance_id: u32,
    pub(crate) template_bid: u32,
    pub(crate) star: u8,
    pub(crate) camp: u8,
    pub(crate) template_initial_star: u8,
    pub(crate) template_maximum_star: u8,
    pub(crate) locks: BTreeMap<u32, u8>,
    pub(crate) end_time: u32,
    pub(crate) resonate_lev: u32,
    pub(crate) resonate_break_lev: u32,
    pub(crate) sp_bind: u32,
    /// Original full 11000 row or original 11025 base row; never a merged synthetic wire row.
    pub(crate) raw: Value,
    pub(crate) source: OwnedRowSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DomainCoverage {
    Observed { from_sequence: u64, through_sequence: u64 },
    /// Derived only from fresh original-owned 10301 and 10905, never a season state.
    SourceFeatureNotUnlocked { feature: Feature, personal_level: u16, world_level: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoundedCollectionEvidence {
    pub(crate) from_sequence: u64,
    pub(crate) through_sequence: u64,
    pub(crate) roster_group_sequences: Vec<u64>,
    pub(crate) roster_sort_types: Vec<u8>,
    pub(crate) packet_count: usize,
    pub(crate) aggregate_bytes: usize,
    pub(crate) window_count: usize,
    /// Actor observation, not a server roster total, query terminal token, or permit.
    pub(crate) quiet_ms_by_domain: BTreeMap<Domain, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProtectionSnapshot {
    actor: ActorIdentity,
    cursor: u64,
    observed_at_ms: u64,
    maximum_age_ms: u64,
    pub(crate) contract_revision: String,
    pub(crate) capacity: u32,
    pub(crate) buy_count: u8,
    pub(crate) owned: BTreeMap<u32, OwnedPartner>,
    pub(crate) reasons: BTreeMap<u32, BTreeSet<ProtectionReason>>,
    pub(crate) coverage: BTreeMap<Domain, DomainCoverage>,
    pub(crate) evidence: BoundedCollectionEvidence,
    /// Original native packets and typed row joins, including both split-route sources.
    pub(crate) roster_sources: RosterSources,
}

struct ParsedWindow<'a> {
    rows: Vec<(u64, &'a Value)>,
    packets: &'a [Packet],
    bytes: usize,
    quiet_ms: u64,
}

impl ProtectionSnapshot {
    pub(crate) fn observe(
        codec: &Codec,
        contract: &ProtectionContract,
        original: &ActorCursor,
        current: &ActorCursor,
        windows: &[ObservedWindow],
    ) -> Result<Self> {
        Self::observe_route(codec, contract, original, current, windows, None)
    }

    /// Pure split-route facts only. The transport must retain actual send/Actor custody.
    pub(crate) fn observe_native_roster(
        codec: &Codec,
        contract: &ProtectionContract,
        original: &ActorCursor,
        current: &ActorCursor,
        windows: &[ObservedWindow],
        details: &[SolicitedDetail],
    ) -> Result<Self> {
        Self::observe_route(codec, contract, original, current, windows, Some(details))
    }

    fn observe_route(
        codec: &Codec,
        contract: &ProtectionContract,
        original: &ActorCursor,
        current: &ActorCursor,
        windows: &[ObservedWindow],
        details: Option<&[SolicitedDetail]>,
    ) -> Result<Self> {
        if original.actor != current.actor { return Err(ProtectionError::ActorChanged); }
        if windows.is_empty() || windows.len() > REQUIRED.len() + 1 { return Err(ProtectionError::Bound); }
        let canonical = Codec::bundled().map_err(|_| ProtectionError::NativePacket)?;
        for command in [11000,11213,24920,25605,27726,26425,10353,10301,10905] {
            let key = command.to_string();
            let actual = codec.schema.recv.get(&key).ok_or(ProtectionError::NativePacket)?;
            let expected = canonical.schema.recv.get(&key).ok_or(ProtectionError::NativePacket)?;
            if actual != expected
            {
                return Err(ProtectionError::NativePacket);
            }
        }
        if details.is_some() { native_roster::validate_schemas(codec)?; }
        let mut parsed = BTreeMap::new();
        let mut cursor = original.sequence;
        let mut all_bytes = 0usize;
        let mut packet_count = 0usize;
        let mut coverage = BTreeMap::new();
        let mut quiet_ms_by_domain = BTreeMap::new();
        let mut previous_observed_until = Some(original.observed_at_ms);
        for window in windows {
            if window.actor != original.actor { return Err(ProtectionError::ActorChanged); }
            if window.boundary.request_floor != cursor { return Err(ProtectionError::Sequence); }
            if previous_observed_until.is_some_and(|at| window.boundary.requested_at_ms < at) {
                return Err(ProtectionError::InvalidWindow);
            }
            let data = parse_window(&canonical, window, &contract.bounds, details.is_some())?;
            previous_observed_until = Some(window.boundary.observed_until_ms);
            all_bytes = all_bytes.checked_add(data.bytes).ok_or(ProtectionError::Bound)?;
            packet_count = packet_count.checked_add(window.packets.len()).ok_or(ProtectionError::Bound)?;
            if all_bytes > contract.bounds.max_aggregate_bytes { return Err(ProtectionError::Bound); }
            cursor = window.boundary.through_sequence;
            coverage.insert(window.domain, DomainCoverage::Observed {
                from_sequence: window.boundary.request_floor,
                through_sequence: cursor,
            });
            quiet_ms_by_domain.insert(window.domain, data.quiet_ms);
            if parsed.insert(window.domain, data).is_some() { return Err(ProtectionError::DuplicateDomain(window.domain)); }
        }
        let final_at = previous_observed_until.ok_or(ProtectionError::InvalidWindow)?;
        if cursor != current.sequence || current.observed_at_ms < final_at
            || current.observed_at_ms - final_at > contract.bounds.max_window_ms
        {
            return Err(ProtectionError::StaleSnapshot);
        }
        let access = parsed.get(&Domain::Access).map(|w| parse_access(w, &original.actor)).transpose()?;
        for domain in REQUIRED {
            if parsed.contains_key(&domain) { continue; }
            let unavailable = domain.feature().and_then(|feature| {
                let (personal, world) = access?;
                let (need_personal, need_world) = *contract.gates.get(&feature)?;
                (personal < need_personal || world < need_world).then_some(
                    DomainCoverage::SourceFeatureNotUnlocked { feature, personal_level: personal, world_level: world }
                )
            });
            match unavailable {
                Some(evidence) => { coverage.insert(domain, evidence); }
                None => return Err(ProtectionError::MissingDomain(domain)),
            }
        }
        let roster = parsed.get(&Domain::OwnedRoster).ok_or(ProtectionError::MissingDomain(Domain::OwnedRoster))?;
        let mut snapshot = Self {
            actor: original.actor.clone(), cursor,
            observed_at_ms: final_at, maximum_age_ms: contract.bounds.max_window_ms,
            contract_revision: contract.revision.clone(), capacity: 0, buy_count: 0,
            owned: BTreeMap::new(), reasons: BTreeMap::new(), coverage,
            roster_sources: RosterSources::Legacy(Vec::new()),
            evidence: BoundedCollectionEvidence {
                from_sequence: original.sequence, through_sequence: cursor,
                roster_group_sequences: Vec::new(), roster_sort_types: Vec::new(),
                packet_count, aggregate_bytes: all_bytes, window_count: windows.len(), quiet_ms_by_domain,
            },
        };
        match details {
            Some(requests) => snapshot.parse_native_roster(contract, roster, requests)?,
            None => snapshot.parse_roster(contract, roster)?,
        }
        if let Some(access)=parsed.get(&Domain::Access) {
            for push in access.packets.iter().chain(roster.packets.iter()).filter(|p|p.command==11007) {
                if push.sequence>=roster.packets.iter().find(|p|p.command==11025).ok_or(ProtectionError::Sequence)?.sequence {
                    return Err(ProtectionError::Sequence);
                }
                let value=complete_native_packet(codec,push).map_err(|_|ProtectionError::NativePacket)?;
                let mut seen=BTreeSet::new();
                for row in array(object(value)?,"ref_partners")? {
                    let id=positive(object(row)?,"partner_id")?;
                    if !seen.insert(id) || !snapshot.owned.contains_key(&id) {
                        return Err(ProtectionError::UnexpectedRelevant(11007));
                    }
                }
            }
        }
        for (domain, window) in &parsed {
            if matches!(domain, Domain::Access | Domain::OwnedRoster) { continue; }
            if window.rows.len() != 1 { return Err(ProtectionError::DuplicateDomain(*domain)); }
            let (_, value) = window.rows[0];
            match domain {
                Domain::MainArenaTeam => snapshot.parse_main(contract, value)?,
                Domain::EliteNormal => snapshot.parse_ordered(contract, *domain, value, Some(1))?,
                Domain::EliteKing => snapshot.parse_ordered(contract, *domain, value, Some(2))?,
                Domain::CrossDefense => snapshot.parse_ordered(contract, *domain, value, Some(2))?,
                Domain::PeakDefense => snapshot.parse_ordered(contract, *domain, value, None)?,
                Domain::Resonance => snapshot.parse_resonance(contract, value)?,
                Domain::Love => snapshot.parse_love(contract, value)?,
                _ => return Err(ProtectionError::Malformed("unexpected domain")),
            }
        }
        // SP references are owned-instance IDs, including the non-SP side of a binding.
        let bindings = snapshot.owned.values().filter(|p| p.sp_bind > 0)
            .map(|p| (p.instance_id, p.sp_bind)).collect::<Vec<_>>();
        for (owner, target) in bindings {
            if owner == target { return Err(ProtectionError::Malformed("self SP binding")); }
            snapshot.protect(target, Domain::OwnedRoster, ProtectionReason::SpReferencedBy(owner))?;
        }
        Ok(snapshot)
    }

    fn parse_roster(&mut self, contract: &ProtectionContract, window: &ParsedWindow<'_>) -> Result<()> {
        if window.rows.is_empty() || window.rows.len() > contract.bounds.max_roster_groups {
            return Err(ProtectionError::Bound);
        }
        self.roster_sources = RosterSources::legacy(window.packets);
        let mut header = None;
        let mut artifact_ids = BTreeSet::new();
        for (sequence, value) in &window.rows {
            let root = object(value)?;
            let cap = number(root, "num")?;
            let buy = small(root, "buy_num")?;
            if cap == 0 || header.is_some_and(|h| h != (cap, buy)) {
                return Err(ProtectionError::ConflictingRoster);
            }
            header = Some((cap, buy));
            self.evidence.roster_group_sequences.push(*sequence);
            // sort_type is retained, not interpreted as a final-group marker.
            self.evidence.roster_sort_types.push(small(root, "sort_type")?);
            for (row_index, value) in array(root, "partners")?.iter().enumerate() {
                self.parse_owned_row(contract, value, value, OwnedRowSource::Legacy {
                    sequence: *sequence, row_index,
                }, &mut artifact_ids)?;
                if self.owned.len() > contract.bounds.max_owned_rows || u64::try_from(self.owned.len()).map_err(|_| ProtectionError::Bound)? > u64::from(cap) {
                    return Err(ProtectionError::Bound);
                }
            }
        }
        (self.capacity, self.buy_count) = header.ok_or(ProtectionError::ConflictingRoster)?;
        Ok(())
    }

    fn parse_native_roster(&mut self, contract: &ProtectionContract, window: &ParsedWindow<'_>, requests: &[SolicitedDetail]) -> Result<()> {
        let native = NativeRosterObservation::parse(window, requests, &contract.bounds)?;
        self.capacity = native.capacity;
        self.buy_count = native.buy_count;
        self.evidence.roster_group_sequences = native.group_sequences.clone();
        self.evidence.roster_sort_types = native.sort_types.clone();
        let mut artifact_ids = BTreeSet::new();
        for (id, joined) in &native.rows {
            let (base, detail) = native.rows_for(*id)?;
            self.parse_owned_row(contract, base, detail, OwnedRowSource::NativeJoined(joined.clone()),
                &mut artifact_ids)?;
        }
        self.roster_sources = RosterSources::Native(native);
        Ok(())
    }

    fn parse_owned_row(&mut self, contract: &ProtectionContract, value: &Value, equipment: &Value,
        source: OwnedRowSource, artifact_ids: &mut BTreeSet<u32>) -> Result<()> {
                let row = object(value)?;
                let equipment = object(equipment)?;
                let id = positive(row, "partner_id")?;
                let bid = positive(row, "bid")?;
                let template = contract.templates.get(&bid).ok_or(ProtectionError::UnknownTemplate(bid))?;
                let star = small(row, "star")?;
                let end_time = number(row, "end_time")?;
                let resonate_lev = number(row, "resonate_lev")?;
                let resonate_break_lev = number(row, "resonate_break_lev")?;
                let sp_bind = number(row, "sp_bind")?;
                let mut reasons = BTreeSet::new();
                if !(1..=3).contains(&star) { reasons.insert(ProtectionReason::OutsideQuickStars(star)); }
                if star < template.initial_star || star > template.maximum_star {
                    reasons.insert(ProtectionReason::TemplateStarMismatch {
                        observed: star, initial: template.initial_star, maximum: template.maximum_star,
                    });
                }
                if end_time > 0 { reasons.insert(ProtectionReason::Empowered(end_time)); }
                if resonate_lev > 0 { reasons.insert(ProtectionReason::ResonantLevel(resonate_lev)); }
                if resonate_break_lev > 0 { reasons.insert(ProtectionReason::ResonantBreakLevel(resonate_break_lev)); }
                if template.sp { reasons.insert(ProtectionReason::SpTemplate(bid)); }
                if sp_bind > 0 { reasons.insert(ProtectionReason::SpBoundTo(sp_bind)); }
                let mut locks = BTreeMap::new();
                for value in array(row, "is_lock")? {
                    let lock = object(value)?;
                    let kind = positive(lock, "lock_type")?;
                    let value = small(lock, "is_lock")?;
                    if locks.insert(kind, value).is_some() { return Err(ProtectionError::Duplicate("wire lock type")); }
                    if value > 0 { reasons.insert(ProtectionReason::WireLock { lock_type: kind, value }); }
                }
                // Ordinary equipment belongs to a partner's own slot map.
                // A different partner may have an item with the same local ID.
                let mut equipment_ids = BTreeSet::new();
                let mut slots = BTreeSet::new();
                for value in array(equipment, "eqms")? {
                    let eqm = object(value)?;
                    let id = positive(eqm, "id")?;
                    let slot = positive(eqm, "type")?;
                    positive(eqm, "base_id")?;
                    if !equipment_ids.insert(id) { return Err(ProtectionError::Duplicate("partner equipment ID")); }
                    if !slots.insert(slot) { return Err(ProtectionError::Duplicate("partner equipment slot")); }
                    reasons.insert(ProtectionReason::OrdinaryEquipment { id, slot });
                }
                let mut slots = BTreeSet::new();
                for value in array(equipment, "artifacts")? {
                    let artifact = object(value)?;
                    let id = positive(artifact, "id")?;
                    let position = small(artifact, "artifact_pos")?;
                    positive(artifact, "base_id")?;
                    number(artifact, "enchant")?;
                    if position == 0 || !artifact_ids.insert(id) || !slots.insert(position) { return Err(ProtectionError::Duplicate("artifact ID or slot")); }
                    parse_attribute_pairs(artifact, "attr", "attr_id", "attr_val")?;
                    parse_attribute_pairs(artifact, "extra_attr", "attr_id", "attr_val")?;
                    parse_attribute_pairs(artifact, "extra", "extra_k", "extra_v")?;
                    reasons.insert(ProtectionReason::Artifact { id, position });
                }
                // The split native schemas do not carry dower_skill at all.
                if matches!(&source, OwnedRowSource::Legacy { .. }) {
                    parse_attribute_pairs(row, "dower_skill", "pos", "skill_id")?;
                }
                let partner = OwnedPartner {
                    instance_id: id, template_bid: bid, star, camp: template.camp,
                    template_initial_star: template.initial_star, template_maximum_star: template.maximum_star,
                    locks, end_time, resonate_lev, resonate_break_lev, sp_bind, raw: value.clone(), source,
                };
                if self.owned.insert(id, partner).is_some() { return Err(ProtectionError::Duplicate("owned instance")); }
                self.reasons.insert(id, reasons);
        Ok(())
    }

    fn protect(&mut self, id: u32, domain: Domain, reason: ProtectionReason) -> Result<()> {
        self.reasons.get_mut(&id).ok_or(ProtectionError::NonOwnedReference { domain, id })?.insert(reason);
        Ok(())
    }

    fn parse_main(&mut self, contract: &ProtectionContract, value: &Value) -> Result<()> {
        let mut modes = BTreeSet::new();
        for row in array(object(value)?, "info")? {
            let row = object(row)?;
            let mode = small(row, "type")?;
            if ![0, 1, 28].contains(&mode) || !modes.insert(mode) {
                return Err(ProtectionError::Duplicate("11213 mode"));
            }
            self.parse_formation(contract, row, FormationOrigin { domain: Domain::MainArenaTeam, mode, order: 1 }, &mut BTreeSet::new())?;
        }
        if modes != BTreeSet::from([0, 1, 28]) { return Err(ProtectionError::MissingDomain(Domain::MainArenaTeam)); }
        Ok(())
    }

    fn parse_ordered(&mut self, contract: &ProtectionContract, domain: Domain, value: &Value, expected_type: Option<u8>) -> Result<()> {
        let root = object(value)?;
        if let Some(expected) = expected_type {
            if small(root, "type")? != expected { return Err(ProtectionError::Malformed("formation response type")); }
        }
        let mode = match domain {
            Domain::EliteNormal => 93, Domain::EliteKing => 99,
            Domain::CrossDefense => 20, Domain::PeakDefense => 95,
            _ => return Err(ProtectionError::Malformed("ordered formation domain")),
        };
        let mut orders = BTreeSet::new();
        let mut all_ids = BTreeSet::new();
        for value in array(root, "formations")? {
            let row = object(value)?;
            let order = small(row, "order")?;
            if order == 0 || !orders.insert(order) { return Err(ProtectionError::Duplicate("formation order")); }
            if domain == Domain::CrossDefense && small(row, "is_hidden")? > 1 { return Err(ProtectionError::Malformed("hidden flag")); }
            self.parse_formation(contract, row, FormationOrigin { domain, mode, order }, &mut all_ids)?;
        }
        Ok(())
    }

    fn parse_formation(&mut self, contract: &ProtectionContract, row: &Map<String, Value>, origin: FormationOrigin, all_ids: &mut BTreeSet<u32>) -> Result<()> {
        let FormationOrigin { domain, mode, order } = origin;
        let layout = small(row, "formation_type")?;
        let positions = contract.layouts.get(&layout).ok_or(ProtectionError::Malformed("undefined formation layout"))?;
        number(row, "hallows_id")?;
        let mut seen = BTreeSet::new();
        for value in array(row, "pos_info")? {
            let row = object(value)?;
            let position = small(row, "pos")?;
            let id = number(row, "id")?;
            if !positions.contains(&position) || !seen.insert(position) { return Err(ProtectionError::Duplicate("formation position")); }
            if id == 0 { continue; }
            if !all_ids.insert(id) { return Err(ProtectionError::Duplicate("formation instance")); }
            self.protect(id, domain, ProtectionReason::Formation { domain, mode, order, position })?;
        }
        Ok(())
    }

    fn parse_resonance(&mut self, contract: &ProtectionContract, value: &Value) -> Result<()> {
        let root = object(value)?;
        for key in ["lev", "gold_count", "item_count", "max_cystal_lev"] { number(root, key)?; }
        if small(root, "is_break")? > 1 { return Err(ProtectionError::Malformed("crystal break flag")); }
        for (key, contributor) in [("con_list", true), ("res_list", false)] {
            let mut positions = BTreeSet::new();
            let mut ids = BTreeSet::new();
            for value in array(root, key)? {
                let row = object(value)?;
                let position = positive(row, "pos")?;
                let id = number(row, "id")?;
                // The native expansion table contains 29 purchases after the
                // initial slot. Protect their occupants just like the first 20.
                let valid = if contributor { contract.contribution_positions.contains(&position) }
                    else { position <= contract.resonance_slot_maximum.max(30) };
                if !valid {return Err(ProtectionError::Malformed("resonance position"));}
                if !positions.insert(position) {return Err(ProtectionError::Duplicate("resonance position"));}
                if !contributor { number(row, "cool_time")?; }
                if id == 0 { continue; }
                if !ids.insert(id) { return Err(ProtectionError::Duplicate("resonance instance")); }
                let reason = if contributor { ProtectionReason::ResonanceContributor(position) }
                    else { ProtectionReason::ResonanceSlot(position) };
                self.protect(id, Domain::Resonance, reason)?;
            }
        }
        Ok(())
    }

    fn parse_love(&mut self, contract: &ProtectionContract, value: &Value) -> Result<()> {
        let mut templates = BTreeSet::new();
        for value in array(object(value)?, "partnerlist")? {
            let row = object(value)?;
            let bid = positive(row, "partnerid")?;
            if !contract.templates.contains_key(&bid) { return Err(ProtectionError::UnknownTemplate(bid)); }
            if !templates.insert(bid) { return Err(ProtectionError::Duplicate("love template")); }
            number(row, "cur_unlock_point")?;
            let mut positions = BTreeSet::new();
            // Native reverse mapping permits the same instance under different love templates.
            let mut bound_instances = BTreeSet::new();
            for value in array(row, "bind_list")? {
                let row = object(value)?;
                let position = positive(row, "bind_pos")?;
                let id = number(row, "bind_id")?;
                if !contract.love_positions.contains(&position) || !positions.insert(position) { return Err(ProtectionError::Duplicate("love binding position")); }
                if id == 0 { continue; }
                if !bound_instances.insert(id) { return Err(ProtectionError::Duplicate("love bound instance")); }
                self.protect(id, Domain::Love, ProtectionReason::LoveBinding { template_bid: bid, position })?;
            }
        }
        Ok(())
    }

    /// Pure proposal only. Actor revalidation, preview, execution and receipts are separate.
    pub(crate) fn select_for_slots(&self, current: &ActorCursor, pending_slots: u32) -> Result<SelectionAnalysis> {
        if current.actor != self.actor || current.sequence != self.cursor
            || current.observed_at_ms < self.observed_at_ms
            || current.observed_at_ms - self.observed_at_ms > self.maximum_age_ms
        {
            return Err(ProtectionError::StaleSnapshot);
        }
        if pending_slots == 0 || pending_slots > self.capacity || pending_slots > u32::from(u16::MAX) {
            return Err(ProtectionError::InvalidPendingSlots);
        }
        let occupied = u32::try_from(self.owned.len()).map_err(|_| ProtectionError::Bound)?;
        let free = self.capacity.checked_sub(occupied).ok_or(ProtectionError::ConflictingRoster)?;
        let needed = pending_slots.saturating_sub(free);
        if needed == 0 { return Ok(SelectionAnalysis::EnoughSpace { free_slots: free }); }
        let mut candidates = self.owned.values().filter(|p| self.reasons.get(&p.instance_id).is_some_and(BTreeSet::is_empty))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|p| (p.star, p.instance_id));
        let mut counts = BTreeMap::<u8, usize>::new();
        for partner in &candidates { *counts.entry(partner.camp).or_default() += 1; }
        let available = counts.values().map(|n| n.saturating_sub(10)).sum::<usize>();
        if available < usize::try_from(needed).map_err(|_| ProtectionError::Bound)? {
            return Ok(SelectionAnalysis::InsufficientEligible { free_slots: free, additional_slots_needed: needed, safely_removable: available });
        }
        let target = usize::try_from(needed.min(15)).map_err(|_| ProtectionError::Bound)?;
        let mut selected = Vec::with_capacity(target);
        for partner in candidates {
            let count = counts.get_mut(&partner.camp).ok_or(ProtectionError::Malformed("camp count"))?;
            if *count <= 10 { continue; }
            selected.push(partner.instance_id);
            *count -= 1;
            if selected.len() == target { break; }
        }
        let proposed_free = free.checked_add(u32::try_from(selected.len()).map_err(|_| ProtectionError::Bound)?).ok_or(ProtectionError::Bound)?;
        Ok(SelectionAnalysis::ProposedBatch {
            instance_ids: selected, free_slots_before: free, proposed_free_slots: proposed_free,
            remaining_deficit: pending_slots.saturating_sub(proposed_free), retained_eligible_per_camp: counts,
        })
    }
}

struct FormationOrigin {
    domain: Domain,
    mode: u8,
    order: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SelectionAnalysis {
    EnoughSpace { free_slots: u32 },
    InsufficientEligible { free_slots: u32, additional_slots_needed: u32, safely_removable: usize },
    ProposedBatch {
        instance_ids: Vec<u32>,
        free_slots_before: u32,
        proposed_free_slots: u32,
        remaining_deficit: u32,
        retained_eligible_per_camp: BTreeMap<u8, usize>,
    },
}

fn parse_window<'a>(codec: &Codec, window: &'a ObservedWindow, bounds: &ObservationBounds, native_roster: bool) -> Result<ParsedWindow<'a>> {
    let b = &window.boundary;
    if b.end != WindowEnd::ObservedQuiet { return Err(ProtectionError::Interrupted); }
    if b.buffered_bytes != 0 || b.requested_at_ms > b.last_packet_at_ms
        || b.last_packet_at_ms > b.observed_until_ms || b.through_sequence <= b.request_floor
        || b.observed_until_ms.saturating_sub(b.requested_at_ms) > bounds.max_window_ms
        || b.observed_until_ms.saturating_sub(b.last_packet_at_ms) < bounds.min_quiet_ms
    {
        return Err(ProtectionError::InvalidWindow);
    }
    if window.packets.is_empty() || window.packets.len() > bounds.max_window_packets { return Err(ProtectionError::Bound); }
    let mut cursor = b.request_floor;
    let mut bytes = 0usize;
    let mut rows = Vec::new();
    for packet in &window.packets {
        cursor = cursor.checked_add(1).ok_or(ProtectionError::Sequence)?;
        if packet.sequence != cursor || cursor > b.through_sequence { return Err(ProtectionError::Sequence); }
        let value = complete_native_packet(codec, packet).map_err(|_| ProtectionError::NativePacket)?;
        bytes = bytes.checked_add(packet.body.len()).ok_or(ProtectionError::Bound)?;
        if bytes > bounds.max_aggregate_bytes { return Err(ProtectionError::Bound); }
        let accepted = if native_roster && window.domain == Domain::OwnedRoster {
            matches!(packet.command, 11025 | 11026)
        } else { window.domain.accepts(packet.command) };
        if accepted {
            rows.push((packet.sequence, value));
        } else if window.domain == Domain::Access && packet.command == 10302 {
            // The Actor retains the solicited role/assets pair in this consecutive window.
        } else if native_roster && packet.command==11007 &&
            (window.domain==Domain::Access || window.domain==Domain::OwnedRoster && rows.is_empty()) {
            // Checked against the following complete roster in observe_route.
        } else if invalidates_protection(packet.command) {
            return Err(ProtectionError::UnexpectedRelevant(packet.command));
        }
    }
    if cursor != b.through_sequence { return Err(ProtectionError::Sequence); }
    if rows.is_empty() { return Err(ProtectionError::MissingDomain(window.domain)); }
    Ok(ParsedWindow { rows, packets: &window.packets, bytes, quiet_ms: b.observed_until_ms - b.last_packet_at_ms })
}

/// Native mutation/save/replacement replies invalidate, including their successful ACKs.
pub(crate) fn invalidates_protection(command: u16) -> bool {
    matches!(command,
        10301 | 10302 | 10352 | 10353 | 10905
        | 11000 | 11001 | 11002 | 11003 | 11004 | 11005 | 11006 | 11007 | 11009
        | 11010 | 11011 | 11012 | 11015 | 11017
        | 11025 | 11026 | 11029 | 11030 | 11031 | 11032 | 11033 | 11034 | 11075 | 11076
        | 11211 | 11212 | 11213 | 24900 | 24920 | 24921 | 25600 | 25604 | 25605
        | 25610 | 27220 | 27700 | 27725 | 27726
        | 26421 | 26424 | 26425 | 26426 | 26427
    )
}

fn parse_access(window: &ParsedWindow<'_>, actor: &ActorIdentity) -> Result<(u16, u16)> {
    if window.rows.len() != 2 { return Err(ProtectionError::Malformed("access read coverage")); }
    let mut personal = None;
    let mut world = None;
    for (_, value) in &window.rows {
        let row = object(value)?;
        if row.contains_key("rid") {
            if positive(row, "rid")? != actor.rid || text(row, "srv_id")? != actor.srv_id {
                return Err(ProtectionError::ActorChanged);
            }
            if personal.replace(medium(row, "lev")?).is_some() { return Err(ProtectionError::Duplicate("owned level")); }
        } else if world.replace(medium(row, "world_lev")?).is_some() { return Err(ProtectionError::Duplicate("world level")); }
    }
    let personal = personal.filter(|n| *n > 0).ok_or(ProtectionError::Malformed("owned level"))?;
    let world = world.filter(|n| *n > 0).ok_or(ProtectionError::Malformed("world level"))?;
    Ok((personal, world))
}

fn parse_attribute_pairs(root: &Map<String, Value>, key: &'static str, identity: &'static str, amount: &'static str) -> Result<()> {
    let mut seen = BTreeSet::new();
    for value in array(root, key)? {
        let row = object(value)?;
        let id = positive(row, identity)?;
        number(row, amount)?;
        if !seen.insert(id) { return Err(ProtectionError::Duplicate(key)); }
    }
    Ok(())
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value.as_object().ok_or(ProtectionError::Malformed("object"))
}
fn child<'a>(root: &'a Map<String, Value>, key: &'static str) -> Result<&'a Map<String, Value>> {
    object(root.get(key).ok_or(ProtectionError::Malformed(key))?)
}
fn array<'a>(root: &'a Map<String, Value>, key: &'static str) -> Result<&'a [Value]> {
    root.get(key).and_then(Value::as_array).map(Vec::as_slice)
        .filter(|a| a.len() <= usize::from(u16::MAX)).ok_or(ProtectionError::Malformed(key))
}
fn value_u32(value: &Value) -> Result<u32> {
    value.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or(ProtectionError::Malformed("uint32"))
}
fn number(root: &Map<String, Value>, key: &'static str) -> Result<u32> {
    value_u32(root.get(key).ok_or(ProtectionError::Malformed(key))?)
}
fn positive(root: &Map<String, Value>, key: &'static str) -> Result<u32> {
    number(root, key).and_then(|v| if v > 0 { Ok(v) } else { Err(ProtectionError::Malformed(key)) })
}
fn small(root: &Map<String, Value>, key: &'static str) -> Result<u8> {
    u8::try_from(number(root, key)?).map_err(|_| ProtectionError::Malformed(key))
}
fn medium(root: &Map<String, Value>, key: &'static str) -> Result<u16> {
    u16::try_from(number(root, key)?).map_err(|_| ProtectionError::Malformed(key))
}
fn size(root: &Map<String, Value>, key: &'static str) -> Result<usize> {
    usize::try_from(number(root, key)?).map_err(|_| ProtectionError::Malformed(key))
}
fn text<'a>(root: &'a Map<String, Value>, key: &'static str) -> Result<&'a str> {
    root.get(key).and_then(Value::as_str).filter(|v| !v.is_empty()).ok_or(ProtectionError::Malformed(key))
}
fn positive_set(values: &[Value]) -> Result<BTreeSet<u32>> {
    let mut result = BTreeSet::new();
    for value in values {
        let id = value_u32(value)?;
        if id == 0 || !result.insert(id) { return Err(ProtectionError::Contract); }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{encode_fields, Field};
    use serde_json::json;

    fn defaults(fields: &[Field]) -> Value {
        Value::Object(fields.iter().map(|field| {
            let value = match field.kind.as_str() {
                "array" => json!([]), "string" => json!(""), _ => json!(0),
            };
            (field.name.clone(), value)
        }).collect())
    }

    fn data(codec: &Codec, command: u16, patch: Value) -> Value {
        let mut value = defaults(&codec.schema.recv[&command.to_string()]);
        value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
        value
    }

    fn partner(codec: &Codec, id: u32, bid: u32, star: u8) -> Value {
        let fields = &codec.schema.recv["11000"];
        let fields = &fields.iter().find(|f| f.name == "partners").unwrap().fields;
        let mut value = defaults(fields);
        value.as_object_mut().unwrap().extend(json!({
            "partner_id": id, "bid": bid, "star": star, "lev": 1,
        }).as_object().unwrap().clone());
        value
    }

    fn packet(codec: &Codec, command: u16, sequence: u64, value: Value) -> Packet {
        let body = encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
        Packet { sequence, command, body: body.into(), data: Some(value), tail: Vec::new().into() }
    }

    fn formation(order: u8, mode: u8, positions: Vec<Value>) -> Value {
        json!({"order":order,"formation_type":mode,"pos_info":positions,"hallows_id":0})
    }

    fn main() -> Value {
        json!({"info":[
            {"type":0,"formation_type":1,"pos_info":[],"hallows_id":0},
            {"type":1,"formation_type":1,"pos_info":[],"hallows_id":0},
            {"type":28,"formation_type":1,"pos_info":[],"hallows_id":0}
        ]})
    }

    struct Input {
        codec: Codec,
        contract: ProtectionContract,
        original: ActorCursor,
        current: ActorCursor,
        windows: Vec<ObservedWindow>,
    }

    impl Input {
        fn new(rows: Vec<Value>, capacity: u32) -> Self {
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let actor = ActorIdentity::new(9, "fixture_1", SessionNonce::generate(), "original-pinned-source").unwrap();
            let frames = vec![
                (Domain::OwnedRoster, 11000, data(&codec, 11000, json!({"num":capacity,"buy_num":2,"partners":rows}))),
                (Domain::MainArenaTeam, 11213, main()),
                (Domain::EliteNormal, 24920, json!({"type":1,"formations":[]})),
                (Domain::EliteKing, 24920, json!({"type":2,"formations":[]})),
                (Domain::CrossDefense, 25605, json!({"type":2,"formations":[]})),
                (Domain::PeakDefense, 27726, json!({"formations":[]})),
                (Domain::Resonance, 26425, data(&codec, 26425, json!({"con_list":[],"res_list":[]}))),
                (Domain::Love, 10353, json!({"partnerlist":[]})),
            ];
            let mut input = Self {
                codec, contract: ProtectionContract::bundled().unwrap(),
                original: ActorCursor { actor: actor.clone(), sequence: 0, observed_at_ms:0 },
                current: ActorCursor { actor: actor.clone(), sequence: 0, observed_at_ms:0 }, windows: Vec::new(),
            };
            for (domain, command, value) in frames {
                input.windows.push(ObservedWindow {
                    domain, actor: actor.clone(),
                    boundary: WindowBoundary { request_floor:0, through_sequence:0, requested_at_ms:0,
                        last_packet_at_ms:0, observed_until_ms:0, buffered_bytes:0, end:WindowEnd::ObservedQuiet },
                    packets: vec![packet(&input.codec, command, 1, value)],
                });
            }
            input.resequence();
            input
        }

        fn lowstars(count: u32) -> Self {
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            Self::new((1..=count).map(|id| partner(&codec, id, 10101, 1)).collect(), count)
        }

        fn resequence(&mut self) {
            let mut cursor = self.original.sequence;
            for (index, window) in self.windows.iter_mut().enumerate() {
                let at = u64::try_from(index).unwrap() * 1000;
                window.boundary.request_floor = cursor;
                for packet in &mut window.packets { cursor += 1; packet.sequence = cursor; }
                window.boundary.through_sequence = cursor;
                window.boundary.requested_at_ms = at;
                window.boundary.last_packet_at_ms = at + 10;
                window.boundary.observed_until_ms = at + 300;
            }
            self.current.sequence = cursor;
            self.current.observed_at_ms = self.windows.last().map_or(0, |w| w.boundary.observed_until_ms);
        }

        fn index(&self, domain: Domain) -> usize {
            self.windows.iter().position(|w| w.domain == domain).unwrap()
        }

        fn replace(&mut self, domain: Domain, value: Value) {
            let index = self.index(domain);
            let frame = &self.windows[index].packets[0];
            self.windows[index].packets[0] = packet(&self.codec, frame.command, frame.sequence, value);
        }

        fn observe(&self) -> Result<ProtectionSnapshot> {
            ProtectionSnapshot::observe(&self.codec, &self.contract, &self.original, &self.current, &self.windows)
        }

        fn with_access(&mut self, personal: u16, world: u16) {
            let actor = self.original.actor.clone();
            let role = data(&self.codec, 10301, json!({"rid":actor.rid,"srv_id":actor.srv_id,"lev":personal}));
            self.windows.insert(0, ObservedWindow {
                domain: Domain::Access, actor,
                boundary: self.windows[0].boundary.clone(),
                packets: vec![packet(&self.codec, 10301, 1, role),
                    packet(&self.codec, 10905, 2, json!({"world_lev":world}))],
            });
            self.resequence();
        }
    }

    #[test]
    fn contract_uses_actual_template_star_sp_and_six_slot_layout_facts() {
        let contract = ProtectionContract::bundled().unwrap();
        assert_eq!(contract.templates.len(), 119);
        assert_eq!(contract.layouts.len(), 12);
        assert_eq!(contract.templates[&30402].maximum_star, 9);
        assert_eq!(contract.templates[&10101].initial_star, 1);
        assert_eq!(contract.templates.values().filter(|t| t.sp).count(), 3);
        assert!(contract.templates[&10516].sp);
        assert_eq!(contract.layouts[&1].len(), 6);
        assert_eq!(contract.layouts[&11].len(), 6);
        assert_eq!(contract.layouts[&2].len(), 5);
        assert!(!contract.layouts.contains_key(&93));
        assert!(!contract.layouts.contains_key(&99));
    }

    #[test]
    fn raw_roster_retains_all_lock_endowment_sp_equipment_and_artifact_fields() {
        let mut input = Input::lowstars(30);
        let index = input.index(Domain::OwnedRoster);
        let mut value = input.windows[index].packets[0].data.clone().unwrap();
        let rows = value["partners"].as_array_mut().unwrap();
        rows[0]["is_lock"] = json!([{"lock_type":1,"is_lock":1},{"lock_type":777,"is_lock":255}]);
        rows[1]["end_time"] = json!(1);
        rows[2]["resonate_lev"] = json!(1);
        rows[3]["resonate_break_lev"] = json!(1);
        rows[4]["sp_bind"] = json!(6);
        rows[5]["eqms"] = json!([{"id":1000,"base_id":100,"type":1}]);
        rows[6]["artifacts"] = json!([{"artifact_pos":1,"id":1001,"base_id":101,"enchant":0,
            "attr":[{"attr_id":1,"attr_val":2}],"extra_attr":[],"extra":[]}]);
        rows[7]["dower_skill"] = json!([{"pos":1,"skill_id":8}]);
        let original_row = rows[0].clone();
        input.replace(Domain::OwnedRoster, value);
        let snapshot = input.observe().unwrap();
        assert_eq!(snapshot.owned[&1].raw, original_row);
        assert_eq!(snapshot.owned[&1].locks[&777], 255);
        assert!(snapshot.reasons[&1].contains(&ProtectionReason::WireLock { lock_type:777, value:255 }));
        assert!(snapshot.reasons[&2].contains(&ProtectionReason::Empowered(1)));
        assert!(snapshot.reasons[&3].contains(&ProtectionReason::ResonantLevel(1)));
        assert!(snapshot.reasons[&4].contains(&ProtectionReason::ResonantBreakLevel(1)));
        assert!(snapshot.reasons[&5].contains(&ProtectionReason::SpBoundTo(6)));
        assert!(snapshot.reasons[&6].contains(&ProtectionReason::SpReferencedBy(5)));
        assert!(snapshot.reasons[&6].contains(&ProtectionReason::OrdinaryEquipment { id:1000,slot:1 }));
        assert!(snapshot.reasons[&7].contains(&ProtectionReason::Artifact { id:1001,position:1 }));
        assert_eq!(snapshot.owned[&8].raw["dower_skill"][0]["skill_id"], 8);
    }

    #[test]
    fn missing_raw_fields_or_mismatched_body_data_tail_refuse() {
        for key in ["is_lock", "end_time", "resonate_lev", "resonate_break_lev", "sp_bind", "eqms", "artifacts", "dower_skill"] {
            let mut input = Input::lowstars(20);
            input.windows[0].packets[0].data.as_mut().unwrap()["partners"][0].as_object_mut().unwrap().remove(key);
            assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket, "{key}");
        }
        let mut input = Input::lowstars(20);
        input.windows[0].packets[0].tail = vec![0].into();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
        input.windows[0].packets[0].tail = Vec::new().into();
        let mut body = input.windows[0].packets[0].body.to_vec();
        body.push(0);
        input.windows[0].packets[0].body = body.into();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NativePacket);
        input.windows[0].packets[0].command = 11025;
        assert!(input.observe().is_err());
    }

    #[test]
    fn every_native_order_and_sixth_slot_is_protected_including_hidden_defense() {
        let mut input = Input::lowstars(30);
        let mut main = main();
        main["info"][0]["pos_info"] = json!([{"pos":6,"id":1}]);
        main["info"][1]["pos_info"] = json!([{"pos":6,"id":2}]);
        main["info"][2]["pos_info"] = json!([{"pos":6,"id":3}]);
        input.replace(Domain::MainArenaTeam, main);
        input.replace(Domain::EliteNormal, json!({"type":1,"formations":[
            formation(3,11,vec![json!({"pos":6,"id":4})]),
            formation(1,11,vec![json!({"pos":6,"id":5})])
        ]}));
        input.replace(Domain::EliteKing, json!({"type":2,"formations":[formation(2,11,vec![json!({"pos":6,"id":6})])]}));
        let mut cross = formation(2,11,vec![json!({"pos":6,"id":7})]);
        cross["is_hidden"] = json!(1);
        input.replace(Domain::CrossDefense, json!({"type":2,"formations":[cross]}));
        input.replace(Domain::PeakDefense, json!({"formations":[formation(3,11,vec![json!({"pos":6,"id":8})])]}));
        let snapshot = input.observe().unwrap();
        for id in 1..=8 { assert!(!snapshot.reasons[&id].is_empty(), "{id}"); }
        assert!(snapshot.reasons[&4].contains(&ProtectionReason::Formation {
            domain:Domain::EliteNormal,mode:93,order:3,position:6,
        }));
        assert!(snapshot.reasons[&6].contains(&ProtectionReason::Formation {
            domain:Domain::EliteKing,mode:99,order:2,position:6,
        }));
        assert!(snapshot.reasons[&7].contains(&ProtectionReason::Formation {
            domain:Domain::CrossDefense,mode:20,order:2,position:6,
        }));
    }

    #[test]
    fn malformed_formation_types_orders_positions_ids_or_incomplete_11213_refuse() {
        let cases = [
            json!({"type":1,"formations":[formation(1,99,vec![])]}),
            json!({"type":2,"formations":[]}),
            json!({"type":1,"formations":[formation(0,1,vec![])]}),
            json!({"type":1,"formations":[formation(1,1,vec![]),formation(1,1,vec![])]}),
            json!({"type":1,"formations":[formation(1,2,vec![json!({"pos":6,"id":1})])]}),
            json!({"type":1,"formations":[formation(1,1,vec![json!({"pos":1,"id":1}),json!({"pos":1,"id":2})])]}),
            json!({"type":1,"formations":[formation(1,1,vec![json!({"pos":1,"id":1}),json!({"pos":2,"id":1})])]}),
            json!({"type":1,"formations":[formation(1,1,vec![json!({"pos":1,"id":99999})])]}),
            json!({"type":1,"formations":[formation(1,1,vec![json!({"pos":1,"id":1})]),formation(2,1,vec![json!({"pos":1,"id":1})])]}),
        ];
        for value in cases {
            let mut input = Input::lowstars(20);
            input.replace(Domain::EliteNormal, value);
            assert!(input.observe().is_err());
        }
        let mut input = Input::lowstars(20);
        let mut value = main();
        value["info"].as_array_mut().unwrap().pop();
        input.replace(Domain::MainArenaTeam, value);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::MissingDomain(Domain::MainArenaTeam));
        let mut value = main();
        value["info"][2]["type"] = json!(1);
        input.replace(Domain::MainArenaTeam, value);
        assert!(input.observe().is_err());
    }

    #[test]
    fn love_template_and_bound_instance_are_distinct_and_multiple_templates_keep_reasons() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut input = Input::new(vec![partner(&codec, 10501, 10101, 1), partner(&codec, 2, 10101, 1)], 10);
        input.replace(Domain::Love, json!({"partnerlist":[
            {"partnerid":10501,"cur_unlock_point":10000,"bind_list":[{"bind_pos":1,"bind_id":2}]},
            {"partnerid":20501,"cur_unlock_point":10000,"bind_list":[{"bind_pos":2,"bind_id":2}]}
        ]}));
        let snapshot = input.observe().unwrap();
        assert!(snapshot.reasons[&10501].is_empty());
        assert_eq!(snapshot.reasons[&2].len(), 2);
        input.replace(Domain::Love, json!({"partnerlist":[
            {"partnerid":10501,"cur_unlock_point":10000,"bind_list":[{"bind_pos":1,"bind_id":999}]}
        ]}));
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NonOwnedReference { domain:Domain::Love,id:999 });
    }

    #[test]
    fn native_resonance_empty_slots_positive_contributors_and_sp_templates_protect() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut sp = partner(&codec, 50, 10516, 5);
        sp["sp_bind"] = json!(51);
        let mut input = Input::new(vec![sp, partner(&codec, 51, 10101, 1),partner(&codec, 52, 10101, 1)], 10);
        input.replace(Domain::Resonance, data(&codec, 26425, json!({
            "con_list":[{"pos":5,"id":51}],
            "res_list":[{"pos":20,"id":52,"cool_time":0},{"pos":1,"id":0,"cool_time":99}]
        })));
        let snapshot = input.observe().unwrap();
        assert!(snapshot.reasons[&50].contains(&ProtectionReason::SpTemplate(10516)));
        assert!(snapshot.reasons[&51].contains(&ProtectionReason::SpReferencedBy(50)));
        assert!(snapshot.reasons[&51].contains(&ProtectionReason::ResonanceContributor(5)));
        assert!(snapshot.reasons[&52].contains(&ProtectionReason::ResonanceSlot(20)));
        let mut value = input.windows[0].packets[0].data.clone().unwrap();
        value["partners"][0]["sp_bind"] = json!(999);
        input.replace(Domain::OwnedRoster, value);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::NonOwnedReference { domain:Domain::OwnedRoster,id:999 });
    }

    #[test]
    fn missing_or_season_closed_features_do_not_become_unlocked_empty_domains() {
        let mut input = Input::lowstars(20);
        input.windows.retain(|w| w.domain != Domain::EliteNormal);
        input.resequence();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::MissingDomain(Domain::EliteNormal));
        let closed = data(&input.codec, 24900, json!({"state":0}));
        let index = input.index(Domain::OwnedRoster);
        input.windows[index].packets.push(packet(&input.codec, 24900, 2, closed));
        input.resequence();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::UnexpectedRelevant(24900));
    }

    #[test]
    fn not_unlocked_is_derived_from_fresh_own_level_and_world_not_a_caller_flag() {
        let mut input = Input::lowstars(20);
        input.windows.retain(|w| w.domain.feature().is_none());
        input.with_access(89, 89);
        let snapshot = input.observe().unwrap();
        assert_eq!(snapshot.coverage[&Domain::EliteNormal], DomainCoverage::SourceFeatureNotUnlocked {
            feature:Feature::Elite,personal_level:89,world_level:89,
        });
        assert!(matches!(snapshot.coverage[&Domain::CrossDefense], DomainCoverage::SourceFeatureNotUnlocked { .. }));
        let mut role = input.windows[0].packets[0].data.clone().unwrap();
        role["rid"] = json!(10);
        input.windows[0].packets[0] = packet(&input.codec,10301,1,role);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::ActorChanged);
        let mut input = Input::lowstars(20);
        input.windows.retain(|w| w.domain.feature().is_none());
        input.with_access(120, 120);
        assert_eq!(input.observe().unwrap_err(), ProtectionError::MissingDomain(Domain::EliteNormal));
    }

    #[test]
    fn original_actor_identity_receive_sequence_and_interruption_are_retained() {
        let mut input = Input::lowstars(20);
        input.current.actor.session_nonce = SessionNonce::generate();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::ActorChanged);
        input.current.actor = input.original.actor.clone();
        input.windows[0].packets[0].sequence += 1;
        assert_eq!(input.observe().unwrap_err(), ProtectionError::Sequence);
        input.resequence();
        input.windows[1].boundary.request_floor -= 1;
        assert_eq!(input.observe().unwrap_err(), ProtectionError::Sequence);
        input.resequence();
        input.windows[1].boundary.end = WindowEnd::Interrupted;
        assert_eq!(input.observe().unwrap_err(), ProtectionError::Interrupted);
        input.windows[1].boundary.end = WindowEnd::Deadline;
        assert_eq!(input.observe().unwrap_err(), ProtectionError::Interrupted);
        input.windows[1].boundary.end = WindowEnd::ObservedQuiet;
        input.windows[1].boundary.buffered_bytes = 1;
        assert_eq!(input.observe().unwrap_err(), ProtectionError::InvalidWindow);
        input.windows[1].boundary.buffered_bytes = 0;
        input.windows[1].boundary.requested_at_ms = 1;
        assert_eq!(input.observe().unwrap_err(), ProtectionError::InvalidWindow);
    }

    #[test]
    fn duplicate_domains_replies_missing_rows_and_conflicting_roster_headers_refuse() {
        let mut input = Input::lowstars(20);
        input.windows.push(input.windows[1].clone());
        input.resequence();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::DuplicateDomain(Domain::MainArenaTeam));
        let mut input = Input::lowstars(20);
        let frame = input.windows[1].packets[0].clone();
        input.windows[1].packets.push(frame);
        input.resequence();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::DuplicateDomain(Domain::MainArenaTeam));
        let mut input = Input::lowstars(20);
        let mut second = input.windows[0].packets[0].data.clone().unwrap();
        second["partners"] = json!([]);
        second["num"] = json!(21);
        input.windows[0].packets.push(packet(&input.codec,11000,2,second));
        input.resequence();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::ConflictingRoster);
    }

    #[test]
    fn bounded_multiframe_roster_accumulates_unique_owned_groups_not_capacity_as_total() {
        let mut input = Input::lowstars(20);
        let mut first = input.windows[0].packets[0].data.clone().unwrap();
        let mut second = first.clone();
        first["num"] = json!(30);
        second["num"] = json!(30);
        first["partners"].as_array_mut().unwrap().truncate(10);
        second["partners"] = json!(second["partners"].as_array().unwrap()[10..].to_vec());
        second["sort_type"] = json!(1);
        input.replace(Domain::OwnedRoster, first);
        input.windows[0].packets.push(packet(&input.codec,11000,2,second));
        input.resequence();
        let snapshot = input.observe().unwrap();
        assert_eq!(snapshot.owned.len(), 20);
        assert_eq!(snapshot.capacity, 30);
        assert_eq!(snapshot.evidence.roster_group_sequences, vec![1,2]);
        assert_eq!(snapshot.evidence.roster_sort_types, vec![0,1]);
        assert_eq!(snapshot.select_for_slots(&input.current, 10).unwrap(), SelectionAnalysis::EnoughSpace { free_slots:10 });
        let mut duplicate = input.windows[0].packets[0].data.clone().unwrap();
        duplicate["partners"].as_array_mut().unwrap().truncate(1);
        input.windows[0].packets.push(packet(&input.codec,11000,3,duplicate));
        input.resequence();
        assert_eq!(input.observe().unwrap_err(), ProtectionError::Duplicate("owned instance"));
    }

    #[test]
    fn keep_ten_counts_only_fully_eligible_per_camp_with_stable_star_instance_order() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut rows = (1..=25).map(|id| partner(&codec,id,10101,1)).collect::<Vec<_>>();
        for row in &mut rows[..5] { row["is_lock"] = json!([{"lock_type":1,"is_lock":1}]); }
        rows.extend((101..=112).map(|id| partner(&codec,id,20201,2)));
        rows.reverse();
        let input = Input::new(rows,37);
        let snapshot = input.observe().unwrap();
        match snapshot.select_for_slots(&input.current,12).unwrap() {
            SelectionAnalysis::ProposedBatch { instance_ids, retained_eligible_per_camp,remaining_deficit,.. } => {
                assert_eq!(instance_ids, (6..=15).chain(101..=102).collect::<Vec<_>>());
                assert_eq!(retained_eligible_per_camp, BTreeMap::from([(1,10),(2,10)]));
                assert_eq!(remaining_deficit, 0);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(snapshot.select_for_slots(&input.current,13).unwrap(), SelectionAnalysis::InsufficientEligible {
            free_slots:0,additional_slots_needed:13,safely_removable:12,
        });
    }

    #[test]
    fn selection_is_maximum_fifteen_and_only_enough_for_bounded_pending_slots() {
        let input = Input::lowstars(40);
        let snapshot = input.observe().unwrap();
        match snapshot.select_for_slots(&input.current,20).unwrap() {
            SelectionAnalysis::ProposedBatch { instance_ids,proposed_free_slots,remaining_deficit,.. } => {
                assert_eq!(instance_ids,(1..=15).collect::<Vec<_>>());
                assert_eq!(proposed_free_slots,15);
                assert_eq!(remaining_deficit,5);
            }
            other => panic!("{other:?}"),
        }
        match snapshot.select_for_slots(&input.current,2).unwrap() {
            SelectionAnalysis::ProposedBatch { instance_ids,.. } => assert_eq!(instance_ids,vec![1,2]),
            other => panic!("{other:?}"),
        }
        assert_eq!(snapshot.select_for_slots(&input.current,0).unwrap_err(), ProtectionError::InvalidPendingSlots);
        let mut current = input.current.clone();
        current.sequence += 1;
        assert_eq!(snapshot.select_for_slots(&current,2).unwrap_err(),ProtectionError::StaleSnapshot);
        current = input.current.clone();
        current.actor.source_revision.push_str("-changed");
        assert_eq!(snapshot.select_for_slots(&current,2).unwrap_err(),ProtectionError::StaleSnapshot);
        current = input.current.clone();
        current.observed_at_ms += 15001;
        assert_eq!(snapshot.select_for_slots(&current,2).unwrap_err(),ProtectionError::StaleSnapshot);
    }

    #[test]
    fn mercenary_and_public_ids_never_expand_the_native_owned_instance_set() {
        let mut input = Input::lowstars(20);
        let borrowed = data(&input.codec,28612,json!({"formation_type":11,"pos_info":[
            {"pos":1,"id":1,"flag":1},{"pos":2,"id":90000,"flag":1}
        ]}));
        input.windows[0].packets.push(packet(&input.codec,28612,2,borrowed));
        input.resequence();
        let snapshot = input.observe().unwrap();
        assert_eq!(snapshot.owned.len(),20);
        assert!(!snapshot.owned.contains_key(&90000));
        assert!(snapshot.reasons[&1].is_empty());
        let mut main = main();
        main["info"][0]["pos_info"] = json!([{"pos":1,"id":90000}]);
        input.replace(Domain::MainArenaTeam, main);
        assert_eq!(input.observe().unwrap_err(),ProtectionError::NonOwnedReference { domain:Domain::MainArenaTeam,id:90000 });
    }

    #[test]
    fn collection_bounds_empty_buffers_unknown_templates_and_duplicate_locks_refuse() {
        let mut input = Input::lowstars(20);
        input.contract.bounds.max_roster_groups = 0;
        assert_eq!(input.observe().unwrap_err(),ProtectionError::Bound);
        input.contract = ProtectionContract::bundled().unwrap();
        input.windows[0].boundary.observed_until_ms = input.windows[0].boundary.last_packet_at_ms + 249;
        assert_eq!(input.observe().unwrap_err(),ProtectionError::InvalidWindow);
        input.resequence();
        let mut value = input.windows[0].packets[0].data.clone().unwrap();
        value["partners"][0]["bid"] = json!(999999);
        input.replace(Domain::OwnedRoster,value);
        assert_eq!(input.observe().unwrap_err(),ProtectionError::UnknownTemplate(999999));
        let mut value = input.windows[0].packets[0].data.clone().unwrap();
        value["partners"][0]["bid"] = json!(10101);
        value["partners"][0]["is_lock"] = json!([{"lock_type":1,"is_lock":0},{"lock_type":1,"is_lock":1}]);
        input.replace(Domain::OwnedRoster,value);
        assert_eq!(input.observe().unwrap_err(),ProtectionError::Duplicate("wire lock type"));
    }

    #[test]
    fn impossible_low_star_template_state_never_enters_the_eligible_camp_reserve() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut rows = (1..=10).map(|id| partner(&codec,id,10101,1)).collect::<Vec<_>>();
        rows.push(partner(&codec,11,10501,1));
        let input = Input::new(rows,11);
        let snapshot = input.observe().unwrap();
        assert!(snapshot.reasons[&11].contains(&ProtectionReason::TemplateStarMismatch {
            observed:1,initial:5,maximum:13,
        }));
        assert_eq!(snapshot.select_for_slots(&input.current,1).unwrap(),SelectionAnalysis::InsufficientEligible {
            free_slots:0,additional_slots_needed:1,safely_removable:0,
        });
    }

    #[test]
    fn every_scoped_write_ack_invalidates_later_window_before_a_separate_push() {
        // Explicit implemented native writes, not a guessed numeric command range.
        for command in [11003,11004,11005,11010,11011,11030,11032,11033,11034] {
            let mut input = Input::lowstars(40);
            let mut ack = data(&input.codec,command,json!({"result":1,"msg":""}));
            if command == 11030 { ack["partner_id"] = json!(1); }
            let ack = packet(&input.codec,command,1,ack);
            let later = input.index(Domain::Love);
            input.windows[later].packets.push(ack);
            input.resequence();
            assert!(input.windows[later].packets[1].sequence > input.windows[0].boundary.through_sequence);
            assert_eq!(input.observe().unwrap_err(),ProtectionError::UnexpectedRelevant(command),"{command}");
        }
    }

    #[test]
    fn later_observe_cursor_never_renews_the_actual_collection_age_origin() {
        let mut input = Input::lowstars(40);
        let final_at = input.windows.last().unwrap().boundary.observed_until_ms;
        input.current.observed_at_ms = final_at + 15000;
        let snapshot = input.observe().unwrap();
        assert_eq!(snapshot.observed_at_ms,final_at);

        let mut selection = input.current.clone();
        selection.observed_at_ms = final_at + 30000;
        assert_eq!(snapshot.select_for_slots(&selection,1).unwrap_err(),ProtectionError::StaleSnapshot);
        selection.observed_at_ms = final_at + 15001;
        assert_eq!(snapshot.select_for_slots(&selection,1).unwrap_err(),ProtectionError::StaleSnapshot);
        selection.observed_at_ms = final_at + 15000;
        assert!(matches!(snapshot.select_for_slots(&selection,1).unwrap(),SelectionAnalysis::ProposedBatch { .. }));
        selection.observed_at_ms = final_at;
        assert!(matches!(snapshot.select_for_slots(&selection,1).unwrap(),SelectionAnalysis::ProposedBatch { .. }));
        selection.observed_at_ms = final_at - 1;
        assert_eq!(snapshot.select_for_slots(&selection,1).unwrap_err(),ProtectionError::StaleSnapshot);

        input.current.observed_at_ms = final_at - 1;
        assert_eq!(input.observe().unwrap_err(),ProtectionError::StaleSnapshot);
        input.current.observed_at_ms = final_at + 15001;
        assert_eq!(input.observe().unwrap_err(),ProtectionError::StaleSnapshot);
    }
}
