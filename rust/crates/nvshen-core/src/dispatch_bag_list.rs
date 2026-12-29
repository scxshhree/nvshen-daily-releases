//! Child of dispatch_execute::native, preserving the original private list frames.
use super::*;
use crate::dispatch_execute::bag::{original_packet, BagError, BagResult};

impl Context {
    pub(crate) fn oldest_for_bag(&self) -> u64 {
        self.oldest
    }
}

impl ListTransition {
    pub(crate) fn check_bag_native_history(
        &self, codec: &Codec, history: &VecDeque<Packet>,
    ) -> BagResult<()> {
        let context = self.draft.context();
        let first = context.oldest;
        let last = history.back().ok_or(BagError::History)?.sequence;
        if last < self.after_cursor() {
            return Err(BagError::History);
        }
        let packets = history.iter().filter(|packet| packet.sequence >= first).collect::<Vec<_>>();
        let mut expected = first;
        for packet in &packets {
            if packet.sequence != expected {
                return Err(BagError::History);
            }
            expected = expected.checked_add(1).ok_or(BagError::History)?;
        }
        if expected.checked_sub(1) != Some(last) {
            return Err(BagError::History);
        }
        for original in [
            &context.role_packet, &context.assets_packet, &context.roster_packet,
            &context.activity_packet, &context.orders.packet, &self.ack, &self.after.packet,
        ] {
            if !packets.iter().any(|packet| original_packet(packet, original)) {
                return Err(BagError::Foreign);
            }
        }
        let mut native_time = context.now;
        for packet in packets.into_iter().filter(|packet| packet.sequence > self.wire_cursor()) {
            if matches!(packet.command,1199 | 10102) {
                let value = complete_native_packet(codec,packet).map_err(|_| BagError::Packet)?;
                let key = if packet.command == 1199 { "time" } else { "timestamp" };
                let time = i64::from(integer(value,key).map_err(|_| BagError::Packet)?);
                if time < native_time
                    || crate::spending::server_day(time).ok() != Some(context.day)
                {
                    return Err(BagError::DispatchChanged);
                }
                native_time = time;
            }
            if packet.sequence <= self.after_cursor() {
                continue;
            }
            match packet.command {
                23800 => {
                    let state = State::parse(
                        frame(codec, packet, 23800)
                            .map_err(|_| BagError::Packet)?,
                    ).map_err(|_| BagError::Packet)?;
                    if state != *self.after_state() {
                        return Err(BagError::DispatchChanged);
                    }
                }
                23801..=23806 | 11001..=11099 | 16607 | 10310 => {
                    return Err(BagError::DispatchChanged);
                }
                10301 | 11000 => {
                    unchanged_role_or_roster(codec, packet, context)
                        .map_err(|_| BagError::DispatchChanged)?;
                }
                _ => {}
            }
        }
        self.after_state().check_maturation(native_time)
            .map_err(|_| BagError::DispatchChanged)?;
        Ok(())
    }
}
