//! Actor-only original send/frame custody. History overflow refuses; nothing is evicted.
use super::*;

pub(super) fn native<'a>(codec: &Codec, packet: &'a Packet) -> Result<&'a Value, Cause> {
    let canonical = Codec::bundled().map_err(|_| Cause::InvalidPacket)?;
    let key = packet.command.to_string();
    if codec.schema.recv.get(&key) != canonical.schema.recv.get(&key)
    {
        return Err(Cause::InvalidPacket);
    }
    crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| Cause::InvalidPacket)
}

fn increment(counter: &AtomicU64) -> Result<(), Cause> {
    let current = counter.load(Ordering::SeqCst);
    let next = current
        .checked_add(1)
        .filter(|next| *next < u64::MAX)
        .ok_or(Cause::ScopeChanged)?;
    counter.store(next, Ordering::SeqCst);
    Ok(())
}

pub(super) fn original(left: &Packet, right: &Packet) -> bool {
    left.sequence == right.sequence
        && left.command == right.command
        && left.data == right.data
        && left.body == right.body
        && left.tail == right.tail
        && Arc::ptr_eq(&left.body, &right.body)
        && Arc::ptr_eq(&left.tail, &right.tail)
}

impl Drop for ReadState {
    fn drop(&mut self) {
        self.close();
    }
}

impl ReadState {
    pub(in crate::transport) fn new(
        nonce: SessionNonce,
        diagnostic: Arc<CloseState>,
        input: Arc<AtomicU64>,
    ) -> Self {
        Self {
            origin: Arc::new(Origin {
                nonce,
                diagnostic,
                version: AtomicU64::new(0),
                input,
                closed: AtomicBool::new(false),
            }),
            cursor: 0,
            serial: 0,
            pending: None,
            writing: None,
            collection: None,
            clock: None,
            failed: None,
        }
    }
    pub(in crate::transport) fn close(&mut self) {
        self.origin.closed.store(true, Ordering::SeqCst);
    }
    fn connected(&self) -> Result<(), Cause> {
        if let Some(cause) = self.failed {
            return Err(cause);
        }
        if self.origin.closed.load(Ordering::SeqCst) || self.origin.diagnostic.get().is_some() {
            Err(Cause::Disconnected)
        } else {
            Ok(())
        }
    }
    pub(super) fn check(&self, admission: &ReadAdmission) -> Result<(), Cause> {
        self.check_owner(admission)?;
        admission.recheck().map_err(|_| Cause::ScopeChanged)
    }
    pub(super) fn check_owner(&self, admission: &ReadAdmission) -> Result<(), Cause> {
        self.connected()?;
        let collection = self.collection.as_ref().ok_or(Cause::ScopeChanged)?;
        if !collection.admission.same(admission) || admission.nonce() != self.origin.nonce {
            return Err(Cause::ScopeChanged);
        }
        if let Some(cause) = collection.failure {
            return Err(cause);
        }
        collection.call.check()?;
        Ok(())
    }
    pub(super) fn begin(
        &mut self,
        admission: &ReadAdmission,
        cursor: u64,
        call: CallLife,
    ) -> Result<(), Cause> {
        self.connected()?;
        call.check()?;
        admission.recheck().map_err(|_| Cause::ScopeChanged)?;
        if admission.nonce() != self.origin.nonce
            || self.cursor != cursor
            || cursor == 0
            || self.pending.is_some()
            || self.writing.is_some()
        {
            return Err(Cause::ScopeChanged);
        }
        increment(&self.origin.version)?;
        self.collection = Some(Collection {
            owner: Arc::new(()),
            admission: admission.clone(),
            first: cursor,
            began: Instant::now(),
            frames: Vec::new(),
            sends: Vec::new(),
            bytes: 0,
            failure: None,
            protection_error: None,
            active: None,
            call,
        });
        Ok(())
    }
    pub(super) fn prepare(
        &mut self,
        codec: &Codec,
        admission: &ReadAdmission,
        read: Read,
        cursor: u64,
    ) -> Result<(), Cause> {
        // Preparation creates no authority; Actor retains full pre-signature/prebytes checks.
        self.check_owner(admission)?;
        if self.cursor != cursor
            || self.pending.is_some()
            || self.writing.is_some()
            || self
                .collection
                .as_ref()
                .is_some_and(|collection| collection.active.is_some())
        {
            return Err(Cause::ScopeChanged);
        }
        let canonical = Codec::bundled().map_err(|_| Cause::InvalidPacket)?;
        let key = read.command().to_string();
        if codec.schema.send.get(&key) != canonical.schema.send.get(&key)
            || codec.schema.send.get(&key).is_none()
        {
            return Err(Cause::InvalidPacket);
        }
        for command in read.responses() {
            let key = command.to_string();
            if codec.schema.recv.get(&key) != canonical.schema.recv.get(&key)
                || codec.schema.recv.get(&key).is_none()
            {
                return Err(Cause::InvalidPacket);
            }
        }
        if read == Read::Initial {
            for response in [10301, 10302] {
                let key = response.to_string();
                if codec.schema.recv.get(&key) != canonical.schema.recv.get(&key)
                {
                    return Err(Cause::InvalidPacket);
                }
            }
        }
        let body = codec
            .encode(read.command(), &read.body())
            .map_err(|_| Cause::InvalidPacket)?;
        self.pending = Some(PendingSend {
            read,
            body: body.into(),
            floor: cursor,
        });
        Ok(())
    }
    /// Runs at Actor::send entry before signature creation or socket write.
    pub(in crate::transport) fn before_send(
        &mut self,
        command: u16,
        body: &[u8],
    ) -> Result<(), Failure> {
        let owned = self.pending.as_ref().is_some_and(|pending| {
            pending.read.command() == command
                && pending.body.as_ref() == body
                && pending.floor == self.cursor
        });
        if !owned {
            //Dormant recruit failure must not veto the original Session's healing reads.
            //Foreign output still invalidates every old recruit observation before1197.
            if increment(&self.origin.version).is_err() {
                self.close();
            }
            if let Some(collection) = &mut self.collection {
                collection.failure = Some(Cause::ScopeChanged);
                if collection.active.is_some() || self.pending.is_some() {
                    return Err(Cause::ScopeChanged.into());
                }
            }
            return Ok(());
        }
        self.connected().map_err(Failure::from)?;
        increment(&self.origin.version).map_err(Failure::from)?;
        if let Some(pending) = &self.pending {
            if pending.read.command() == command
                && pending.body.as_ref() == body
                && pending.floor == self.cursor
            {
                let admission = self
                    .collection
                    .as_ref()
                    .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                    .admission
                    .clone();
                // Actor's synchronous pre-signature boundary just checked CURRENT.
                self.check_owner(&admission).map_err(Failure::from)?;
                return Ok(());
            }
        }
        Err(Cause::ScopeChanged.into())
    }
    pub(in crate::transport) fn sending(
        &mut self,
        command: u16,
        body: &[u8],
        wire: &[u8],
        cursor: u64,
    ) -> Result<(), Failure> {
        self.sending213(command,body,wire,cursor,false)
    }
    // Actor's SAME synchronous send immediately runs cleanup_sending's full
    // owner.current before any await/write. This only retains read send facts.
    pub(in crate::transport) fn sending_delegated_cleanup213(
        &mut self,command:u16,body:&[u8],wire:&[u8],cursor:u64,
    )->Result<(),Failure> {
        self.sending213(command,body,wire,cursor,true)
    }
    fn sending213(&mut self,command:u16,body:&[u8],wire:&[u8],cursor:u64,
        delegated_cleanup:bool)->Result<(),Failure> {
        if self.pending.is_some() {
            let admission = self
                .collection
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .admission
                .clone();
            if delegated_cleanup {self.check_owner(&admission).map_err(Failure::from)?;}
            else {self.check(&admission).map_err(Failure::from)?;}
            self.collection
                .as_ref()
                .ok_or_else(|| Failure::from(Cause::ScopeChanged))?
                .call
                .check()
                .map_err(Failure::from)?;
        }
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        if pending.read.command() != command
            || pending.body.as_ref() != body
            || pending.floor != cursor
            || cursor != self.cursor
            || self.writing.is_some()
            || wire.is_empty()
            || wire.len() > MAX_BODY + 4096
        {
            return Err(Cause::ScopeChanged.into());
        }
        self.writing = Some(Writing {
            pending,
            wire: Arc::from(wire),
            at: Instant::now(),
        });
        Ok(())
    }
    pub(in crate::transport) fn written(
        &mut self,
        command: u16,
        body: &[u8],
        cursor: u64,
    ) -> Result<(), Failure> {
        let Some(writing) = self.writing.take() else {
            return Ok(());
        };
        let collection = self
            .collection
            .as_mut()
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        if writing.pending.read.command() != command
            || writing.pending.body.as_ref() != body
            || writing.pending.floor != cursor
            || self.cursor != cursor
            || collection.active.is_some()
            || collection.sends.len() >= MAX_FRAMES
        {
            return Err(Cause::ScopeChanged.into());
        }
        self.serial = self
            .serial
            .checked_add(1)
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        collection.bytes = collection
            .bytes
            .checked_add(writing.wire.len())
            .filter(|bytes| *bytes <= MAX_BYTES)
            .ok_or_else(|| Failure::from(Cause::ScopeChanged))?;
        let send = Arc::new(OriginalSend {
            serial: self.serial,
            floor: cursor,
            read: writing.pending.read,
            body: writing.pending.body,
            wire: writing.wire,
            at: writing.at,
        });
        collection.sends.push(send.clone());
        collection.active = Some(Active {
            base: (send.read == Read::Base).then(BaseProgress::default),
            send,
            start: collection.frames.len(),
            replies: Vec::new(),
        });
        Ok(())
    }
    /// Called for EVERY original remember frame, before the10310 early return.
    pub(in crate::transport) fn remember(
        &mut self,
        codec: &Codec,
        packet: &Packet,
        original_at: std::time::Instant,
        at: Instant,
        clock: Option<&NativeClock>,
    ) {
        let result = self.remember_inner(codec, packet, original_at, at, clock); if result.is_err() {}
        if let Err(cause) = result {
            if let Some(collection) = &mut self.collection {
                collection.failure.get_or_insert(cause);
            }
            //A regressed original native clock cannot heal through a later collection.
            if matches!(packet.command, 1199 | 10102) {
                self.failed.get_or_insert(cause);
            }
            if increment(&self.origin.version).is_err() {
                self.close();
            }
        }
    }
    fn remember_inner(
        &mut self,
        codec: &Codec,
        packet: &Packet,
        original_at: std::time::Instant,
        at: Instant,
        clock: Option<&NativeClock>,
    ) -> Result<(), Cause> {
        increment(&self.origin.version)?;
        if self.cursor.checked_add(1) != Some(packet.sequence) || self.writing.is_some() {
            self.cursor = packet.sequence;
            return Err(Cause::ScopeChanged);
        }
        self.cursor = packet.sequence;
        if let Some(collection) = &mut self.collection {
            if collection
                .frames
                .last()
                .is_some_and(|row| row.at > at || row.original_at > original_at)
            {
                return Err(Cause::ScopeChanged);
            }
            collection.bytes = collection
                .bytes
                .checked_add(packet.body.len())
                .and_then(|n| n.checked_add(6))
                .filter(|bytes| *bytes <= MAX_BYTES)
                .ok_or(Cause::ScopeChanged)?;
            if collection.frames.len() >= MAX_FRAMES {
                return Err(Cause::ScopeChanged);
            }
            collection.frames.push(Retained {
                packet: packet.clone(),
                at,
                original_at,
            });
        }
        if matches!(packet.command, 1199 | 10102) {
            native(codec, packet)?;
            let observed = clock
                .ok_or(Cause::ScopeChanged)?
                .observation(self.origin.nonce)?;
            self.clock = Some(match &self.clock {
                Some(previous) => observed.continue_from(previous)?,
                None => observed,
            });
        }
        let Some(collection) = &mut self.collection else {
            return Ok(());
        };
        native(codec, packet)?;
        if packet.command == 10310 {
            return Err(Cause::Disconnected);
        }
        if matches!(
            packet.command,
            10510 | 10511 | 10512 | 11095 | 23201 | 23212 | 11075 | 11076 | 16607
        ) {
            return Err(Cause::ScopeChanged);
        }
        let active = collection.active.as_mut();
        if let Some(active) = active {
            if active.send.read.accepts(packet.command) {
                if packet.sequence <= active.send.floor {
                    return Err(Cause::ScopeChanged);
                }
                if !matches!(active.send.read, Read::Bag | Read::Base)
                    && active
                        .replies
                        .iter()
                        .any(|old| old.command == packet.command)
                {
                    return Err(Cause::InvalidPacket);
                }
                active.replies.push(packet.clone());
                if let Some(base) = &mut active.base {
                    base.observe(codec, packet)?;
                }
                return Ok(());
            }
        }
        // A login attribute push can precede the first protection pass. It is
        // never a roster reply. Require every affected ID in the later list.
        if packet.command==11007 && !collection.frames.iter().any(|r|r.packet.command==11025) {
            return Ok(());
        }
        if crate::recruit_domain::protection::invalidates_protection(packet.command)
            || matches!(
                packet.command,
                10500 | 10504 | 10400 | 13000 | 23200
            )
        {
            return Err(Cause::ScopeChanged);
        }
        // 10305 wallet updates and 23202/23204 pool pushes are retained as updates,
        //not misattributed as a solicited domain reply.
        Ok(())
    }
    pub(super) fn active(&self, admission: &ReadAdmission) -> Result<&Active, Cause> {
        // This is a borrowed cursor view; callers retain the full await/send guards.
        self.check_owner(admission)?;
        self.collection
            .as_ref()
            .and_then(|c| c.active.as_ref())
            .ok_or(Cause::ScopeChanged)
    }
    pub(super) fn finish(
        &mut self,
        admission: &ReadAdmission,
        ended: Instant,
    ) -> Result<Query, Cause> {
        // Original fixed/base/bag callers retain their full quiet boundary.
        self.finish_with(admission,ended,QueryCompletion::ObservedQuiet)
    }
    pub(super) fn finish_startup_part(&mut self,admission:&ReadAdmission,ended:Instant)->Result<Query,Cause> {
        self.finish_with(admission,ended,QueryCompletion::StartupPart)
    }
    fn finish_with(&mut self,admission:&ReadAdmission,ended:Instant,completion:QueryCompletion)->Result<Query,Cause> {
        self.check_owner(admission)?;
        let collection = self.collection.as_mut().ok_or(Cause::ScopeChanged)?;
        if completion==QueryCompletion::StartupPart {
            let active=collection.active.as_ref().ok_or(Cause::ScopeChanged)?;
            if !active.send.read.startup_part() || active.replies.len()!=1
                || active.replies[0].command!=active.send.read.command() {
                return Err(Cause::InvalidPacket);
            }
        }
        let active = collection.active.take().ok_or(Cause::ScopeChanged)?;
        let last = collection.frames.last().ok_or(Cause::ScopeChanged)?.at;
        if active.replies.is_empty() || ended < last || ended < active.send.at {
            return Err(Cause::ScopeChanged);
        }
        for packet in &active.replies {
            if !collection.frames[active.start..]
                .iter()
                .any(|row| original(&row.packet, packet))
            {
                return Err(Cause::ScopeChanged);
            }
        }
        Ok(Query {
            completion,
            began: active.send.at,
            send: active.send,
            responses: active.replies,
            through: self.cursor,
            last,
            ended,
        })
    }
    pub(super) fn frames(&self, admission: &ReadAdmission) -> Result<&[Retained], Cause> {
        // Borrowed immutable history is fenced again before any send or publication.
        self.check_owner(admission)?;
        let collection = self.collection.as_ref().ok_or(Cause::ScopeChanged)?;
        let mut cursor = collection.first;
        for row in &collection.frames {
            if cursor.checked_add(1) != Some(row.packet.sequence) {
                return Err(Cause::ScopeChanged);
            }
            cursor = row.packet.sequence;
        }
        if cursor != self.cursor {
            return Err(Cause::ScopeChanged);
        }
        Ok(&collection.frames)
    }
    pub(super) fn interval(
        &self,
        admission: &ReadAdmission,
        floor: u64,
        through: u64,
    ) -> Result<Vec<Packet>, Cause> {
        let packets = self
            .frames(admission)?
            .iter()
            .filter(|row| row.packet.sequence > floor && row.packet.sequence <= through)
            .map(|row| row.packet.clone())
            .collect::<Vec<_>>();
        if packets.len()
            != usize::try_from(through.checked_sub(floor).ok_or(Cause::ScopeChanged)?)
                .map_err(|_| Cause::ScopeChanged)?
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(packets)
    }
    pub(super) fn window(
        &self,
        admission: &ReadAdmission,
        identity: &ActorIdentity,
        domain: Domain,
        first: &Query,
        last: &Query,
    ) -> Result<ObservedWindow, Cause> {
        if first.completion!=QueryCompletion::ObservedQuiet || last.completion!=QueryCompletion::ObservedQuiet {
            return Err(Cause::ScopeChanged);
        }
        let collection = self.collection.as_ref().ok_or(Cause::ScopeChanged)?;
        let elapsed = |at: Instant| -> Result<u64, Cause> {
            at.checked_duration_since(collection.began)
                .ok_or(Cause::ScopeChanged)?
                .as_millis()
                .try_into()
                .map_err(|_| Cause::ScopeChanged)
        };
        Ok(ObservedWindow {
            domain,
            actor: identity.clone(),
            boundary: WindowBoundary {
                request_floor: first.send.floor,
                through_sequence: last.through,
                requested_at_ms: elapsed(first.began)?,
                last_packet_at_ms: elapsed(last.last)?,
                observed_until_ms: elapsed(last.ended)?,
                buffered_bytes: 0,
                end: WindowEnd::ObservedQuiet,
            },
            packets: self.interval(admission, first.send.floor, last.through)?,
        })
    }
    pub(super) fn cursor(
        &self,
        identity: &ActorIdentity,
        at: Instant,
    ) -> Result<ActorCursor, Cause> {
        let began = self.collection.as_ref().ok_or(Cause::ScopeChanged)?.began;
        Ok(ActorCursor {
            actor: identity.clone(),
            sequence: self.cursor,
            observed_at_ms: at
                .checked_duration_since(began)
                .ok_or(Cause::ScopeChanged)?
                .as_millis()
                .try_into()
                .map_err(|_| Cause::ScopeChanged)?,
        })
    }
}
