//! Original native time only; these wrappers cannot send or settle a gameplay action.
use super::*;

pub(crate) struct GuildModesClockScope {
    scope: RunScope,
    clock: NativeTime,
    constraints: Constraints,
    deadline: Instant,
}

struct TimeGuard {
    checked: SendGuard,
    original: Constraints,
    clock: NativeTime,
    deadline: Instant,
    purpose: NativeClockUse,
}

pub(crate) struct GuildModesControlGuard {
    time: TimeGuard,
}

pub(crate) struct GuildModesResultGuard {
    time: TimeGuard,
}

fn domain(bounds: &Bounds) -> Result<(), Cause> {
    if bounds.result_only
        || bounds.dispatch_phase.is_some()
        || bounds.daily_submission.is_some()
        || bounds.ack_window.is_some()
    {
        return Err(Cause::ScopeChanged);
    }
    Ok(())
}

// Test-only first-refusal context. No refresh, relaxed TTL or state mutation.
#[cfg(test)]
fn guild_clock_refusal(
    point: &str,
    scope: &RunScope,
    clock: &NativeTime,
    native: Option<&NativeClock>,
    purpose: NativeClockUse,
) {
    let at = Instant::now();
    let water = scope.high_water.lock().ok();
    eprintln!("[guild-clock-refusal] point={point} purpose={purpose:?} retained_sequence={} retained_raw={} retained_age={:?} native_sequence={:?} native_raw={:?} native_age={:?} started={} day={} water={:?}",clock.sequence,clock.time,at.checked_duration_since(clock.at),native.map(|v|v.sequence),native.and_then(|v|v.time),native.and_then(|v|at.checked_duration_since(v.at)),scope.started,scope.day,water.as_ref().map(|w|(w.time,w.role_sequence,w.clock_sequence,w.native_time,at.checked_duration_since(w.at))));
}
fn original_time(
    scope: &RunScope,
    clock: &NativeTime,
    original: &Constraints,
    deadline: Instant,
    at: Instant,
    epoch: Option<u64>,
) -> Result<i64, Cause> {
    {
        let bounds = original.inner.lock().map_err(|_| Cause::ScopeChanged)?;
        domain(&bounds)?;
        if at >= deadline || bounds.deadline.is_some_and(|end| at >= end) {
            return Err(Cause::ScopeChanged);
        }
    }
    let water = scope.high_water.lock().map_err(|_| Cause::ScopeChanged)?;
    let floor = water
        .time
        .checked_add(
            at.checked_duration_since(water.at)
                .ok_or(Cause::ScopeChanged)?
                .as_secs()
                .try_into()
                .map_err(|_| Cause::ScopeChanged)?,
        )
        .ok_or(Cause::ScopeChanged)?;
    let time = clock.time_at(at)?.max(floor);
    if time < scope.started || crate::spending::server_day(time).ok() != Some(scope.day) {
        return Err(Cause::ScopeChanged);
    }
    drop(water);
    let bounds = original.inner.lock().map_err(|_| Cause::ScopeChanged)?;
    domain(&bounds)?;
    if at >= deadline
        || bounds.deadline.is_some_and(|end| at >= end)
        || bounds
            .absolute_expiry
            .is_some_and(|expiry| time >= i64::from(expiry))
        || epoch.is_some_and(|actual| bounds.epoch.is_some_and(|expected| actual != expected))
    {
        return Err(Cause::ScopeChanged);
    }
    Ok(time)
}

fn role_check(
    scope: &RunScope,
    codec: &Codec,
    nonce: SessionNonce,
    role: Option<&Packet>,
) -> Result<(), Cause> {
    if nonce != scope.nonce {
        return Err(Cause::ScopeChanged);
    }
    let role = role
        .filter(|packet| packet.command == 10301)
        .ok_or(Cause::ScopeChanged)?;
    let data = crate::economic_resources::complete_native_packet(codec, role)
        .map_err(|_| Cause::ScopeChanged)?;
    if role.sequence == 0
        || data.get("rid").and_then(Value::as_u64) != Some(u64::from(scope.rid))
        || data.get("srv_id").and_then(Value::as_str) != Some(scope.server.as_str())
        || data.get("name").and_then(Value::as_str) != Some(scope.name.as_str())
        || role.sequence
            < scope
                .high_water
                .lock()
                .map_err(|_| Cause::ScopeChanged)?
                .role_sequence
    {
        return Err(Cause::ScopeChanged);
    }
    Ok(())
}

impl TimeGuard {
    fn current_time(&self, epoch: u64) -> Result<i64, Cause> {
        let at = Instant::now();
        if !self.purpose.reusable_at(self.clock.at, at) {
            return Err(Cause::ScopeChanged);
        }
        original_time(
            &self.checked.scope,
            &self.clock,
            &self.original,
            self.deadline,
            at,
            Some(epoch),
        )
    }

    #[cfg(test)]
    fn recheck(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<Self, Cause> {
        role_check(&self.checked.scope, codec, nonce, role)?;
        original_time(
            &self.checked.scope,
            &self.clock,
            &self.original,
            self.deadline,
            Instant::now(),
            Some(epoch),
        )?;
        let native = native
            .filter(|sample| sample.recent_for(self.purpose))
            .ok_or(Cause::ScopeChanged)?;
        let clock = native.observation(nonce)?.continue_from(&self.clock)?;
        // The original shared bounds also update their exact absolute-expiry floor.
        self.checked
            .scope
            .check(codec, nonce, role, Some(native), epoch, &self.original)?;
        let checked = self
            .checked
            .recheck(codec, nonce, role, Some(native), epoch)?;
        let retained = Self {
            checked,
            original: self.original.clone(),
            clock,
            deadline: self.deadline,
            purpose: self.purpose,
        };
        retained.current_time(epoch)?;
        Ok(retained)
    }

    fn publication_time(
        &self,
        session: &Session,
        observation: &NativeTime,
        cancel: &CancellationToken,
    ) -> Result<i64, Cause> {
        if cancel.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        self.current_time(session.activity_epoch())?;
        observation.server_time_for(session, self.purpose)?;
        let continued = observation.clone().continue_from(&self.clock)?;
        let now = self
            .checked
            .publication_time(session, observation, cancel)?;
        let original = original_time(
            &self.checked.scope,
            &continued,
            &self.original,
            self.deadline,
            Instant::now(),
            Some(session.activity_epoch()),
        )?;
        if cancel.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        Ok(now.max(original))
    }
}

impl GuildModesControlGuard {
    #[cfg(test)]
    pub(crate) fn account_send_permit(&self) -> Result<Option<crate::accounts::SendPermit>, Cause> {
        Err(Cause::ScopeChanged)
    }
    pub(crate) fn server_time(&self) -> Result<i64, Cause> {
        self.time.current_time(self.time.checked.checked.epoch)
    }
    #[cfg(test)]
    pub(crate) fn recheck(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<Self, Cause> {
        Ok(Self {
            time: self.time.recheck(codec, nonce, role, native, epoch)?,
        })
    }
    #[cfg(test)]
    pub(crate) fn publication_time(
        &self,
        session: &Session,
        observation: &NativeTime,
        cancel: &CancellationToken,
    ) -> Result<i64, Cause> {
        self.time.publication_time(session, observation, cancel)
    }
}

impl GuildModesResultGuard {
    #[cfg(test)]
    pub(crate) fn account_send_permit(&self) -> Result<Option<crate::accounts::SendPermit>, Cause> {
        Err(Cause::ScopeChanged)
    }
    pub(crate) fn server_time(&self) -> Result<i64, Cause> {
        self.time.current_time(self.time.checked.checked.epoch)
    }
    #[cfg(test)]
    pub(crate) fn recheck(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<Self, Cause> {
        Ok(Self {
            time: self.time.recheck(codec, nonce, role, native, epoch)?,
        })
    }
    pub(crate) fn publication_time(
        &self,
        session: &Session,
        observation: &NativeTime,
        cancel: &CancellationToken,
    ) -> Result<i64, Cause> {
        self.time.publication_time(session, observation, cancel)
    }
}

impl GuildModesClockScope {
    pub(crate) fn original_scope(&self) -> RunScope {
        self.scope.clone()
    }
    pub(crate) fn original_constraints(&self) -> Constraints {
        self.constraints.clone()
    }
    pub(crate) fn original_received_time(
        &self,
        clock: &NativeTime,
        received_at: Instant,
        epoch: u64,
    ) -> Result<i64, Cause> {
        if !NativeClockUse::Observation.reusable_at(clock.at, received_at) {
            return Err(Cause::ScopeChanged);
        }
        let continued = clock.clone().continue_from(&self.clock)?;
        original_time(
            &self.scope,
            &continued,
            &self.constraints,
            self.deadline,
            received_at,
            Some(epoch),
        )
    }

    pub(crate) fn capture(
        scope: &RunScope,
        clock: &NativeTime,
        session: &Session,
        role: &Role,
        original_constraints: &Constraints,
    ) -> Result<Self, Cause> {
        scope.selected_start(session, role)?;
        clock.server_time_for(session, NativeClockUse::MutationPreparation)?;
        Self::from_original(scope, clock, original_constraints)
    }

    fn from_original(
        scope: &RunScope,
        clock: &NativeTime,
        original_constraints: &Constraints,
    ) -> Result<Self, Cause> {
        let at = Instant::now();
        let bounds = original_constraints
            .inner
            .lock()
            .map_err(|_| Cause::ScopeChanged)?;
        domain(&bounds)?;
        if scope.nonce != clock.nonce
            || clock.sequence == 0
            || !NativeClockUse::MutationPreparation.reusable_at(clock.at, at)
        {
            return Err(Cause::ScopeChanged);
        }
        let native = clock.time_at(at)?;
        let next_day = scope
            .day
            .checked_add(1)
            .and_then(|day| day.checked_mul(86400))
            .and_then(|time| time.checked_sub(28800))
            .ok_or(Cause::ScopeChanged)?;
        let remaining = u64::try_from(
            next_day
                .checked_sub(native)
                .filter(|seconds| *seconds > 0)
                .ok_or(Cause::ScopeChanged)?,
        )
        .map_err(|_| Cause::ScopeChanged)?;
        let proposed = at
            .checked_add(Duration::from_secs(remaining))
            .ok_or(Cause::ScopeChanged)?;
        let deadline = bounds.deadline.map_or(proposed, |old| old.min(proposed));
        drop(bounds);
        original_time(scope, clock, original_constraints, deadline, at, None)?;
        let mut constraints = original_constraints.clone();
        constraints.bound_deadline(deadline);
        let retained = Self {
            scope: scope.clone(),
            clock: clock.clone(),
            constraints,
            deadline,
        };
        retained.check_time_at(at)?;
        Ok(retained)
    }

    #[cfg(test)]
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.scope.nonce
    }
    pub(crate) fn day(&self) -> i64 {
        self.scope.day
    }

    pub(crate) fn deadline(&self) -> Result<Instant, Cause> {
        let bounds = self
            .constraints
            .inner
            .lock()
            .map_err(|_| Cause::ScopeChanged)?;
        domain(&bounds)?;
        Ok(bounds
            .deadline
            .map_or(self.deadline, |old| old.min(self.deadline)))
    }

    fn check_time_at(&self, at: Instant) -> Result<i64, Cause> {
        original_time(
            &self.scope,
            &self.clock,
            &self.constraints,
            self.deadline,
            at,
            None,
        )
    }

    /// Unit only: the sole Actor may use this for its fixed1199 refresh read.
    pub(crate) fn clock_query_precheck(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
    ) -> Result<(), Cause> {
        if nonce != self.clock.nonce {
            return Err(Cause::ScopeChanged);
        }
        role_check(&self.scope, codec, nonce, role)?;
        self.check_time_at(Instant::now()).map(|_| ())
    }

    fn checked_clock(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        purpose: NativeClockUse,
    ) -> Result<NativeTime, Cause> {
        self.clock_query_precheck(codec, nonce, role)
            .map_err(|cause| {
                #[cfg(test)]
                guild_clock_refusal(
                    "checked-precheck",
                    &self.scope,
                    &self.clock,
                    native,
                    purpose,
                );
                cause
            })?;
        let native = native
            .filter(|sample| sample.recent_for(purpose))
            .ok_or_else(|| {
                #[cfg(test)]
                guild_clock_refusal(
                    "checked-native-age",
                    &self.scope,
                    &self.clock,
                    native,
                    purpose,
                );
                Cause::ScopeChanged
            })?;
        native
            .observation(nonce)
            .and_then(|observation| observation.continue_from(&self.clock))
            .map_err(|cause| {
                #[cfg(test)]
                guild_clock_refusal(
                    "checked-continuation",
                    &self.scope,
                    &self.clock,
                    Some(native),
                    purpose,
                );
                cause
            })
    }

    pub(crate) fn check_control_actor(
        &mut self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<(GuildModesControlGuard, NativeTime), Cause> {
        let observation = self.checked_clock(
            codec,
            nonce,
            role,
            native,
            NativeClockUse::MutationPreparation,
        )?;
        let checked = self
            .scope
            .check(codec, nonce, role, native, epoch, &self.constraints)?;
        let time = TimeGuard {
            checked,
            original: self.constraints.clone(),
            clock: observation.clone(),
            deadline: self.deadline,
            purpose: NativeClockUse::MutationPreparation,
        };
        time.current_time(epoch).map_err(|cause| {
            #[cfg(test)]
            guild_clock_refusal(
                "retained-time-current",
                &self.scope,
                &observation,
                native,
                time.purpose,
            );
            cause
        })?;
        self.clock = observation.clone();
        Ok((GuildModesControlGuard { time }, observation))
    }

    pub(crate) fn check_result_actor(
        &mut self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        native: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<(GuildModesResultGuard, NativeTime), Cause> {
        let observation =
            self.checked_clock(codec, nonce, role, native, NativeClockUse::Observation)?;
        let mut bounds = self
            .constraints
            .inner
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .clone();
        domain(&bounds)?;
        bounds.result_only = true;
        let readonly = Constraints {
            inner: Arc::new(Mutex::new(bounds)),
        };
        let checked = self
            .scope
            .check(codec, nonce, role, native, epoch, &readonly)?;
        let time = TimeGuard {
            checked,
            original: self.constraints.clone(),
            clock: observation.clone(),
            deadline: self.deadline,
            purpose: NativeClockUse::Observation,
        };
        time.current_time(epoch).map_err(|cause| {
            #[cfg(test)]
            guild_clock_refusal(
                "retained-time-current",
                &self.scope,
                &observation,
                native,
                time.purpose,
            );
            cause
        })?;
        self.clock = observation.clone();
        Ok((GuildModesResultGuard { time }, observation))
    }
}

impl GuildModesClockScope{
    pub(crate) fn refresh_signing_time(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>)->Result<i64,Cause>{self.clock_query_precheck(codec,nonce,role)?;self.check_time_at(Instant::now())}
}
