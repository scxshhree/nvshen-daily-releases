//! Child of original run_scope; retain its original high-water Arc and NativeTime lineage.
use super::*;

#[derive(Clone)]
pub(crate) struct DispatchReadScope {
    scope: RunScope,
    clock: NativeTime,
    constraints: Constraints,
}

impl DispatchReadScope {
    pub(crate) fn capture(
        scope: &RunScope,
        clock: &NativeTime,
        session: &Session,
        role: &Role,
    ) -> Result<Self, String> {
        scope.selected_start(session, role).map_err(|error| error.to_string())?;
        let now = clock.server_time(session).map_err(|error| error.to_string())?;
        if crate::spending::server_day(now).ok() != Some(scope.day) {
            return Err("The original dispatch read scope crossed its service day".into());
        }
        Ok(Self {
            scope: scope.clone(),
            clock: clock.clone(),
            constraints: Constraints::role_day(),
        })
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.scope.high_water, &other.scope.high_water)
            && self.scope.nonce == other.scope.nonce
            && self.clock.nonce == other.clock.nonce
            && self.clock.sequence == other.clock.sequence
            && self.clock.time == other.clock.time
            && self.clock.at == other.clock.at
            && self.clock.lineage.time == other.clock.lineage.time
            && self.clock.lineage.at == other.clock.lineage.at
            && self.clock.lineage.plateau_at == other.clock.lineage.plateau_at
    }

    pub(crate) fn nonce(&self) -> SessionNonce {
        self.scope.nonce
    }

    pub(crate) fn day(&self) -> i64 {
        self.scope.day
    }

    pub(crate) fn check_session(&self, session: &Session, role: &Role) -> Result<(), String> {
        self.scope.selected_start(session, role).map_err(|error| error.to_string())?;
        self.clock_query_precheck_inner(None, session.scope_nonce(), None)
            .map_err(|error| error.to_string())
    }

    fn clock_query_precheck_inner(
        &self,
        codec: Option<&Codec>,
        nonce: SessionNonce,
        role: Option<&Packet>,
    ) -> Result<(), Cause> {
        if nonce != self.scope.nonce || nonce != self.clock.nonce {
            return Err(Cause::ScopeChanged);
        }
        if let Some(codec) = codec {
            let role = role.filter(|packet| packet.command == 10301).ok_or(Cause::ScopeChanged)?;
            let data = complete(codec, role).ok_or(Cause::ScopeChanged)?;
            if data.get("rid").and_then(Value::as_u64) != Some(u64::from(self.scope.rid))
                || data.get("srv_id").and_then(Value::as_str) != Some(self.scope.server.as_str())
                || data.get("name").and_then(Value::as_str) != Some(self.scope.name.as_str())
            {
                return Err(Cause::ScopeChanged);
            }
        }
        let at = Instant::now();
        let water = self.scope.high_water.lock().map_err(|_| Cause::ScopeChanged)?;
        let floor = water.time.checked_add(
            at.checked_duration_since(water.at).ok_or(Cause::ScopeChanged)?
                .as_secs().try_into().map_err(|_| Cause::ScopeChanged)?,
        ).ok_or(Cause::ScopeChanged)?;
        let now = self.clock.time_at(at)?.max(floor);
        if now < self.scope.started || crate::spending::server_day(now).ok() != Some(self.scope.day) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }

    // Authorizes only a fixed1199 refresh read, never a guard or gameplay mutation.
    pub(crate) fn clock_query_precheck(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
    ) -> Result<(), Cause> {
        self.clock_query_precheck_inner(Some(codec), nonce, role)
    }

    pub(crate) fn check_actor(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        activity_epoch: u64,
    ) -> Result<(SendGuard, NativeTime), Cause> {
        self.clock_query_precheck(codec, nonce, role).map_err(|cause|{
            #[cfg(all(test,windows))]
            eprintln!("[dispatch-clock-refusal] point=precheck cause={:?} native_sequence={:?} native_age={:?} native_time={:?} original_sequence={} original_time={}",cause,clock.map(|clock|clock.sequence),clock.map(|clock|clock.at.elapsed()),clock.and_then(|clock|clock.time),self.clock.sequence,self.clock.time);
            cause
        })?;
        let native_clock = clock.ok_or(Cause::ScopeChanged)?;
        let observation = native_clock.observation(nonce).map_err(|cause|{
            #[cfg(all(test,windows))]
            eprintln!("[dispatch-clock-refusal] point=observation cause={:?} native_sequence={:?} native_age={:?} native_time={:?} original_sequence={} original_time={}",cause,clock.map(|clock|clock.sequence),clock.map(|clock|clock.at.elapsed()),clock.and_then(|clock|clock.time),self.clock.sequence,self.clock.time);
            cause
        })?
            .continue_from(&self.clock).map_err(|cause|{
            #[cfg(all(test,windows))]
            eprintln!("[dispatch-clock-refusal] point=continuation cause={:?} native_sequence={:?} native_age={:?} native_time={:?} original_sequence={} original_time={}",cause,clock.map(|clock|clock.sequence),clock.map(|clock|clock.at.elapsed()),clock.and_then(|clock|clock.time),self.clock.sequence,self.clock.time);
            cause
        })?;
        let guard = self.scope.check(
            codec, nonce, role, Some(native_clock),
            activity_epoch, &self.constraints,
        ).map_err(|cause|{
            #[cfg(all(test,windows))]
            eprintln!("[dispatch-clock-refusal] point=scope-check cause={:?} native_sequence={:?} native_age={:?} native_time={:?} original_sequence={} original_time={}",cause,clock.map(|clock|clock.sequence),clock.map(|clock|clock.at.elapsed()),clock.and_then(|clock|clock.time),self.clock.sequence,self.clock.time);
            cause
        })?;
        if guard.service_day() != self.scope.day || guard.server_time() < observation.time {
            return Err(Cause::ScopeChanged);
        }
        Ok((guard, observation))
    }
}
