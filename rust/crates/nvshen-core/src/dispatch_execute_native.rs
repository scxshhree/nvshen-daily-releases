//! Recognize list/resource transitions without reserving, sending or settling a receipt.
use super::*;
use crate::run_scope::dispatch_execute_wire::WireBinding;
use serde::Deserialize;
use std::collections::VecDeque;

fn window<'a>(
    codec: &Codec, cache: &'a VecDeque<Packet>, from: u64, to: u64,
) -> Result<Vec<&'a Packet>> {
    let length = to.checked_sub(from).and_then(|length| length.checked_add(1))
        .filter(|length| *length <= 128).ok_or("Dispatch retained window is invalid or evicted")?;
    let packets = cache.iter().filter(|packet| (from..=to).contains(&packet.sequence))
        .collect::<Vec<_>>();
    if from == 0 || packets.len() as u64 != length {
        return Err("Dispatch retained packet history is incomplete".into());
    }
    for (offset, packet) in packets.iter().enumerate() {
        if packet.sequence != from + offset as u64 {
            return Err("Dispatch retained packet sequence is repeated or regressed".into());
        }
        complete_native_packet(codec, packet).map_err(|error| error.to_string())?;
    }
    Ok(packets)
}
fn anchor(packets: &[&Packet], original: &Packet) -> Result<()> {
    if !packets.iter().any(|packet| same_packet(packet, original)) {
        return Err("An original dispatch observation frame was lost or changed".into());
    }
    Ok(())
}
fn activity(codec: &Codec, packet: &Packet, expected: u8) -> Result<()> {
    if integer(&frame(codec, packet, 23805)?, "flag")? != u32::from(expected) {
        return Err("Dispatch activity changed after planning".into());
    }
    Ok(())
}
fn unchanged_role_or_roster(codec: &Codec, packet: &Packet, context: &Context) -> Result<()> {
    let original = if packet.command == 10301 {
        &context.role_packet
    } else {
        &context.roster_packet
    };
    if frame(codec, packet, original.command)? != frame(codec, original, original.command)? {
        return Err("Dispatch native role or complete owned roster changed".into());
    }
    Ok(())
}
impl Draft {
    pub(crate) fn check_before_wire(
        &self, codec: &Codec, nonce: SessionNonce, cache: &VecDeque<Packet>,
        cursor: u64, now: i64,
    ) -> Result<()> {
        let context = self.context();
        if nonce != context.nonce || cursor < context.orders.sequence() || now < context.now
            || crate::spending::server_day(now).ok() != Some(context.day)
        {
            return Err("Dispatch actor, time or service day changed before wire".into());
        }
        frame(codec, &context.orders.packet, 23800)?;
        context.orders.state().check_maturation(now)?;
        let packets = window(codec, cache, context.oldest, cursor)?;
        let originals = [
            &context.role_packet, &context.assets_packet, &context.roster_packet,
            &context.activity_packet, &context.orders.packet,
        ];
        for original in originals { anchor(&packets, original)?; }
        let mut assets = context.assets.clone();
        for packet in packets {
            if originals.iter().any(|original| same_packet(packet, original)) { continue; }
            match packet.command {
                23800 if packet.sequence > context.orders.sequence() => {
                    if State::parse(frame(codec, packet, 23800)?)? != *context.orders.state() {
                        return Err("Dispatch list or refresh counters changed before wire".into());
                    }
                }
                23801 | 23802 | 23803 | 23804 | 23806 => {
                    return Err("A dispatch push or mutation invalidated the action draft".into());
                }
                23805 if packet.sequence > context.activity_packet.sequence =>
                    activity(codec, packet, context.activity)?,
                10301 if packet.sequence > context.role_packet.sequence =>
                    unchanged_role_or_roster(codec, packet, context)?,
                11000 if packet.sequence > context.roster_packet.sequence =>
                    unchanged_role_or_roster(codec, packet, context)?,
                10302 if packet.sequence > context.assets_packet.sequence => {
                    assets = Snapshot::full(packet.sequence, Some(frame(codec, packet, 10302)?));
                    if assets.data != context.assets.data {
                        return Err("Dispatch assets changed before wire".into());
                    }
                }
                10305 if packet.sequence > context.assets_packet.sequence => {
                    let value = frame(codec, packet, 10305)?;
                    assets.apply(packet.sequence, Some(&value));
                    if assets.data.is_none() || assets.data != context.assets.data {
                        return Err("Dispatch assets changed or became invalid before wire".into());
                    }
                }
                10510..=10512 if crate::spending::is_full_approval_active() => {}
                10500 | 10504 | 10510..=10512 | 11001..=11099 | 16607 => {
                    return Err("Inventory, roster or activity input invalidated the draft".into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    flag: u8,
    msg: String,
}

/// A same-draft structural list fact, not a receipt/finance/resource settlement.
#[derive(Clone)]
pub(crate) struct ListTransition {
    draft: Draft,
    wire_cursor: u64,
    ack: Packet,
    after: OrderList,
    proof: Value,
}
impl ListTransition {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn recognize(
        draft: &Draft,
        codec: &Codec,
        nonce: SessionNonce,
        wire_cursor: u64,
        ack: &Packet,
        after: &OrderList,
        cache: &VecDeque<Packet>,
        now: i64,
        rules: &Rules,
    ) -> Result<Self> {
        draft.check_before_wire(codec, nonce, cache, wire_cursor, now)?;
        let context = draft.context();
        if after.nonce() != nonce || ack.sequence <= wire_cursor
            || after.sequence() <= ack.sequence || ack.command != draft.kind().command()
        {
            return Err("Dispatch ACK/list actor or cursor window is foreign".into());
        }
        let value = frame(codec, ack, draft.kind().command())?;
        let parsed: Ack = serde_json::from_value(value.clone())
            .map_err(|_| "Dispatch assignment/refresh ACK schema changed")?;
        let _message = parsed.msg;
        if parsed.flag != 1 {
            return Err("A dispatch rejection does not establish an accepted action".into());
        }
        validate_orders(after.state(), rules)?;
        after.state().check_maturation(now)?;
        match draft.kind() {
            ActionKind::Assignment => assignment(draft, after.state(), now)?,
            _ => refresh(draft, after.state())?,
        }
        let packets = window(codec, cache, context.oldest, after.sequence())?;
        anchor(&packets, ack)?;
        anchor(&packets, &after.packet)?;
        let mut ack_count = 0usize;
        for packet in packets.into_iter().filter(|packet| packet.sequence > wire_cursor) {
            match packet.command {
                23802 | 23804 => {
                    if !same_packet(packet, ack) {
                        return Err("An extra or foreign dispatch action ACK was retained".into());
                    }
                    ack_count += 1;
                }
                23803 | 23806 => {
                    return Err("A speedup or claim changed this dispatch action window".into());
                }
                23800 => {
                    let observed = State::parse(frame(codec, packet, 23800)?)?;
                    let valid = observed == *after.state()
                        || packet.sequence < ack.sequence && observed == *context.orders.state();
                    if !valid {
                        return Err("An unexplained full dispatch list was retained".into());
                    }
                }
                23801 => single_push(draft, codec, packet, after.state())?,
                23805 => activity(codec, packet, context.activity)?,
                10301 | 11000 => unchanged_role_or_roster(codec, packet, context)?,
                11001..=11099 | 16607 => {
                    return Err("A roster/activity transition lacks an action explanation".into());
                }
                _ => {}
            }
        }
        if ack_count != 1 {
            return Err("The unique original dispatch ACK was lost".into());
        }
        Ok(Self {
            draft: draft.clone(), wire_cursor, ack: ack.clone(), after: after.clone(),
            proof: json!({
                "kind":"dispatch-structural-list-transition",
                "action":draft.evidence(),"wireCursor":wire_cursor,
                "ack":value,"ackSequence":ack.sequence,
                "afterSequence":after.sequence(),"after":after.state(),
                "independentRequestCustodyEstablished":false,
                "resourceConfirmed":false,"durableReceiptConfirmed":false,
                "financialDebitConfirmed":false,"grantsReplay":false
            }),
        })
    }
    pub(crate) fn draft(&self) -> &Draft { &self.draft }
    pub(crate) fn nonce(&self) -> SessionNonce { self.draft.nonce() }
    pub(crate) fn wire_cursor(&self) -> u64 { self.wire_cursor }
    pub(crate) fn ack_cursor(&self) -> u64 { self.ack.sequence }
    pub(crate) fn after_cursor(&self) -> u64 { self.after.sequence() }
    pub(crate) fn after_state(&self) -> &State { self.after.state() }
    pub(crate) fn assignment_count(&self) -> u32 {
        if self.draft.kind() == ActionKind::Assignment { 1 } else { 0 }
    }
    pub(crate) fn proof(&self) -> &Value { &self.proof }
    pub(crate) fn belongs_to(&self, draft: &Draft) -> bool { self.draft.same(draft) }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.draft.same(&other.draft) && self.wire_cursor == other.wire_cursor
            && same_packet(&self.ack, &other.ack) && same_packet(&self.after.packet, &other.after.packet)
    }
}

pub(super) fn assignment(draft: &Draft, after: &State, now: i64) -> Result<()> {
    let before = draft.context().orders.state();
    let selected = draft.selection().ok_or("Assignment draft lacks its selected team")?;
    if before.free_times != after.free_times || before.coin_times != after.coin_times
        || before.order_list.len() != after.order_list.len()
    {
        return Err("Assignment changed unrelated list size or refresh counters".into());
    }
    let mut found = false;
    for (original, current) in before.order_list.iter().zip(&after.order_list) {
        if original.order_id != selected.order_id() {
            if original != current {
                return Err("Assignment changed an unrelated original order".into());
            }
            continue;
        }
        let expected = selected.partner_ids().iter().copied().collect::<BTreeSet<_>>();
        let observed = current.assign_ids.iter().map(|row| row.partner_id).collect::<BTreeSet<_>>();
        if found || original.status != 1 || original.order_bid != selected.order_bid()
            || current.order_id != original.order_id || current.order_bid != original.order_bid
            || !matches!(current.status, 2 | 3) || observed != expected
            || current.assign_ids.len() != expected.len() || current.end_time == 0
            || current.status == 2 && i64::from(current.end_time) <= now
            || current.status == 3 && i64::from(current.end_time) > now
        {
            return Err("Assignment list did not establish the exact selected order and team".into());
        }
        found = true;
    }
    if !found {
        return Err("Assignment target disappeared from the independent list".into());
    }
    Ok(())
}
pub(super) fn refresh(draft: &Draft, after: &State) -> Result<()> {
    let before = draft.context().orders.state();
    let expected = draft.origin.refresh.as_ref().ok_or("Refresh expectation is missing")?;
    if before.order_list.iter().all(|order| order.status != 1)
        || after.free_times != expected.free_used || after.coin_times != expected.nonfree_used
    {
        return Err("Refresh list counters do not match its fixed original mode".into());
    }
    let original = before.order_list.iter().filter(|order| order.status != 1).collect::<Vec<_>>();
    let retained = after.order_list.iter().filter(|order| order.status != 1).collect::<Vec<_>>();
    if original != retained {
        return Err("Refresh changed an underway or finished original order".into());
    }
    Ok(())
}
fn single_push(draft: &Draft, codec: &Codec, packet: &Packet, after: &State) -> Result<()> {
    let mut order: Order = serde_json::from_value(frame(codec, packet, 23801)?)
        .map_err(|_| "Dispatch single-order push schema changed")?;
    order.assign_ids.sort_by_key(|row| row.partner_id);
    if !after.order_list.contains(&order)
        || match draft.selection() {
            Some(selected) => order.order_id != selected.order_id(),
            None => order.status != 1,
        }
    {
        return Err("A single-order push does not fit the original dispatch action".into());
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct EnergyObservation {
    transition: ListTransition,
    before: u32,
    after: u32,
    post_full: u64,
}
impl EnergyObservation {
    pub(crate) fn observe(
        transition: &ListTransition, binding: &WireBinding, codec: &Codec,
        cache: &VecDeque<Packet>, post_full: &Packet,
    ) -> Result<Self> {
        let context = transition.draft.context();
        let wire = binding.wire_assets(transition)?;
        let original = wire.snapshot().ok_or("The original wire assets are missing")?;
        let guard = binding.guard();
        let scope = guard.evidence();
        if wire.sequence() != transition.wire_cursor || original.sequence > wire.sequence()
            || original.sequence < context.assets_packet.sequence
            || original.data.is_none() || original.data != context.assets.data
            || scope["rid"].as_u64() != Some(u64::from(context.role.rid))
            || scope["server"].as_str() != Some(context.role.server_id.as_str())
            || scope["name"].as_str() != Some(context.role.name.as_str())
            || guard.service_day() != context.day
            || post_full.sequence <= transition.after_cursor()
        {
            return Err("The energy observation is not the original action's wire baseline".into());
        }
        frame(codec, post_full, 10302)?;
        let end = post_full.sequence.max(transition.after_cursor());
        let packets = window(codec, cache, context.oldest, end)?;
        anchor(&packets, post_full)?;
        anchor(&packets, &transition.ack)?;
        anchor(&packets, &transition.after.packet)?;
        for packet in &packets {
            if packet.sequence <= transition.after_cursor() { continue; }
            match packet.command {
                23801..=23806 | 11001..=11099 | 16607 => {
                    return Err("Later native activity invalidated the energy confirmation window".into());
                }
                23800 => {
                    if State::parse(frame(codec, packet, 23800)?)? != *transition.after_state() {
                        return Err("A later complete dispatch list changed during energy confirmation".into());
                    }
                }
                10301 | 11000 => unchanged_role_or_roster(codec, packet, context)?,
                _ => {}
            }
        }
        let initial = original.data.as_ref().ok_or("Missing wire asset value")?;
        let before = integer(initial, "energy")?;
        let capacity = integer(initial, "energy_max")?;
        let expected_cost = transition.draft.intelligence_cost();
        let expected_after = before.checked_sub(expected_cost)
            .ok_or("The original energy cannot cover this dispatch action")?;
        let mut snapshot = original.clone();
        let mut previous = before;
        let mut decreases = 0u32;
        for packet in packets.into_iter().filter(|packet|
            packet.sequence > transition.wire_cursor && packet.sequence <= post_full.sequence)
        {
            match packet.command {
                10302 => snapshot = Snapshot::full(
                    packet.sequence, Some(frame(codec, packet, 10302)?)),
                10305 => {
                    let value = frame(codec, packet, 10305)?;
                    snapshot.apply(packet.sequence, Some(&value));
                }
                _ => continue,
            }
            let value = snapshot.data.as_ref().ok_or("Invalid native energy asset chain")?;
            let current = integer(value, "energy")?;
            if integer(value, "energy_max")? != capacity {
                return Err("The energy capacity changed during dispatch confirmation".into());
            }
            if current != previous {
                if expected_cost == 0 || decreases != 0
                    || previous.checked_sub(expected_cost) != Some(current)
                {
                    return Err("Native energy did not form one exact dispatch decrease".into());
                }
                decreases += 1;
            }
            previous = current;
        }
        let expected_decreases = if expected_cost == 0 { 0 } else { 1 };
        if previous != expected_after || decreases != expected_decreases {
            return Err("Independent full assets did not confirm the exact dispatch energy cost".into());
        }
        Ok(Self { transition: transition.clone(), before, after: previous,
            post_full: post_full.sequence })
    }
    pub(crate) fn amount(&self) -> u32 { self.before - self.after }
    pub(crate) fn belongs_to(&self, transition: &ListTransition) -> bool {
        self.transition.same(transition)
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"dispatch-energy-native-chain","before":self.before,"after":self.after,
            "amount":self.amount(),"postFullSequence":self.post_full,
            "wireCursor":self.transition.wire_cursor(),"ackCursor":self.transition.ack_cursor(),
            "actorCustodyEstablished":false,"durableReceiptConfirmed":false})
    }
}

#[path = "dispatch_bag_list.rs"]
mod bag_lineage;
