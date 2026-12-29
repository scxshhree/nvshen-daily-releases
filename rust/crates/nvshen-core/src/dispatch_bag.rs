//! Child of dispatch_execute: observed bag deltas are not complete resource confirmation.
use super::{ActionKind, ListTransition};
use crate::{
    assets::diamond_history::dispatch_execute_diamonds::DispatchDiamonds,
    codec::Codec,
    economic_resources::complete_native_packet,
    transport::{
        dispatch_bag_native::{BagObservation, BagWire},
        Packet,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

pub(crate) const TICKET_BID: u32 = 10002;
const ORDINARY_COMMANDS: &[u16] = &[10500, 10504, 10510, 10511, 10512];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum MissingFact {
    ProtocolCompleteOrdinaryBag,
    FullDispatchReadAdmission,
    ActorListRequestCustody,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum BagError {
    #[error("ordinary inventory packet or pinned schema is invalid")]
    Packet,
    #[error("ordinary inventory receive history is incomplete, regressed or evicted")]
    History,
    #[error("ordinary inventory observation belongs to another tracker, query or draft")]
    Foreign,
    #[error("ordinary inventory query or wire window is invalid")]
    Window,
    #[error("ordinary inventory input was invalidated")]
    Invalidated,
    #[error("ordinary inventory query was not marked sent by its original actor hook")]
    QueryNotSent,
    #[error("ordinary inventory base frame is missing or repeated")]
    Base,
    #[error("ordinary inventory supplement is early, repeated or conflicting")]
    Supplement,
    #[error("ordinary inventory instance identity, fields or quantity are invalid")]
    Instance,
    #[error("ordinary inventory collection exceeded its retained bounds")]
    Limit,
    #[error("ordinary inventory collection still has partial TCP bytes")]
    PartialBuffer,
    #[error("ordinary inventory quiet interval has not elapsed")]
    QuietWindow,
    #[error("ordinary inventory epoch changed unexpectedly")]
    Epoch,
    #[error("ordinary inventory changed outside the exact expected ticket transition")]
    Delta,
    #[error("expiry or instance metadata cannot explain a ticket decrease")]
    Expiry,
    #[error("a native dispatch or protected input changed during bag confirmation")]
    DispatchChanged,
    #[error("the original currency proof does not cover these exact actor captures")]
    Currency,
    #[error("required native custody fact is not implemented: {0:?}")]
    Prerequisite(MissingFact),
}

pub(crate) type BagResult<T> = Result<T, BagError>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Attribute {
    attr_id: u32,
    attr_val: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Extra {
    extra_k: u32,
    extra_v: u32,
}

/// Exact ordinary10500/10504 instance schema, not equipment10501/10505.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct OrdinaryInstance {
    id: u32,
    base_id: u32,
    bind: u8,
    quantity: u32,
    pos: u16,
    expire_type: u8,
    expire_time: u32,
    main_attr: Vec<Attribute>,
    enchant: u32,
    attr: Vec<Attribute>,
    extra_attr: Vec<Attribute>,
    score: u32,
    all_score: u32,
    extra: Vec<Extra>,
}

impl OrdinaryInstance {
    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    pub(crate) fn base_id(&self) -> u32 {
        self.base_id
    }

    pub(crate) fn quantity(&self) -> u32 {
        self.quantity
    }
    pub(crate) fn position(&self) -> u16 { self.pos }

    fn validate(&self, zero_allowed: bool) -> BagResult<()> {
        if self.id == 0 || self.base_id == 0 || !zero_allowed && self.quantity == 0 {
            return Err(BagError::Instance);
        }
        Ok(())
    }

    pub(crate) fn no_expiry(&self) -> BagResult<()> {
        if self.expire_type != 0 || self.expire_time != 0 {
            return Err(BagError::Expiry);
        }
        Ok(())
    }

    pub(crate) fn same_metadata(&self, other: &Self) -> bool {
        let mut first = self.clone();
        let mut second = other.clone();
        first.quantity = 0;
        second.quantity = 0;
        first == second
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Base {
    volume: u32,
    open_times: u8,
    item_list: Vec<OrdinaryInstance>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Supplement {
    item_list: Vec<OrdinaryInstance>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Header {
    volume: u32,
    open_times: u8,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(crate) enum Completeness {
    QuietWindowOnly,
}

#[derive(Clone)]
pub(crate) struct Page {
    header: Header,
    instances: BTreeMap<u32, OrdinaryInstance>,
    frames: Vec<Packet>,
    completeness: Completeness,
}

impl Page {
    pub(crate) fn instances(&self) -> &BTreeMap<u32, OrdinaryInstance> {
        &self.instances
    }

    pub(crate) fn frames(&self) -> &[Packet] {
        &self.frames
    }

    pub(crate) fn completeness(&self) -> Completeness {
        self.completeness
    }

    pub(crate) fn require_complete(&self) -> BagResult<()> {
        Err(BagError::Prerequisite(
            MissingFact::ProtocolCompleteOrdinaryBag,
        ))
    }

    pub(crate) fn evidence(&self) -> Value {
        use sha2::{Digest, Sha256};
        json!({
            "ordinaryStorage":1,"header":self.header,"instances":self.instances,
            "frames":self.frames.iter().map(|packet|json!({
                "command":packet.command,"sequence":packet.sequence,
                "bodySha256":format!("{:x}",Sha256::digest(&packet.body)),
                "bodyLength":packet.body.len()
            })).collect::<Vec<_>>(),
            "completeness":self.completeness,"protocolComplete":false
        })
    }
}

pub(crate) fn ordinary_frame<'a>(codec: &Codec, packet: &'a Packet) -> BagResult<&'a Value> {
    let pinned = Codec::bundled().map_err(|_| BagError::Packet)?;
    for command in ORDINARY_COMMANDS {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.recv.get(&key)).ok()
            != serde_json::to_value(pinned.schema.recv.get(&key)).ok()
        {
            return Err(BagError::Packet);
        }
    }
    if serde_json::to_value(codec.schema.send.get("10500")).ok()
        != serde_json::to_value(pinned.schema.send.get("10500")).ok()
    {
        return Err(BagError::Packet);
    }
    complete_native_packet(codec, packet).map_err(|_| BagError::Packet)
}

pub(crate) fn original_packet(first: &Packet, second: &Packet) -> bool {
    super::same_packet(first, second)
        && std::sync::Arc::ptr_eq(&first.body, &second.body)
        && std::sync::Arc::ptr_eq(&first.tail, &second.tail)
}

pub(crate) struct PageCollection {
    header: Option<Header>,
    instances: BTreeMap<u32, OrdinaryInstance>,
    frames: Vec<Packet>,
    bytes: usize,
    failure: Option<BagError>,
}

impl PageCollection {
    const MAX_PACKETS: usize = 1024;
    const MAX_BYTES: usize = 8 * 1024 * 1024;

    pub(crate) fn new() -> Self {
        Self {
            header: None,
            instances: BTreeMap::new(),
            frames: Vec::new(),
            bytes: 0,
            failure: None,
        }
    }

    fn merge(&mut self, rows: Vec<OrdinaryInstance>) -> BagResult<()> {
        let mut seen = BTreeSet::new();
        for row in &rows {
            row.validate(false)?;
            if !seen.insert(row.id) || self.instances.get(&row.id).is_some_and(|old| old != row) {
                return Err(BagError::Instance);
            }
        }
        for row in rows {
            self.instances.entry(row.id).or_insert(row);
        }
        Ok(())
    }

    fn push_inner(&mut self, codec: &Codec, packet: &Packet) -> BagResult<()> {
        if !matches!(packet.command, 10500 | 10504) {
            return Err(BagError::Packet);
        }
        self.bytes = self
            .bytes
            .checked_add(packet.body.len())
            .ok_or(BagError::Limit)?;
        if self.bytes > Self::MAX_BYTES || self.frames.len() >= Self::MAX_PACKETS {
            return Err(BagError::Limit);
        }
        let value = ordinary_frame(codec, packet)?;
        if packet.command == 10500 {
            if self.header.is_some() {
                return Err(BagError::Base);
            }
            let base: Base = serde_json::from_value(value.clone()).map_err(|_| BagError::Packet)?;
            self.merge(base.item_list)?;
            self.header = Some(Header {
                volume: base.volume,
                open_times: base.open_times,
            });
        } else {
            if self.header.is_none()
                || self
                    .frames
                    .iter()
                    .any(|old| old.command == 10504 && old.body == packet.body)
            {
                return Err(BagError::Supplement);
            }
            let extra: Supplement =
                serde_json::from_value(value.clone()).map_err(|_| BagError::Packet)?;
            self.merge(extra.item_list)?;
        }
        self.frames.push(packet.clone());
        Ok(())
    }

    pub(crate) fn push(&mut self, codec: &Codec, packet: &Packet) -> BagResult<()> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self.push_inner(codec, packet);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    pub(crate) fn finish(self) -> BagResult<Page> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok(Page {
            header: self.header.ok_or(BagError::Base)?,
            instances: self.instances,
            frames: self.frames,
            completeness: Completeness::QuietWindowOnly,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Removed {
    storage: u8,
    id: u32,
    pos: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemovedList {
    item_list: Vec<Removed>,
}

pub(crate) fn update_instance(value: &Value) -> BagResult<OrdinaryInstance> {
    let mut object = value.as_object().cloned().ok_or(BagError::Packet)?;
    if object.remove("storage").and_then(|value| value.as_u64()) != Some(1) {
        return Err(BagError::Delta);
    }
    let gemstones: Vec<Value> =
        serde_json::from_value(object.remove("gemstones").ok_or(BagError::Packet)?)
            .map_err(|_| BagError::Packet)?;
    let holy: Vec<Value> =
        serde_json::from_value(object.remove("holy_eqm_attr").ok_or(BagError::Packet)?)
            .map_err(|_| BagError::Packet)?;
    if !gemstones.is_empty() || !holy.is_empty() {
        return Err(BagError::Delta);
    }
    let row: OrdinaryInstance =
        serde_json::from_value(Value::Object(object)).map_err(|_| BagError::Packet)?;
    row.validate(true)?;
    Ok(row)
}

pub(crate) struct DeltaChain {
    current: BTreeMap<u32, OrdinaryInstance>,
    expected: u32,
    decreased: Option<(u32, u64)>,
    failure: Option<BagError>,
}

impl DeltaChain {
    pub(crate) fn new(page: &Page, kind: ActionKind) -> Self {
        Self {
            current: page.instances.clone(),
            expected: u32::from(kind == ActionKind::TicketRefresh),
            decreased: None,
            failure: None,
        }
    }

    fn accept_decrease(&mut self, old: &OrdinaryInstance, sequence: u64) -> BagResult<()> {
        if self.expected != 1 || self.decreased.is_some() || old.base_id != TICKET_BID {
            return Err(BagError::Delta);
        }
        old.no_expiry()?;
        self.decreased = Some((old.id, sequence));
        Ok(())
    }

    fn apply_inner(&mut self, codec: &Codec, packet: &Packet) -> BagResult<()> {
        let value = ordinary_frame(codec, packet)?;
        match packet.command {
            10512 => {
                let rows = value
                    .get("item_list")
                    .and_then(Value::as_array)
                    .ok_or(BagError::Packet)?;
                if rows.len() != 1 {
                    return Err(BagError::Delta);
                }
                let current = update_instance(&rows[0])?;
                let original = self
                    .current
                    .get(&current.id)
                    .cloned()
                    .ok_or(BagError::Delta)?;
                if !original.same_metadata(&current)
                    || original.quantity.checked_sub(1) != Some(current.quantity)
                {
                    return Err(BagError::Delta);
                }
                current.no_expiry()?;
                self.accept_decrease(&original, packet.sequence)?;
                if current.quantity == 0 {
                    self.current.remove(&current.id);
                } else {
                    self.current.insert(current.id, current);
                }
            }
            10511 => {
                let removed: RemovedList =
                    serde_json::from_value(value.clone()).map_err(|_| BagError::Packet)?;
                if removed.item_list.len() != 1 {
                    return Err(BagError::Delta);
                }
                let removed = &removed.item_list[0];
                let original = self
                    .current
                    .get(&removed.id)
                    .cloned()
                    .ok_or(BagError::Delta)?;
                if removed.storage != 1 || removed.pos != original.pos || original.quantity != 1 {
                    return Err(BagError::Delta);
                }
                self.accept_decrease(&original, packet.sequence)?;
                self.current.remove(&removed.id);
            }
            _ => return Err(BagError::Delta),
        }
        Ok(())
    }

    pub(crate) fn apply(&mut self, codec: &Codec, packet: &Packet) -> BagResult<()> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self.apply_inner(codec, packet);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    pub(crate) fn finish(self, before: &Page, after: &Page) -> BagResult<ObservedDelta> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        if before.header != after.header || self.current != after.instances {
            return Err(BagError::Delta);
        }
        let before_total = ticket_quantity(before)?;
        let after_total = ticket_quantity(after)?;
        if before_total.checked_sub(u64::from(self.expected)) != Some(after_total)
            || self.decreased.is_some() != (self.expected == 1)
        {
            return Err(BagError::Delta);
        }
        Ok(ObservedDelta {
            before: before_total,
            after: after_total,
            instance: self.decreased.map(|value| value.0),
            decrease_cursor: self.decreased.map(|value| value.1),
        })
    }
}

pub(crate) fn ticket_quantity(page: &Page) -> BagResult<u64> {
    page.instances
        .values()
        .filter(|row| row.base_id == TICKET_BID)
        .try_fold(0u64, |total, row| {
            total
                .checked_add(u64::from(row.quantity))
                .ok_or(BagError::Limit)
        })
}

pub(crate) struct ObservedDelta {
    before: u64,
    after: u64,
    instance: Option<u32>,
    decrease_cursor: Option<u64>,
}

impl ObservedDelta {
    pub(crate) fn changed_instance(&self) -> Option<u32> {
        self.instance
    }
    pub(crate) fn tickets_used(&self) -> u32 {
        (self.before - self.after) as u32
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"ticketsBefore":self.before,"ticketsAfter":self.after,
            "ticketsUsed":self.tickets_used(),"changedInstance":self.instance,
            "decreaseCursor":self.decrease_cursor})
    }
}

/// Exact observed loss and currency chain. The missing completion fact stays typed.
pub(crate) struct DispatchBagObservation {
    transition: ListTransition,
    wire: BagWire,
    after: BagObservation,
    delta: ObservedDelta,
    diamonds: u32,
}

impl DispatchBagObservation {
    pub(crate) fn observe(
        transition: &ListTransition,
        wire: &BagWire,
        after: &BagObservation,
        codec: &Codec,
        currency: &DispatchDiamonds,
    ) -> BagResult<Self> {
        wire.check_transition(transition)?;
        after.check_same_action(wire, transition)?;
        transition.check_bag_native_history(codec, after.history())?;
        currency
            .check_dispatch_bag_window(transition, wire, after)
            .map_err(|_| BagError::Currency)?;
        let before = wire.before().page();
        let final_page = after.page();
        let mut chain = DeltaChain::new(before, transition.draft().kind());
        let request = after.request_cursor();
        for packet in after.history_after(wire.cursor())? {
            if packet.sequence <= request {
                if matches!(packet.command, 10510..=10512) {
                    chain.apply(codec, packet)?;
                } else if matches!(packet.command, 10500..=10509) {
                    return Err(BagError::Delta);
                }
            } else if matches!(packet.command, 10500 | 10504) {
                if !final_page
                    .frames
                    .iter()
                    .any(|frame| original_packet(frame, packet))
                {
                    return Err(BagError::Foreign);
                }
            } else if matches!(packet.command, 10501..=10512) {
                return Err(BagError::Delta);
            }
        }
        let delta = chain.finish(before, final_page)?;
        Ok(Self {
            transition: transition.clone(),
            wire: wire.clone(),
            after: after.clone(),
            delta,
            diamonds: currency.amount(),
        })
    }

    pub(crate) fn observed_tickets_used(&self) -> u32 {
        (self.delta.before - self.delta.after) as u32
    }

    pub(crate) fn belongs_to(&self, transition: &ListTransition) -> bool {
        self.transition.same(transition)
    }

    pub(crate) fn missing_facts(&self) -> [MissingFact; 3] {
        [
            MissingFact::ProtocolCompleteOrdinaryBag,
            MissingFact::FullDispatchReadAdmission,
            MissingFact::ActorListRequestCustody,
        ]
    }

    pub(crate) fn require_confirmation(&self) -> BagResult<()> {
        self.after.page().require_complete()?;
        Err(BagError::Prerequisite(
            MissingFact::FullDispatchReadAdmission,
        ))
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"dispatch-original-ordinary-bag-observation",
            "action":self.transition.draft().evidence(),
            "wireCursor":self.wire.cursor(),"afterCursor":self.after.cursor(),
            "ticketsBefore":self.delta.before,"ticketsAfter":self.delta.after,
            "observedTicketsUsed":self.observed_tickets_used(),
            "changedInstance":self.delta.instance,"decreaseCursor":self.delta.decrease_cursor,
            "observedDiamonds":self.diamonds,"unrelatedObservedInventoryMovement":false,
            "before":self.wire.before().evidence(),"after":self.after.evidence(),
            "missingFacts":self.missing_facts(),"completeResourceConfirmation":false,
            "durableReceiptConfirmed":false,"financialDebitConfirmed":false,
            "grantsWireAuthority":false,"grantsReplay":false
        })
    }
}

#[cfg(test)]
#[path = "dispatch_bag_tests.rs"]
mod tests;
