//! Private state reached only from the original Actor send/remember/quiet branches.
use super::*;

pub(super) fn original(first: &Packet, second: &Packet) -> bool {
    first.sequence == second.sequence
        && first.command == second.command
        && first.data == second.data
        && first.body == second.body
        && first.tail == second.tail
        && Arc::ptr_eq(&first.body, &second.body)
        && Arc::ptr_eq(&first.tail, &second.tail)
}

pub(super) fn native(codec: &Codec, packet: &Packet) -> Result<(), Cause> {
    let bundled = Codec::bundled().map_err(|_| Cause::InvalidPacket)?;
    let key = packet.command.to_string();
    if serde_json::to_value(codec.schema.recv.get(&key)).ok()
        != serde_json::to_value(bundled.schema.recv.get(&key)).ok()
    {
        return Err(Cause::InvalidPacket);
    }
    crate::economic_resources::complete_native_packet(codec, packet)
        .map(|_| ())
        .map_err(|_| Cause::InvalidPacket)
}

impl DispatchReadState {
    pub(super) fn require_unsent_history(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        binding: &WireBinding,
    ) -> Result<(), Cause> {
        self.check()?;
        if !Arc::ptr_eq(&before.current.actor, &self.origin)
            || before.admission.nonce() != self.origin.nonce
            || before.cursor > self.cursor
        {
            return Err(Cause::ScopeChanged);
        }
        draft
            .require_read_capture(&before.context, before.saved.plan())
            .map_err(|_| Cause::ScopeChanged)?;
        binding
            .receipt_scope(draft)
            .map_err(|_| Cause::ScopeChanged)?;
        let first = before.queries.first().ok_or(Cause::ScopeChanged)?;
        let last = before.queries.last().ok_or(Cause::ScopeChanged)?;
        if last.read != Read::List || last.sent.command != 23800 || last.end_cursor > before.cursor
        {
            return Err(Cause::ScopeChanged);
        }
        let history = self.history_from(
            first
                .sent
                .cursor
                .checked_add(1)
                .ok_or(Cause::ScopeChanged)?,
        )?;
        before
            .context
            .require_read_history(&history)
            .map_err(|_| Cause::ScopeChanged)?;
        for (index, stamp) in before.queries.iter().enumerate() {
            if !Arc::ptr_eq(&stamp.actor, &self.origin)
                || !stamp.admission.same(&before.admission)
                || !self.sends.iter().any(|sent| Arc::ptr_eq(sent, &stamp.sent))
                || before.queries[..index]
                    .iter()
                    .any(|old| Arc::ptr_eq(&old.query_owner, &stamp.query_owner))
            {
                return Err(Cause::ScopeChanged);
            }
            for packet in &stamp.responses {
                self.require_original(packet)?;
            }
        }
        let mut serial = last.sent.serial;
        for sent in self
            .sends
            .iter()
            .filter(|sent| sent.serial > last.sent.serial)
        {
            if serial.checked_add(1) != Some(sent.serial)
                || !matches!(
                    sent.command,
                    1199 | 10500 | 10300 | 10400 | 11000 | 23805 | 23800
                )
                || !sent.body.is_empty()
            {
                return Err(Cause::ScopeChanged);
            }
            serial = sent.serial;
        }
        if serial != self.send_serial {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    pub(in crate::transport) fn new(nonce: crate::assets::SessionNonce) -> Self {
        Self {
            origin: Arc::new(ReadOrigin {
                nonce,
                version: AtomicU64::new(0),
                closed: AtomicBool::new(false),
            }),
            cursor: 0,
            epoch: 0,
            floor: 0,
            bytes: 0,
            at: None,
            send_serial: 0,
            send_bytes: 0,
            sends: VecDeque::new(),
            history: VecDeque::new(),
            failure: None,
            finished_bag: None,
        }
    }

    pub(super) fn check(&self) -> Result<(), Cause> {
        if let Some(cause) = self.failure {
            return Err(cause);
        }
        if self.origin.closed.load(Ordering::SeqCst) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    fn advance(&mut self) -> Result<(), Cause> {
        let old = self.origin.version.load(Ordering::SeqCst);
        let next = old
            .checked_add(1)
            .filter(|next| *next < u64::MAX)
            .ok_or(Cause::ScopeChanged)?;
        self.origin.version.store(next, Ordering::SeqCst);
        Ok(())
    }

    pub(in crate::transport) fn close(&mut self) {
        self.origin.closed.store(true, Ordering::SeqCst);
    }

    fn failed(&mut self, cause: Cause) {
        if self.failure.is_none() {
            self.failure = Some(cause);
        }
        self.close();
    }

    // A quick-battle request may change the bag before any inventory push
    // arrives. Invalidate held reads at that actor boundary without inventing
    // a packet or accepting an unexplained epoch jump.
    pub(in crate::transport) fn quickbattle_bag_invalidated(&mut self, previous: u64, cursor: u64) {
        let next = (|| {
            self.check()?;
            if self.cursor != cursor || self.epoch != previous {
                return Err(Cause::ScopeChanged);
            }
            let next = previous.checked_add(1).ok_or(Cause::ScopeChanged)?;
            self.advance()?;
            Ok(next)
        })();
        match next {
            Ok(next) => {
                self.epoch = next;
                self.finished_bag = None;
            }
            Err(cause) => self.failed(cause),
        }
    }

    fn remember_inner(
        &mut self,
        packet: &Packet,
        at: std::time::Instant,
        epoch: u64,
    ) -> Result<(), Cause> {
        self.check()?;
        if self.cursor.checked_add(1) != Some(packet.sequence)
            || self.at.is_some_and(|old| old > at)
        {
            return Err(Cause::ScopeChanged);
        }
        let expected = if matches!(packet.command, 10510..=10512) {
            self.epoch.checked_add(1).ok_or(Cause::ScopeChanged)?
        } else {
            self.epoch
        };
        if expected != epoch {
            return Err(Cause::ScopeChanged);
        }
        self.advance()?;
        self.cursor = packet.sequence;
        self.epoch = epoch;
        self.at = Some(at);
        self.bytes = self
            .bytes
            .checked_add(packet.body.len())
            .ok_or(Cause::ScopeChanged)?;
        self.history.push_back(Retained {
            packet: packet.clone(),
            at,
            epoch,
        });
        while self.history.len() > HISTORY_LIMIT || self.bytes > HISTORY_BYTES {
            let old = self.history.pop_front().ok_or(Cause::ScopeChanged)?;
            self.bytes = self
                .bytes
                .checked_sub(old.packet.body.len())
                .ok_or(Cause::ScopeChanged)?;
            self.floor = old.packet.sequence;
        }
        if packet.command == 10310 {
            return Err(Cause::Disconnected);
        }
        Ok(())
    }

    // Inactive observer failure does not replace original Actor::remember semantics.
    pub(in crate::transport) fn remember(
        &mut self,
        packet: &Packet,
        at: std::time::Instant,
        epoch: u64,
    ) {
        if let Err(cause) = self.remember_inner(packet, at, epoch) {
            self.failed(cause);
        }
    }

    fn sent_inner(&mut self, command: u16, body: &[u8], cursor: u64) -> Result<(), Cause> {
        self.check()?;
        if cursor != self.cursor || body.len() > MAX_BODY {
            return Err(Cause::ScopeChanged);
        }
        self.send_serial = self.send_serial.checked_add(1).ok_or(Cause::ScopeChanged)?;
        self.send_bytes = self
            .send_bytes
            .checked_add(body.len())
            .ok_or(Cause::ScopeChanged)?;
        self.advance()?;
        self.sends.push_back(Arc::new(OriginalSend {
            serial: self.send_serial,
            cursor,
            command,
            body: Arc::from(body),
        }));
        while self.sends.len() > HISTORY_LIMIT || self.send_bytes > HISTORY_BYTES {
            let old = self.sends.pop_front().ok_or(Cause::ScopeChanged)?;
            self.send_bytes = self
                .send_bytes
                .checked_sub(old.body.len())
                .ok_or(Cause::ScopeChanged)?;
        }
        Ok(())
    }

    // Called only AFTER the ORIGINAL write_all succeeds, before any receive/remember.
    pub(in crate::transport) fn sent(&mut self, command: u16, body: &[u8], cursor: u64) {
        if let Err(cause) = self.sent_inner(command, body, cursor) {
            self.failed(cause);
        }
    }

    pub(super) fn current(&self) -> Result<Current, Cause> {
        self.check()?;
        Ok(Current {
            actor: self.origin.clone(),
            version: self.origin.version.load(Ordering::SeqCst),
        })
    }

    pub(super) fn history_from(&self, first: u64) -> Result<VecDeque<Packet>, Cause> {
        self.check()?;
        if first == 0 || first <= self.floor || first > self.cursor {
            return Err(Cause::ScopeChanged);
        }
        let packets = self
            .history
            .iter()
            .filter(|row| row.packet.sequence >= first)
            .map(|row| row.packet.clone())
            .collect::<VecDeque<_>>();
        let mut expected = first;
        for packet in &packets {
            if packet.sequence != expected {
                return Err(Cause::ScopeChanged);
            }
            expected = expected.checked_add(1).ok_or(Cause::ScopeChanged)?;
        }
        if expected.checked_sub(1) != Some(self.cursor) {
            return Err(Cause::ScopeChanged);
        }
        Ok(packets)
    }

    pub(super) fn require_original(&self, packet: &Packet) -> Result<(), Cause> {
        if !self.history.iter().any(|row| original(&row.packet, packet)) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    pub(super) fn pending(
        &self,
        admission: &ReadAdmission,
        read: Read,
    ) -> Result<PendingRead, Cause> {
        self.check()?;
        admission.recheck_live().map_err(|_| Cause::ScopeChanged)?;
        if admission.nonce() != self.origin.nonce {
            return Err(Cause::ScopeChanged);
        }
        Ok(PendingRead {
            actor: self.origin.clone(),
            admission: admission.clone(),
            query_owner: Arc::new(()),
            read,
            cursor: self.cursor,
            serial: self.send_serial,
            epoch: self.epoch,
        })
    }

    pub(super) fn mark_sent(&self, pending: PendingRead) -> Result<SentRead, Cause> {
        self.check()?;
        let sent = self.sends.back().ok_or(Cause::ScopeChanged)?;
        if !Arc::ptr_eq(&pending.actor, &self.origin)
            || pending.cursor != self.cursor
            || pending.epoch != self.epoch
            || pending.serial.checked_add(1) != Some(sent.serial)
            || sent.serial != self.send_serial
            || sent.cursor != pending.cursor
            || sent.command != pending.read.command()
            || !sent.body.is_empty()
        {
            return Err(Cause::ScopeChanged);
        }
        pending
            .admission
            .recheck_live()
            .map_err(|_| Cause::ScopeChanged)?;
        Ok(SentRead {
            pending,
            sent: sent.clone(),
        })
    }

    pub(super) fn finish(
        &self,
        codec: &Codec,
        sent: SentRead,
        responses: Vec<Packet>,
    ) -> Result<ReadStamp, Cause> {
        self.check()?;
        if !Arc::ptr_eq(&sent.pending.actor, &self.origin)
            || sent.sent.serial != self.send_serial
            || self
                .sends
                .back()
                .is_none_or(|last| !Arc::ptr_eq(last, &sent.sent))
            || sent.sent.cursor < self.floor
            || self.cursor <= sent.sent.cursor
            || responses.is_empty()
        {
            return Err(Cause::ScopeChanged);
        }
        for response in &responses {
            native(codec, response)?;
            self.require_original(response)?;
            if response.sequence <= sent.sent.cursor || response.sequence > self.cursor {
                return Err(Cause::ScopeChanged);
            }
        }
        if sent.pending.read != Read::Bag {
            let expected = sent.pending.read.responses();
            if responses.len() != expected.len()
                || expected.iter().any(|command| {
                    responses
                        .iter()
                        .filter(|packet| packet.command == *command)
                        .count()
                        != 1
                })
            {
                return Err(Cause::InvalidPacket);
            }
            let observed = self
                .history
                .iter()
                .filter(|row| {
                    row.packet.sequence > sent.sent.cursor && expected.contains(&row.packet.command)
                })
                .collect::<Vec<_>>();
            if observed.len() != responses.len()
                || observed
                    .iter()
                    .any(|row| !responses.iter().any(|packet| original(packet, &row.packet)))
            {
                return Err(Cause::ScopeChanged);
            }
        }
        sent.pending
            .admission
            .recheck_live()
            .map_err(|_| Cause::ScopeChanged)?;
        Ok(ReadStamp {
            actor: self.origin.clone(),
            admission: sent.pending.admission,
            query_owner: sent.pending.query_owner,
            read: sent.pending.read,
            sent: sent.sent,
            responses,
            end_cursor: self.cursor,
        })
    }

    pub(super) fn bag_hook(&self, admission: &ReadAdmission) -> Result<BagHook, Cause> {
        if self.finished_bag.is_some() {
            return Err(Cause::ScopeChanged);
        }
        Ok(BagHook {
            pending: Some(self.pending(admission, Read::Bag)?),
            sent: None,
            collection: Some(PageCollection::new()),
            packets: Vec::new(),
            last_related: None,
        })
    }

    pub(in crate::transport) fn bag_sent(&self, hook: &mut BagHook) -> Result<(), Failure> {
        if hook.sent.is_some() {
            return Err(Cause::ScopeChanged.into());
        }
        let pending = hook.pending.take().ok_or(Cause::ScopeChanged)?;
        hook.sent = Some(self.mark_sent(pending).map_err(Failure::from)?);
        Ok(())
    }

    pub(in crate::transport) fn bag_related(
        &self,
        hook: &mut BagHook,
        codec: &Codec,
        packet: &Packet,
    ) -> Result<(), Failure> {
        let sent = hook.sent.as_ref().ok_or(Cause::ScopeChanged)?;
        let row = self
            .history
            .back()
            .filter(|row| original(&row.packet, packet))
            .ok_or(Cause::ScopeChanged)?;
        if self.epoch != sent.pending.epoch || row.epoch != sent.pending.epoch {
            return Err(Cause::ScopeChanged.into());
        }
        hook.collection
            .as_mut()
            .ok_or(Cause::ScopeChanged)?
            .push(codec, packet)
            .map_err(|_| Failure::from(Cause::InvalidPacket))?;
        hook.last_related = Some(row.at);
        hook.packets.push(packet.clone());
        Ok(())
    }

    // Only the exact successful quiet branch of ORIGINAL collect_bag calls this.
    pub(in crate::transport) fn bag_quiet(
        &mut self,
        codec: &Codec,
        hook: BagHook,
        at: std::time::Instant,
        buffer_empty: bool,
        epoch: u64,
    ) -> Result<(), Failure> {
        self.check().map_err(Failure::from)?;
        let last = hook.last_related.ok_or(Cause::ScopeChanged)?;
        let sent = hook.sent.ok_or(Cause::ScopeChanged)?;
        if !buffer_empty
            || epoch != self.epoch
            || epoch != sent.pending.epoch
            || at
                .checked_duration_since(last)
                .is_none_or(|elapsed| elapsed < QUIET)
            || self.at.is_some_and(|previous| previous > at)
            || self.finished_bag.is_some()
            || self.history.iter().any(|row| {
                row.packet.sequence > sent.sent.cursor && row.epoch != sent.pending.epoch
            })
        {
            return Err(Cause::ScopeChanged.into());
        }
        let page = hook
            .collection
            .ok_or(Cause::ScopeChanged)?
            .finish()
            .map_err(|_| Failure::from(Cause::InvalidPacket))?;
        let stamp = self
            .finish(codec, sent, hook.packets)
            .map_err(Failure::from)?;
        self.finished_bag = Some(NativeBagQuiet {
            stamp,
            page: Arc::new(page),
            epoch,
            quiet_at: at,
            last_related: last,
        });
        Ok(())
    }

    pub(super) fn take_bag(&mut self, admission: &ReadAdmission) -> Result<NativeBagQuiet, Cause> {
        let bag = self.finished_bag.take().ok_or(Cause::ScopeChanged)?;
        if !bag.stamp.admission.same(admission)
            || !Arc::ptr_eq(&bag.stamp.actor, &self.origin)
            || bag.stamp.end_cursor != self.cursor
            || bag.epoch != self.epoch
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(bag)
    }

    pub(super) fn before_history(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        wire_cursor: u64,
    ) -> Result<VecDeque<Packet>, Cause> {
        before
            .admission
            .recheck_live()
            .map_err(|_| Cause::ScopeChanged)?;
        self.retained_before_history(before, draft, wire_cursor)
    }

    /// Historical custody only; it cannot authorize another native read or mutation.
    pub(super) fn retained_before_history(
        &self,
        before: &BeforeRead,
        draft: &Draft,
        wire_cursor: u64,
    ) -> Result<VecDeque<Packet>, Cause> {
        self.check()?;
        if !Arc::ptr_eq(&before.current.actor, &self.origin)
            || before.admission.nonce() != self.origin.nonce
            || before.cursor > self.cursor
            || before.bag.end_cursor() >= before.context.read_anchors()[0].sequence
        {
            return Err(Cause::ScopeChanged);
        }
        draft
            .require_read_capture(&before.context, before.saved.plan())
            .map_err(|_| Cause::ScopeChanged)?;
        let first = before.queries.first().ok_or(Cause::ScopeChanged)?;
        let expected: &[Read] = if before.admission.entry() == Entry::Daily {
            &[
                Read::Clock,
                Read::Bag,
                Read::Clock,
                Read::Daily,
                Read::Initial,
                Read::Roster,
                Read::Activity,
                Read::List,
            ]
        } else {
            &[
                Read::Clock,
                Read::Bag,
                Read::Clock,
                Read::Initial,
                Read::Roster,
                Read::Activity,
                Read::List,
            ]
        };
        if before.queries.len() != expected.len()
            || first.read != Read::Clock
            || first.end_cursor > before.bag.request_cursor()
            || first.sent.cursor >= before.bag.end_cursor()
            || !Arc::ptr_eq(
                &before.queries[1].query_owner,
                &before.bag.stamp.query_owner,
            )
        {
            return Err(Cause::ScopeChanged);
        }
        // The original clock really precedes the bag. Retain that earlier chain, not a new baseline.
        let history = self.history_from(
            first
                .sent
                .cursor
                .checked_add(1)
                .ok_or(Cause::ScopeChanged)?,
        )?;
        before
            .context
            .require_read_history(&history)
            .map_err(|_| Cause::ScopeChanged)?;
        for (index, stamp) in before.queries.iter().enumerate() {
            if !stamp.admission.same(&before.admission)
                || !Arc::ptr_eq(&stamp.actor, &self.origin)
                || stamp.read != expected[index]
                || index > 0 && stamp.sent.cursor < before.bag.request_cursor()
                || stamp.end_cursor > before.cursor
                || !self.sends.iter().any(|sent| Arc::ptr_eq(sent, &stamp.sent))
                || before.queries[..index]
                    .iter()
                    .any(|old| Arc::ptr_eq(&old.query_owner, &stamp.query_owner))
            {
                return Err(Cause::ScopeChanged);
            }
            if index > 0 {
                let previous = &before.queries[index - 1];
                if previous.sent.serial.checked_add(1) != Some(stamp.sent.serial)
                    || previous.end_cursor > stamp.sent.cursor
                {
                    return Err(Cause::ScopeChanged);
                }
            }
            for packet in &stamp.responses {
                self.require_original(packet)?;
            }
        }
        let initial = if before.daily.is_some() { 4 } else { 3 };
        let stamps = [
            (&before.queries[initial], 10301),
            (&before.queries[initial], 10302),
            (&before.queries[initial + 1], 11000),
            (&before.queries[initial + 2], 23805),
            (&before.queries[initial + 3], 23800),
        ];
        for (anchor, (stamp, command)) in before.context.read_anchors().iter().zip(stamps) {
            if !stamp
                .responses
                .iter()
                .any(|packet| packet.command == command && original(packet, anchor))
            {
                return Err(Cause::ScopeChanged);
            }
        }
        if let Some(daily) = &before.daily {
            if history.iter().any(|packet| {
                packet.sequence > daily.stamp.end_cursor
                    && packet.sequence <= wire_cursor
                    && matches!(packet.command, 10400 | 10403 | 10409)
            }) {
                return Err(Cause::ScopeChanged);
            }
        }
        Ok(history)
    }

    pub(super) fn mutation_send(
        &self,
        draft: &Draft,
        binding: &WireBinding,
        ack: &Packet,
        codec: &Codec,
    ) -> Result<Arc<OriginalSend>, Cause> {
        let cursor = binding
            .read_recorded_cursor(draft)
            .map_err(|_| Cause::ScopeChanged)?;
        self.require_original(ack)?;
        native(codec, ack)?;
        let body = draft
            .read_expected_body(codec)
            .map_err(|_| Cause::InvalidPacket)?;
        let sends = self
            .sends
            .iter()
            .filter(|sent| sent.cursor >= cursor && matches!(sent.command, 23802..=23806))
            .collect::<Vec<_>>();
        if sends.len() != 1
            || sends[0].cursor != cursor
            || sends[0].command != draft.kind().command()
            || sends[0].body.as_ref() != body.as_slice()
            || ack.command != draft.kind().command()
            || ack.sequence <= cursor
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(sends[0].clone())
    }
}
