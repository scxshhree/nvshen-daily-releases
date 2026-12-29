//! Child of dispatch_execute; exact original receive allocations, not equal JSON, bind the draft.
use super::*;
use std::collections::VecDeque;

fn original(first: &Packet, second: &Packet) -> bool {
    same_packet(first, second)
        && Arc::ptr_eq(&first.body, &second.body)
        && Arc::ptr_eq(&first.tail, &second.tail)
}

impl Context {
    pub(crate) fn read_anchors(&self) -> [&Packet; 5] {
        [
            &self.role_packet, &self.assets_packet, &self.roster_packet,
            &self.activity_packet, &self.orders.packet,
        ]
    }

    pub(crate) fn same_read_capture(&self, other: &Self) -> bool {
        self.nonce == other.nonce
            && self.identity == other.identity
            && self.day == other.day
            && self.now == other.now
            && self.read_anchors().iter().zip(other.read_anchors())
                .all(|(first, second)| original(first, second))
    }

    pub(crate) fn require_read_history(&self, history: &VecDeque<Packet>) -> Result<()> {
        for anchor in self.read_anchors() {
            if !history.iter().any(|packet| original(packet, anchor)) {
                return Err("An original actor dispatch anchor allocation was replaced".into());
            }
        }
        Ok(())
    }

    pub(crate) fn check_read_current(
        &self, codec: &Codec, history: &VecDeque<Packet>, cursor: u64, now: i64,
    ) -> Result<()> {
        if cursor < self.orders.sequence() || now < self.now
            || crate::spending::server_day(now).ok() != Some(self.day)
        {
            return Err("The original actor read crossed its native cursor or day".into());
        }
        self.orders.state().check_maturation(now)?;
        self.require_read_history(history)?;
        let packets = history.iter().filter(|packet| packet.sequence >= self.oldest)
            .collect::<Vec<_>>();
        if packets.len() > 128 || packets.is_empty()
            || packets.last().is_none_or(|packet| packet.sequence != cursor)
        {
            return Err("The original draft receive window was evicted or exceeded".into());
        }
        let mut assets = self.assets.clone();
        for (offset, packet) in packets.iter().enumerate() {
            if packet.sequence != self.oldest + offset as u64 {
                return Err("The original draft receive window is not contiguous".into());
            }
            complete_native_packet(codec, packet).map_err(|error| error.to_string())?;
            if self.read_anchors().iter().any(|anchor| original(packet, anchor)) { continue; }
            match packet.command {
                10301 if packet.sequence > self.role_packet.sequence => {
                    if frame(codec, packet, 10301)? != frame(codec, &self.role_packet, 10301)? {
                        return Err("The selected role changed during native reads".into());
                    }
                }
                10302 if packet.sequence > self.assets_packet.sequence => {
                    assets = Snapshot::full(packet.sequence, Some(frame(codec, packet, 10302)?));
                    if assets.data != self.assets.data {
                        return Err("The original dispatch assets changed during native reads".into());
                    }
                }
                10305 if packet.sequence > self.assets_packet.sequence => {
                    let value = frame(codec, packet, 10305)?;
                    assets.apply(packet.sequence, Some(&value));
                    if assets.data.is_none() || assets.data != self.assets.data {
                        return Err("The original dispatch assets changed during native reads".into());
                    }
                }
                11000 if packet.sequence > self.roster_packet.sequence => {
                    if frame(codec, packet, 11000)? != frame(codec, &self.roster_packet, 11000)? {
                        return Err("The original complete roster changed during native reads".into());
                    }
                }
                23800 if packet.sequence > self.orders.sequence() => {
                    if State::parse(frame(codec, packet, 23800)?)? != *self.orders.state() {
                        return Err("The original dispatch list changed during native reads".into());
                    }
                }
                23805 if packet.sequence > self.activity_packet.sequence => {
                    if frame(codec, packet, 23805)? != frame(codec, &self.activity_packet, 23805)? {
                        return Err("The original dispatch activity changed during native reads".into());
                    }
                }
                10510..=10512 if crate::spending::is_full_approval_active() => {}
                23801..=23804 | 23806 | 10500 | 10504 | 10510..=10512 | 11001..=11099 | 16607 => {
                    return Err("A native input changed during the protected before-state read".into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Draft {
    pub(crate) fn require_read_capture(&self, context: &Context, plan: &Plan) -> Result<()> {
        if !self.context().same_read_capture(context) || self.origin.plan != *plan {
            return Err("The draft does not belong to this original actor read and whole saved plan".into());
        }
        Ok(())
    }

    pub(crate) fn read_expected_body(&self, codec: &Codec) -> Result<Vec<u8>> {
        let values = if let Some(selection) = self.selection() {
            json!({
                "order_id":selection.order_id(),
                "assign_ids":selection.partner_ids().iter()
                    .map(|id| json!({"partner_id":id})).collect::<Vec<_>>()
            })
        } else {
            json!({})
        };
        codec.encode(self.kind().command(), &values).map_err(|error| error.to_string())
    }
}
