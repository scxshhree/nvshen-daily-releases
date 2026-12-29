//! Original send/receive custody, separate from the diagnostic cache and battle arm.
use super::*;

pub(super) fn original(first: &Packet, second: &Packet) -> bool {
    first.sequence == second.sequence && first.command == second.command
        && first.body == second.body && first.tail == second.tail && first.data == second.data
        && Arc::ptr_eq(&first.body, &second.body) && Arc::ptr_eq(&first.tail, &second.tail)
}

pub(super) fn native<'a>(codec: &Codec, packet: &'a Packet) -> Result<&'a Value, Cause> {
    let bundled = Codec::bundled().map_err(|_| Cause::InvalidPacket)?;
    let key = packet.command.to_string();
    if serde_json::to_value(codec.schema.recv.get(&key)).ok()
        != serde_json::to_value(bundled.schema.recv.get(&key)).ok()
    {
        return Err(Cause::InvalidPacket);
    }
    crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| Cause::InvalidPacket)
}

fn number(value: &Value, key: &str) -> Result<u32, Cause> {
    value.get(key).and_then(Value::as_u64).and_then(|number| u32::try_from(number).ok())
        .ok_or(Cause::InvalidPacket)
}

impl Drop for ReadState {
    fn drop(&mut self) {
        self.origin.closed.store(true, Ordering::SeqCst);
    }
}

impl ReadState {
    pub(in crate::transport) fn new(
        nonce: crate::assets::SessionNonce, diagnostic: Arc<CloseState>,
    ) -> Self {
        Self {
            origin:Arc::new(Origin {
                nonce, diagnostic, version:AtomicU64::new(0), closed:AtomicBool::new(false),
                input_version:Arc::new(AtomicU64::new(0)),
            }),
            cursor:0, serial:0, latest_role:None, latest_power:None, latest_state:None,
            latest_combat:None, clock:None,
            at:None, in_flight:None, window:None, action:None, failure:None,
        }
    }

    pub(super) fn check(&self) -> Result<(), Cause> {
        if let Some(cause) = self.failure { return Err(cause); }
        if self.origin.closed.load(Ordering::SeqCst) || self.origin.diagnostic.get().is_some() {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    fn advance(&self) -> Result<(), Cause> {
        let next = self.origin.version.load(Ordering::SeqCst).checked_add(1)
            .filter(|next| *next < u64::MAX).ok_or(Cause::ScopeChanged)?;
        self.origin.version.store(next, Ordering::SeqCst);
        Ok(())
    }

    fn fail(&mut self, cause: Cause) {
        if self.failure.is_none() { self.failure = Some(cause); }
        self.close();
    }

    pub(in crate::transport) fn close(&mut self) {
        self.origin.closed.store(true, Ordering::SeqCst);
    }

    pub(in crate::transport) fn input_counter(&self) -> Arc<AtomicU64> {
        self.origin.input_version.clone()
    }

    pub(in crate::transport) fn input_seen(&mut self) {
        if let Err(failure) = super::input_seen(&self.origin.input_version) {
            self.fail(failure.cause);
        }
    }

    pub(in crate::transport) fn remember(
        &mut self, codec: &Codec, packet: &Packet, at: std::time::Instant,
        activity_epoch: u64, inventory_epoch: u64, clock: Option<&NativeClock>,
    ) {
        if let Err(cause) = self.remember_inner(
            codec, packet, at, activity_epoch, inventory_epoch, clock,
        ) {
            self.fail(cause);
        }
    }

    fn remember_inner(
        &mut self, codec: &Codec, packet: &Packet, at: std::time::Instant,
        activity_epoch: u64, inventory_epoch: u64, clock: Option<&NativeClock>,
    ) -> Result<(), Cause> {
        self.check()?;
        self.advance()?;
        if self.cursor.checked_add(1) != Some(packet.sequence)
            || self.at.is_some_and(|previous| at < previous) || self.in_flight.is_some()
        {
            return Err(Cause::ScopeChanged);
        }
        self.cursor = packet.sequence;
        self.at = Some(at);
        // Every original native clock participates, even outside an active read window.
        // A ready drain must not conceal an intermediate forward-then-back sample.
        if matches!(packet.command, 1199 | 10102) {
            native(codec, packet)?;
            let observed = clock.ok_or(Cause::ScopeChanged)?.observation(self.origin.nonce)?;
            let continued = match &self.clock {
                Some(previous) => observed.continue_from(previous)?,
                None => observed,
            };
            self.clock = Some(continued);
        }
        match packet.command {
            10301 => self.latest_role = Some(packet.clone()),
            // Keep a malformed newest power packet too. It can never expose an older fallback.
            10306 => self.latest_power = Some(packet.clone()),
            13030 => self.latest_state = Some(packet.clone()),
            20030 => self.latest_combat = Some(packet.clone()),
            _ => {}
        }
        let action_written = self.action.as_ref().is_some_and(
            super::action::ActionOwner::write_started,
        );
        if let Some(window) = &mut self.window {
            let bytes = window.bytes.checked_add(packet.body.len())
                .and_then(|bytes| bytes.checked_add(6)).ok_or(Cause::ScopeChanged)?;
            if window.frames.len() >= HISTORY_FRAMES || bytes > HISTORY_BYTES {
                return Err(Cause::ScopeChanged);
            }
            window.frames.push(Retained {
                packet:packet.clone(), at, original_at:Instant::now(), native:self.clock.clone(),
                activity_epoch, inventory_epoch,
            });
            window.bytes = bytes;
            if activity_epoch != window.activity_epoch
                || (!action_written && inventory_epoch != window.inventory_epoch)
            {
                return Err(Cause::ScopeChanged);
            }
            if matches!(packet.command, 1199 | 10301 | 10302 | 10305 | 10306 | 13030 | 20030) {
                native(codec, packet)?;
            }
            if packet.command == 10301 {
                let data = native(codec, packet)?;
                let role = window.admission.role();
                if data["rid"].as_u64() != Some(u64::from(role.rid))
                    || data["srv_id"].as_str() != Some(role.server_id.as_str())
                    || data["name"].as_str() != Some(role.name.as_str())
                {
                    return Err(Cause::ScopeChanged);
                }
            }
            if packet.command == 20030 {
                StonedunCombatState::from_packet(codec, packet).map_err(|_| Cause::InvalidPacket)?;
            }
        }
        if packet.command == 10310 { return Err(Cause::Disconnected); }
        Ok(())
    }

    /// Called immediately before the ORIGINAL write_all, including signature bytes.
    pub(in crate::transport) fn sending(
        &mut self, command: u16, body: &[u8], wire: &[u8], cursor: u64,
    ) {
        let checked = (|| {
            self.check()?;
            self.advance()?;
            if self.cursor != cursor || self.in_flight.is_some() || body.len() > MAX_BODY
                || wire.is_empty() || wire.len() > MAX_BODY + 4096
            {
                return Err(Cause::ScopeChanged);
            }
            self.in_flight = Some(InFlight {
                command, cursor, body:Arc::from(body), wire:Arc::from(wire),
            });
            Ok(())
        })();
        if let Err(cause) = checked { self.fail(cause); }
    }

    /// Called only after that exact ORIGINAL write_all succeeded.
    pub(in crate::transport) fn sent(&mut self, command: u16, body: &[u8], cursor: u64) {
        let checked = (|| {
            self.check()?;
            let pending = self.in_flight.take().ok_or(Cause::ScopeChanged)?;
            if pending.command != command || pending.cursor != cursor || self.cursor != cursor
                || pending.body.as_ref() != body
            {
                return Err(Cause::ScopeChanged);
            }
            self.serial = self.serial.checked_add(1).ok_or(Cause::ScopeChanged)?;
            if let Some(window) = &mut self.window {
                if window.sends.len() >= HISTORY_FRAMES { return Err(Cause::ScopeChanged); }
                window.bytes = window.bytes.checked_add(pending.wire.len())
                    .filter(|bytes| *bytes <= HISTORY_BYTES).ok_or(Cause::ScopeChanged)?;
                window.sends.push(Arc::new(OriginalSend {
                    serial:self.serial, cursor, command, body:pending.body, wire:pending.wire,
                }));
            }
            Ok(())
        })();
        if let Err(cause) = checked { self.fail(cause); }
    }

    pub(super) fn begin(
        &mut self, admission: &ReadAdmission, cursor: u64, activity_epoch: u64, inventory_epoch: u64,
    ) -> Result<(), Cause> {
        self.check()?;
        admission.recheck().map_err(|_| Cause::ScopeChanged)?;
        if admission.nonce() != self.origin.nonce || cursor == 0 || self.cursor != cursor
            || self.in_flight.is_some()
        {
            return Err(Cause::ScopeChanged);
        }
        self.advance()?;
        self.window = Some(Window {
            owner:Arc::new(()), admission:admission.clone(), first_cursor:cursor,
            first_serial:self.serial, activity_epoch, inventory_epoch,
            frames:Vec::new(), sends:Vec::new(), bytes:0, baseline:None,
        });
        Ok(())
    }

    pub(super) fn window(&self) -> Result<&Window, Cause> {
        self.check()?;
        if self.in_flight.is_some() { return Err(Cause::ScopeChanged); }
        self.window.as_ref().ok_or(Cause::ScopeChanged)
    }

    pub(super) fn pending(&self, admission: &ReadAdmission, read: Read) -> Result<Pending, Cause> {
        let window = self.window()?;
        admission.recheck().map_err(|_| Cause::ScopeChanged)?;
        if !window.admission.same(admission) { return Err(Cause::ScopeChanged); }
        Ok(Pending {
            origin:self.origin.clone(), window:window.owner.clone(), admission:admission.clone(),
            owner:Arc::new(()), read, cursor:self.cursor, serial:self.serial,
        })
    }

    pub(super) fn mark_sent(&self, pending: Pending) -> Result<Sent, Cause> {
        let window = self.window()?;
        let outbound = window.sends.last().ok_or(Cause::ScopeChanged)?;
        if !Arc::ptr_eq(&pending.origin, &self.origin)
            || !Arc::ptr_eq(&pending.window, &window.owner)
            || !pending.admission.same(&window.admission)
            || pending.serial.checked_add(1) != Some(self.serial)
            || outbound.serial != self.serial || outbound.cursor != pending.cursor
            || self.cursor != pending.cursor || outbound.command != pending.read.command()
            || !outbound.body.is_empty()
        {
            return Err(Cause::ScopeChanged);
        }
        pending.admission.recheck().map_err(|_| Cause::ScopeChanged)?;
        Ok(Sent { pending, outbound:outbound.clone() })
    }

    pub(super) fn require_original(&self, packet: &Packet) -> Result<(), Cause> {
        if self.window()?.frames.iter().any(|row| original(&row.packet, packet)) {
            Ok(())
        } else {
            Err(Cause::ScopeChanged)
        }
    }

    pub(super) fn finish_query(
        &mut self, codec: &Codec, sent: Sent, responses: Vec<Packet>,
    ) -> Result<QueryStamp, Cause> {
        let window = self.window()?;
        if !Arc::ptr_eq(&sent.pending.origin, &self.origin)
            || !Arc::ptr_eq(&sent.pending.window, &window.owner)
            || !sent.pending.admission.same(&window.admission)
            || sent.outbound.serial != self.serial
            || window.sends.last().is_none_or(|last| !Arc::ptr_eq(last, &sent.outbound))
            || responses.len() != sent.pending.read.responses().len()
        {
            return Err(Cause::ScopeChanged);
        }
        for command in sent.pending.read.responses() {
            if responses.iter().filter(|packet| packet.command == *command).count() != 1 {
                return Err(Cause::InvalidPacket);
            }
        }
        for packet in &responses {
            native(codec, packet)?;
            self.require_original(packet)?;
            if packet.sequence <= sent.outbound.cursor || packet.sequence > self.cursor {
                return Err(Cause::ScopeChanged);
            }
        }
        sent.pending.admission.recheck().map_err(|_| Cause::ScopeChanged)?;
        if sent.pending.read == Read::Initial {
            let baseline = responses.iter().find(|packet| packet.command == 10302)
                .ok_or(Cause::InvalidPacket)?.clone();
            let window = self.window.as_mut().ok_or(Cause::ScopeChanged)?;
            if window.baseline.is_some() { return Err(Cause::ScopeChanged); }
            window.baseline = Some(baseline);
        }
        Ok(QueryStamp {
            origin:self.origin.clone(), window:sent.pending.window,
            admission:sent.pending.admission, owner:sent.pending.owner,
            read:sent.pending.read, outbound:sent.outbound, responses, end_cursor:self.cursor,
        })
    }

    pub(super) fn history(&self, admission: &ReadAdmission) -> Result<&[Retained], Cause> {
        let window = self.window()?;
        if !window.admission.same(admission) || window.frames.is_empty()
            || window.frames.len() > HISTORY_FRAMES || window.bytes > HISTORY_BYTES
        {
            return Err(Cause::ScopeChanged);
        }
        let mut cursor = window.first_cursor;
        let mut at = None;
        for row in &window.frames {
            if cursor.checked_add(1) != Some(row.packet.sequence)
                || at.is_some_and(|previous| row.at < previous)
                || row.activity_epoch != window.activity_epoch
                || row.inventory_epoch != window.inventory_epoch
            {
                return Err(Cause::ScopeChanged);
            }
            cursor = row.packet.sequence;
            at = Some(row.at);
        }
        if cursor != self.cursor { return Err(Cause::ScopeChanged); }
        Ok(&window.frames)
    }

    pub(super) fn check_queries(
        &self, admission: &ReadAdmission, queries: &[QueryStamp], has_combat: bool,
    ) -> Result<(), Cause> {
        let expected: &[Read] = if has_combat {
            &[Read::Clock, Read::Initial, Read::State, Read::Combat, Read::Clock]
        } else {
            &[Read::Clock, Read::Initial, Read::State, Read::Clock]
        };
        let expected=if admission.complete_daily_step().is_some() && queries.first().is_some_and(|q|q.read==Read::Initial) {
            &expected[1..]
        }else{expected};
        let window = self.window()?;
        self.history(admission)?;
        if queries.len() != expected.len() || window.sends.len() != queries.len() {
            return Err(Cause::ScopeChanged);
        }
        let mut serial = window.first_serial;
        let mut cursor = window.first_cursor;
        for (index, (query, expected)) in queries.iter().zip(expected).enumerate() {
            if query.read != *expected
                || !Arc::ptr_eq(&query.origin, &self.origin)
                || !Arc::ptr_eq(&query.window, &window.owner)
                || !query.admission.same(admission)
                || !Arc::ptr_eq(&query.outbound, &window.sends[index])
                || serial.checked_add(1) != Some(query.outbound.serial)
                || cursor > query.outbound.cursor || query.end_cursor > self.cursor
                || queries[..index].iter().any(|old| Arc::ptr_eq(&old.owner, &query.owner))
            {
                return Err(Cause::ScopeChanged);
            }
            for packet in &query.responses { self.require_original(packet)?; }
            serial = query.outbound.serial;
            cursor = query.end_cursor;
        }
        if serial != self.serial { return Err(Cause::ScopeChanged); }
        Ok(())
    }

    pub(super) fn wallet(
        &self, codec: &Codec, admission: &ReadAdmission,
        native_wallet: &crate::assets::WalletSnapshot, native_coin: &crate::assets::CoinSnapshot,
    ) -> Result<Wallet, Cause> {
        let window = self.window()?;
        let baseline = window.baseline.as_ref().ok_or(Cause::ScopeChanged)?;
        self.require_original(baseline)?;
        let mut latest_full = baseline.clone();
        let mut assets = crate::assets::Snapshot::full(
            baseline.sequence, Some(native(codec, baseline)?.clone()),
        );
        let start = baseline.sequence;
        for row in self.history(admission)?.iter().filter(|row| row.packet.sequence > start) {
            match row.packet.command {
                10302 => {
                    assets = crate::assets::Snapshot::full(
                        row.packet.sequence, Some(native(codec, &row.packet)?.clone()),
                    );
                    latest_full = row.packet.clone();
                }
                10305 => {
                    assets.apply(row.packet.sequence, Some(native(codec, &row.packet)?));
                }
                _ => {}
            }
            if assets.data.is_none() { return Err(Cause::InvalidPacket); }
        }
        let data = assets.data.as_ref().ok_or(Cause::InvalidPacket)?;
        let (gold, red_gold, coin, level) = (
            number(data, "gold")?, number(data, "red_gold")?,
            number(data, "coin")?, number(data, "lev")?,
        );
        let wallet = native_wallet.values().ok_or(Cause::ScopeChanged)?;
        let coins = native_coin.values().ok_or(Cause::ScopeChanged)?;
        if level == 0 || native_wallet.session_nonce() != self.origin.nonce
            || native_coin.session_nonce() != self.origin.nonce
            || native_coin.cursor() != self.cursor
            || wallet.full_baseline().sequence() != latest_full.sequence
            || coins.full_baseline().sequence() != latest_full.sequence
            || wallet.gold().value() != gold || wallet.red_gold().value() != red_gold
            || coins.coin().value() != coin
            || native_wallet.last_invalidation()
                .is_some_and(|invalid| invalid.observation().sequence() >= start)
            || native_coin.last_invalidation()
                .is_some_and(|invalid| invalid.observation().sequence() >= start)
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(Wallet {
            baseline:baseline.clone(), latest_full, gold, red_gold, coin, level,
        })
    }

    pub(super) fn current(&self) -> Result<Current, Cause> {
        self.window()?;
        Ok(Current {
            origin:self.origin.clone(), version:self.origin.version.load(Ordering::SeqCst),
            input_version:self.origin.input_version.load(Ordering::SeqCst),
        })
    }
}
