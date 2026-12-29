//! Durable structural replay only; no stored packet can recreate native Actor custody.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct AcceptedAck {
    wire_cursor: u64,
    packet: StoredFrame,
}
impl AcceptedAck {
    pub(crate) fn capture(draft: &Draft, wire_cursor: u64, ack: &Packet) -> Result<Self> {
        let captured = Self {
            wire_cursor,
            packet: StoredFrame::capture(ack),
        };
        captured.check(draft)?;
        Ok(captured)
    }
    fn check(&self, draft: &Draft) -> Result<()> {
        let codec = Codec::bundled().map_err(|error| error.to_string())?;
        let ack = self.packet.packet(codec)?;
        let value = frame(codec, &ack, draft.kind().command())?;
        if ack.command != draft.kind().command()
            || value["flag"] != 1
            || value.as_object().is_none_or(|row| row.len() != 2)
            || value["msg"].as_str().is_none()
            || self.wire_cursor < draft.context().orders().sequence()
            || ack.sequence <= self.wire_cursor
        {
            return Err("Stored dispatch ACK is not the accepted original action window".into());
        }
        Ok(())
    }
    pub(crate) fn validate(&self, original: &StoredDraft, settings: &Value) -> Result<()> {
        self.check(&original.replay(settings)?)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct IndependentList {
    ack: AcceptedAck,
    after_cursor: u64,
    native_time: i64,
    history: Vec<StoredFrame>,
}
impl IndependentList {
    pub(crate) fn capture(
        transition: &ListTransition,
        history: &VecDeque<Packet>,
        native_time: i64,
    ) -> Result<Self> {
        let ack = history
            .iter()
            .find(|packet| packet.sequence == transition.ack_cursor())
            .ok_or("Original dispatch ACK is missing from retained history")?;
        Ok(Self {
            ack: AcceptedAck::capture(transition.draft(), transition.wire_cursor(), ack)?,
            after_cursor: transition.after_cursor(),
            native_time,
            history: history
                .iter()
                .filter(|packet| {
                    (transition.draft().context().oldest_for_bag()..=transition.after_cursor())
                        .contains(&packet.sequence)
                })
                .map(StoredFrame::capture)
                .collect(),
        })
    }
    pub(crate) fn ack(&self) -> &AcceptedAck {
        &self.ack
    }
    pub(crate) fn validate(&self, original: &StoredDraft, settings: &Value) -> Result<()> {
        self.replay(original, settings).map(|_| ())
    }
    pub(crate) fn replay(
        &self,
        original: &StoredDraft,
        settings: &Value,
    ) -> Result<ListTransition> {
        if self.history.is_empty() || self.history.len() > 128 {
            return Err("Stored dispatch progress history is missing or excessive".into());
        }
        let codec = Codec::bundled().map_err(|error| error.to_string())?;
        let draft = original.replay(settings)?;
        self.ack.check(&draft)?;
        let history = self
            .history
            .iter()
            .map(|frame| frame.packet(codec))
            .collect::<Result<VecDeque<_>>>()?;
        let ack = self.ack.packet.packet(codec)?;
        let after = history
            .iter()
            .find(|packet| packet.sequence == self.after_cursor)
            .ok_or("Stored independent list is missing from its complete history")?;
        if history.back().map(|packet| packet.sequence) != Some(self.after_cursor)
            || crate::spending::server_day(self.native_time).ok() != Some(original.day())
        {
            return Err("Stored native dispatch list time/window changed".into());
        }
        let list = OrderList::observe(codec, draft.nonce(), after)?;
        ListTransition::recognize(
            &draft,
            codec,
            draft.nonce(),
            self.ack.wire_cursor,
            &ack,
            &list,
            &history,
            self.native_time,
            &Rules::from_pinned(CONFIG)?,
        )
    }
    pub(crate) fn native_time(&self) -> i64 {
        self.native_time
    }
    pub(crate) fn require_same_history(&self, history: &VecDeque<Packet>) -> Result<()> {
        for frame in &self.history {
            let packet = history
                .iter()
                .find(|packet| packet.sequence == frame.sequence)
                .ok_or("A stored independent-list packet is missing from the resource chain")?;
            if StoredFrame::capture(packet) != *frame {
                return Err("Stored resource history differs from the independent list".into());
            }
        }
        Ok(())
    }
}
