//! Complete fixed dispatch frames; a quote never grants caller-selected batch IDs.
use crate::{
    assets::SessionNonce,
    codec::Codec,
    economic_resources::complete_native_packet,
    transport::{Effect, Packet, RequestSpec, Session},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Assigned {
    pub(crate) partner_id: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Order {
    pub(crate) order_id: u32,
    pub(crate) order_bid: u32,
    pub(crate) status: u8,
    pub(crate) end_time: u32,
    pub(crate) assign_ids: Vec<Assigned>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    pub(crate) order_list: Vec<Order>,
    pub(crate) free_times: u8,
    pub(crate) coin_times: u32,
}
impl State {
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        let mut state: Self =
            serde_json::from_value(value).map_err(|_| "Dispatch list schema changed")?;
        if state.order_list.len() > usize::from(u16::MAX) {
            return Err("Dispatch list exceeds the native array".into());
        }
        let mut orders = BTreeSet::new();
        let mut assigned = BTreeSet::new();
        for order in &mut state.order_list {
            if order.order_id == 0
                || order.order_bid == 0
                || !(1..=3).contains(&order.status)
                || !orders.insert(order.order_id)
                || order.assign_ids.len() > usize::from(u16::MAX)
            {
                return Err("Dispatch order identity/status is invalid or duplicated".into());
            }
            for partner in &order.assign_ids {
                if partner.partner_id == 0 || !assigned.insert(partner.partner_id) {
                    return Err("Dispatch assigned identity is invalid or duplicated".into());
                }
            }
            order.assign_ids.sort_by_key(|partner| partner.partner_id);
        }
        state.order_list.sort_by_key(|order| order.order_id);
        Ok(state)
    }
    pub(crate) fn finished(&self) -> BTreeSet<u32> {
        self.order_list
            .iter()
            .filter(|order| order.status == 3)
            .map(|order| order.order_id)
            .collect()
    }
    pub(crate) fn check_maturation(&self, now: i64) -> Result<(), String> {
        if self
            .order_list
            .iter()
            .any(|order| order.status == 2 && i64::from(order.end_time) <= now)
        {
            return Err(
                "An underway dispatch matured; stop before the server-selected batch".into(),
            );
        }
        Ok(())
    }
    pub(crate) fn without(&self, claimed: &BTreeSet<u32>) -> Result<Self, String> {
        if claimed.is_empty() || !claimed.is_subset(&self.finished()) {
            return Err("Claim IDs are not a nonempty subset of the original finished set".into());
        }
        let mut state = self.clone();
        state
            .order_list
            .retain(|order| !claimed.contains(&order.order_id));
        Ok(state)
    }
}

#[derive(Clone)]
pub(crate) struct Quote {
    nonce: SessionNonce,
    sequence: u64,
    state: State,
}
impl Quote {
    pub(crate) fn state(&self) -> &State {
        &self.state
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.nonce
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"command":23800,"sequence":self.sequence,"state":self.state})
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.nonce == other.nonce && self.state == other.state && other.sequence > self.sequence
    }
    pub(crate) fn check_window(
        &self,
        codec: &Codec,
        cache: &VecDeque<Packet>,
        cursor: u64,
        now: i64,
    ) -> Result<(), String> {
        self.state.check_maturation(now)?;
        if self.sequence == 0
            || cursor < self.sequence
            || cache
                .front()
                .is_none_or(|packet| packet.sequence > self.sequence)
            || !cache
                .iter()
                .any(|packet| packet.sequence == self.sequence && packet.command == 23800)
        {
            return Err("Dispatch quote history was lost or evicted".into());
        }
        for packet in cache
            .iter()
            .filter(|packet| packet.sequence > self.sequence)
        {
            match packet.command {
                23801 | 23806 => {
                    return Err("Dispatch push or prior batch invalidated the quote".into())
                }
                23800 => {
                    let value = complete_native_packet(codec, packet)
                        .map_err(|_| "Invalid dispatch list frame")?;
                    if State::parse(value.clone())? != self.state {
                        return Err(
                            "Dispatch state or refresh counters changed after planning".into()
                        );
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub(crate) async fn read(session: &Session, cancel: &CancellationToken) -> Result<Quote, String> {
    let codec = Codec::new(crate::PROTOCOL).map_err(|_| "Dispatch protocol unavailable")?;
    let packet = session
        .request(
            &codec,
            RequestSpec {
                command: 23800,
                expected: 23800,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            &json!({}),
            cancel,
        )
        .await
        .map_err(|error| error.to_string())?;
    let value = complete_native_packet(&codec, &packet).map_err(|_| "Incomplete dispatch list")?;
    let state = State::parse(value.clone())?;
    if cancel.is_cancelled() || !session.is_connected() {
        return Err("Dispatch list read was cancelled or disconnected".into());
    }
    Ok(Quote {
        nonce: session.scope_nonce(),
        sequence: packet.sequence,
        state,
    })
}

#[derive(Clone)]
pub(crate) struct Settlement {
    quote: Quote,
    claimed: BTreeSet<u32>,
    proof: Value,
}
impl Settlement {
    pub(crate) fn claimed(&self) -> &BTreeSet<u32> {
        &self.claimed
    }
    pub(crate) fn proof(&self) -> &Value {
        &self.proof
    }
    pub(crate) fn belongs_to(&self, quote: &Quote) -> bool {
        self.quote.nonce == quote.nonce
            && self.quote.sequence == quote.sequence
            && self.quote.state == quote.state
    }
}
pub(crate) fn settle(
    quote: &Quote,
    ack: &Packet,
    after: &Quote,
    cache: &VecDeque<Packet>,
) -> Result<Settlement, String> {
    let codec = Codec::new(crate::PROTOCOL).map_err(|_| "Dispatch protocol unavailable")?;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ack {
        flag: u8,
        msg: String,
        order_list: Vec<Id>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Id {
        order_id: u32,
    }
    if ack.command != 23806
        || ack.sequence <= quote.sequence
        || after.sequence <= ack.sequence
        || quote.nonce != after.nonce
        || cache
            .front()
            .is_none_or(|packet| packet.sequence > quote.sequence)
    {
        return Err("Dispatch ACK/list sequence or actor is foreign".into());
    }
    let value = complete_native_packet(&codec, ack).map_err(|_| "Invalid dispatch ACK frame")?;
    let parsed: Ack =
        serde_json::from_value(value.clone()).map_err(|_| "Invalid dispatch ACK schema")?;
    let _message = parsed.msg;
    let claimed: BTreeSet<_> = parsed.order_list.iter().map(|id| id.order_id).collect();
    if parsed.flag != 1 || claimed.len() != parsed.order_list.len() {
        return Err("Dispatch ACK flag/IDs are invalid or duplicated".into());
    }
    let expected = quote.state.without(&claimed)?;
    if after.state != expected {
        return Err("Independent dispatch list did not remove exactly the ACK subset".into());
    }
    let mut matching_ack = 0;
    for packet in cache
        .iter()
        .filter(|packet| packet.sequence > quote.sequence)
    {
        match packet.command {
            23801 => return Err("A single-order push invalidated the dispatch evidence".into()),
            23806 => {
                if packet.sequence != ack.sequence
                    || packet.body != ack.body
                    || packet.tail != ack.tail
                {
                    return Err("An extra or stale dispatch ACK was observed".into());
                }
                matching_ack += 1;
            }
            23800 => {
                let value = complete_native_packet(&codec, packet)
                    .map_err(|_| "Invalid dispatch confirmation list")?;
                let expected = if packet.sequence < ack.sequence {
                    &quote.state
                } else {
                    &after.state
                };
                if State::parse(value.clone())? != *expected {
                    return Err("Unexplained dispatch state/counter transition".into());
                }
            }
            _ => {}
        }
    }
    if matching_ack != 1 {
        return Err("Dispatch ACK evidence was lost".into());
    }
    Ok(Settlement {
        quote: quote.clone(),
        claimed: claimed.clone(),
        proof: json!({
            "kind":"dispatch-batch-independent-removal","before":quote.evidence(),
            "ack":value,"ackSequence":ack.sequence,"after":after.evidence(),
            "claimed":claimed,"configuredRewardsAreWalletProof":false
        }),
    })
}

#[cfg(test)]
pub(super) fn synthetic(state: State, nonce: SessionNonce, sequence: u64) -> Quote {
    Quote {
        nonce,
        sequence,
        state,
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_claim_terminal_native.rs"]
pub(crate) mod receipt_terminal_fixture;

// Pure quote for expected-statistics compatibility only. Sender authority stays
// in the sealed native Guildbox owner and its original economic journal.
pub(crate) fn guildbox_quote(owner:&crate::transport::guildbox_native::PaidOwner,snapshot:&crate::guildbox::Snapshot,packets:&[Packet])->Result<Quote,String> {
    owner.original()?;
    let candidates=packets.iter().filter(|packet|packet.command==23800).collect::<Vec<_>>();
    if candidates.len()!=1 {return Err("Original guildbox dispatch observation missing".into());}
    let packet=candidates[0];let codec=Codec::bundled().map_err(|e|e.to_string())?;
    let value=complete_native_packet(codec,packet).map_err(|e|e.to_string())?;let state=State::parse(value.clone())?;
    if serde_json::to_value(&state).map_err(|e|e.to_string())?!=snapshot.dispatch {return Err("Foreign guildbox statistics observation".into());}
    Ok(Quote {nonce:owner.admission().nonce(),sequence:packet.sequence,state})
}
