use super::*;

impl RunScope {
    // Preserve the original scalar/sample floors without constructing a SendGuard.
    pub(crate) fn equipment_observation_time(
        &self,
        sample: &NativeTime,
        role_sequence: u64,
    ) -> Result<i64, Cause> {
        let at = Instant::now();
        if sample.nonce != self.nonce
            || sample.sequence == 0
            || role_sequence == 0
            || !NativeClockUse::Observation.reusable_at(sample.at, at)
        {
            return Err(Cause::ScopeChanged);
        }
        let native_time = sample.time_at(at)?;
        if native_time < self.started
            || crate::spending::server_day(native_time).ok() != Some(self.day)
        {
            return Err(Cause::ScopeChanged);
        }
        let mut high_water = self.high_water.lock().map_err(|_| Cause::ScopeChanged)?;
        let floor = high_water.time.checked_add(
            at.checked_duration_since(high_water.at)
                .ok_or(Cause::ScopeChanged)?
                .as_secs()
                .try_into()
                .map_err(|_| Cause::ScopeChanged)?,
        ).ok_or(Cause::ScopeChanged)?;
        let sample_floor = if let Some(elapsed) = sample.at.checked_duration_since(high_water.at) {
            i64::try_from(elapsed.as_secs()).ok()
                .and_then(|elapsed| high_water.time.checked_add(elapsed))
        } else {
            high_water.at.checked_duration_since(sample.at)
                .and_then(|elapsed| elapsed.as_secs()
                    .checked_add(u64::from(elapsed.subsec_nanos()!=0)))
                .and_then(|elapsed| i64::try_from(elapsed).ok())
                .and_then(|elapsed| high_water.time.checked_sub(elapsed))
        }.ok_or(Cause::ScopeChanged)?;
        if role_sequence < high_water.role_sequence
            || sample.sequence < high_water.clock_sequence
            || high_water.native_time.is_some_and(|previous| sample.time < previous)
            || sample.time.checked_add(1).ok_or(Cause::ScopeChanged)? < sample_floor
            || sample.sequence > high_water.clock_sequence
                && sample.time == high_water.native_time.unwrap_or(self.started)
                && (high_water.native_time.is_some() || sample.at >= high_water.at)
                && sample.at.checked_duration_since(high_water.native_at)
                    .ok_or(Cause::ScopeChanged)? >= Duration::from_secs(1)
        {
            return Err(Cause::ScopeChanged);
        }
        let time = native_time.max(floor);
        if crate::spending::server_day(time).ok() != Some(self.day) {
            return Err(Cause::ScopeChanged);
        }
        if time > floor {
            high_water.time = sample.time;
            high_water.at = sample.at;
        }
        if high_water.native_time.is_none_or(|previous| sample.time > previous) {
            high_water.native_time = Some(sample.time);
            high_water.native_at = sample.at;
        }
        high_water.role_sequence = role_sequence;
        high_water.clock_sequence = sample.sequence;
        Ok(time)
    }
}

#[test]
fn equipment_scope_observation_retains_original_floor_without_send_guard() {
    const NOW: i64 = 1_793_621_877;
    for fault in ["rollback","clock-sequence","role-sequence","day","plateau","floor","age"] {
        let nonce = SessionNonce::generate();
        let role = Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 };
        let scope = RunScope::synthetic(&role,NOW,nonce).unwrap();
        let at = Instant::now();
        let original = NativeTime {
            nonce,sequence:2,time:NOW,at,
            lineage:ClockLineage { time:NOW,at,plateau_at:at },
        };
        assert!(scope.equipment_observation_time(&original,1).unwrap() >= NOW);
        let mut next = original.clone();
        next.sequence = 3;
        let mut role_sequence = 1;
        match fault {
            "rollback" => next.time = NOW-1,
            "clock-sequence" => next.sequence = 1,
            "role-sequence" => role_sequence = 0,
            "day" => { next.time = NOW+86400; next.lineage.time = next.time; }
            "plateau" => {
                scope.high_water.lock().unwrap().native_at -= Duration::from_secs(2);
            }
            "floor" => {
                scope.high_water.lock().unwrap().time = NOW+10;
            }
            _ => {
                next.at -= NATIVE_CLOCK_MAX_AGE;
                next.lineage.at = next.at;
                next.lineage.plateau_at = next.at;
            }
        }
        assert_eq!(scope.equipment_observation_time(&next,role_sequence),
            Err(Cause::ScopeChanged),"{fault}");
    }
}
