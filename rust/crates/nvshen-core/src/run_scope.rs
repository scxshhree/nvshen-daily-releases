//! Native connection context checked again by the sole socket owner.
use crate::{
    assets::SessionNonce,
    codec::Codec,
    login::gateway::Role,
    transport::{Cause, Error, Packet, Session},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub(crate) struct RunScope {
    nonce: SessionNonce,
    rid: u32,
    server: String,
    name: String,
    started: i64,
    day: i64,
    high_water: Arc<Mutex<HighWater>>,
}

#[derive(Debug)]
struct HighWater {
    time: i64,
    at: Instant,
    native_time: Option<i64>,
    native_at: Instant,
    role_sequence: u64,
    clock_sequence: u64,
}

#[derive(Clone)]
pub(crate) struct Constraints {
    inner: Arc<Mutex<Bounds>>,
}

#[derive(Clone, Default)]
struct Bounds {
    result_only: bool,
    epoch: Option<u64>,
    absolute_expiry: Option<u32>,
    deadline: Option<Instant>,
    ack_window: Option<(u16, u64)>,
    idle_headroom: Option<IdleHeadroom>,
    personal_level: Option<u16>,
    daily_submission: Option<crate::economic_callers::DailySubmissionAdmission>,
    dispatch_phase: Option<Arc<crate::transport::dispatch_actor_read::PhaseGuard>>,
    stargod: Option<crate::stargod::admission::Admission>,
    holy_refine: Option<crate::holy_refine::admission::Admission>,
    formation: Option<crate::formation::admission::Admission>,
    complete_daily:Option<Arc<crate::daily_complete::DailyStep>>,
    joint_idle_lock:Option<Arc<crate::legacy_idle::Guard>>,
    festivalclaim:Option<crate::login::service::festivalclaim_scope::StageScope>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IdleHeadroom {
    expected_energy: u32,
    headroom: u32,
}

#[derive(Clone)]
pub(crate) struct SendGuard {
    scope: RunScope,
    constraints: Constraints,
    checked: Observation,
    wire_assets: Arc<OnceLock<WireAssetObservation>>,
    free_receipt:Option<Arc<crate::receipts::ordinary::OrdinaryWriteOwner>>,
}

#[derive(Clone, Debug)]
pub(crate) struct WireAssetObservation {
    sequence: u64,
    snapshot: Option<crate::assets::Snapshot>,
}

impl WireAssetObservation {
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(crate) fn snapshot(&self) -> Option<&crate::assets::Snapshot> {
        self.snapshot.as_ref()
    }
}

#[derive(Clone)]
struct Observation {
    role_sequence: u64,
    role_hash: String,
    clock_sequence: u64,
    time: i64,
    at: Instant,
    epoch: u64,
    deadline: Option<Instant>,
}

pub(crate) struct NativeClock {
    sequence: u64,
    time: Option<i64>,
    at: Instant,
}

#[allow(unused_variables)]
pub(crate) const fn live_window(test_secs: u64, live_secs: u64) -> Duration {
    #[cfg(test)]
    {
        Duration::from_secs(test_secs)
    }
    #[cfg(not(test))]
    {
        Duration::from_secs(live_secs)
    }
}

pub(crate) const NATIVE_CLOCK_MAX_AGE: Duration = live_window(10, 60);
const MUTATION_CLOCK_REUSE_MAX_AGE: Duration = live_window(9, 45);
const JOURNAL_MUTATION_CLOCK_REUSE_MAX_AGE: Duration = live_window(5, 30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeClockUse {
    Observation,
    MutationPreparation,
    JournalMutationPreparation,
}

impl NativeClockUse {
    pub(crate) fn reusable_at(self, sampled_at: Instant, at: Instant) -> bool {
        let maximum_age = match self {
            Self::Observation => NATIVE_CLOCK_MAX_AGE,
            Self::MutationPreparation => MUTATION_CLOCK_REUSE_MAX_AGE,
            Self::JournalMutationPreparation => JOURNAL_MUTATION_CLOCK_REUSE_MAX_AGE,
        };
        at >= sampled_at
            && at
                .checked_duration_since(sampled_at)
                .is_some_and(|age| age < maximum_age)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NativeTime {
    nonce: SessionNonce,
    sequence: u64,
    time: i64,
    at: Instant,
    lineage: ClockLineage,
}

#[derive(Clone, Debug)]
struct ClockLineage {
    time: i64,
    at: Instant,
    plateau_at: Instant,
}

#[cfg(test)]
pub(crate) struct ScopeRefusalInput<'a> {
    nonce: SessionNonce,
    role: Option<&'a Packet>,
    clock: Option<&'a NativeClock>,
    epoch: u64,
    at: Option<Instant>,
    native_time: Option<i64>,
    floor: Option<i64>,
    high_water: Option<&'a HighWater>,
    bounds: Option<&'a Bounds>,
}

#[cfg(test)]
impl<'a> ScopeRefusalInput<'a> {
    pub(crate) fn new(
        nonce: SessionNonce,
        role: Option<&'a Packet>,
        clock: Option<&'a NativeClock>,
        epoch: u64,
    ) -> Self {
        Self {
            nonce,
            role,
            clock,
            epoch,
            at: None,
            native_time: None,
            floor: None,
            high_water: None,
            bounds: None,
        }
    }

    fn at(mut self, at: Instant) -> Self {
        self.at = Some(at);
        self
    }

    fn native(mut self, native_time: i64) -> Self {
        self.native_time = Some(native_time);
        self
    }

    fn watermark(mut self, floor: Option<i64>, high_water: &'a HighWater) -> Self {
        self.floor = floor;
        self.high_water = Some(high_water);
        self
    }

    fn bounds(mut self, bounds: &'a Bounds) -> Self {
        self.bounds = Some(bounds);
        self
    }
}

impl NativeTime {
    pub(crate) fn original_sampled_at(&self) -> Instant { self.at }

    pub(crate) fn scheduler_sample(&self, session: &Session) -> Result<(i64, Instant), Cause> {
        self.server_time_for(session, NativeClockUse::MutationPreparation)?;
        Ok((self.time_at(self.at)?, self.at))
    }

    pub(crate) fn server_time(&self, session: &Session) -> Result<i64, Cause> {
        self.server_time_for(session, NativeClockUse::Observation)
    }

    #[cfg_attr(all(test,windows),track_caller)]
    pub(crate) fn server_time_for(
        &self,
        session: &Session,
        purpose: NativeClockUse,
    ) -> Result<i64, Cause> {
        let at = Instant::now();
        if !session.is_connected()
            || session.scope_nonce() != self.nonce
            || session.native_clock_sequence() != self.sequence
            || self.sequence == 0
            || !purpose.reusable_at(self.at, at)
        {
            #[cfg(test)]
            eprintln!(
                "[native-time-refusal] method=server_time_for purpose={purpose:?} connected={} nonce_matches={} sample_sequence={} current_sequence={} age={:?} raw={} lineage={:?}",
                session.is_connected(), session.scope_nonce() == self.nonce, self.sequence,
                session.native_clock_sequence(), at.checked_duration_since(self.at),
                self.time, self.lineage,
            );
            #[cfg(all(test,windows))]
            eprintln!("[native-time-refusal-caller] {}", std::panic::Location::caller());
            return Err(Cause::ScopeChanged);
        }
        self.time_at(at)
    }

    pub(crate) fn advanced_observation_time(&self, session: &Session) -> Option<i64> {
        if !session.is_connected() || session.scope_nonce() != self.nonce || self.sequence == 0
            || session.native_clock_sequence() <= self.sequence || self.lineage.at > self.lineage.plateau_at
            || self.lineage.plateau_at > self.at { return None; }
        self.time_at(Instant::now()).ok()
    }
    pub(crate) fn expired_observation_time(&self, session: &Session) -> Option<i64> {
        let at = Instant::now();
        if !session.is_connected()
            || session.scope_nonce() != self.nonce
            || session.native_clock_sequence() != self.sequence
            || self.sequence == 0
            || at.checked_duration_since(self.at)? < NATIVE_CLOCK_MAX_AGE
            || self.lineage.at > self.lineage.plateau_at
            || self.lineage.plateau_at > self.at
        {
            return None;
        }
        self.time_at(at).ok()
    }

    pub(crate) fn tower_reservation_age(
        &self,
        nonce: SessionNonce,
        native: Option<&NativeClock>,
    ) -> Result<(i64, bool), Cause> {
        let native = native.ok_or(Cause::ScopeChanged)?;
        let at = Instant::now();
        if nonce != self.nonce
            || !native.valid()
            || native.sequence != self.sequence
            || native.time != Some(self.time)
            || native.at != self.at
            || at < self.at
            || self.lineage.at > self.lineage.plateau_at
            || self.lineage.plateau_at > self.at
        {
            return Err(Cause::ScopeChanged);
        }
        Ok((
            self.time_at(at)?,
            !NativeClockUse::MutationPreparation.reusable_at(self.at, at),
        ))
    }

    // This permits only refreshing the exact expired sample during post-ACK reads.
    pub(crate) fn dispatch_post_ack_read_time(
        &self,
        nonce: SessionNonce,
        native: Option<&NativeClock>,
    ) -> Result<i64, Cause> {
        let native = native.ok_or(Cause::ScopeChanged)?;
        let at = Instant::now();
        if nonce != self.nonce
            || !native.valid()
            || native.sequence != self.sequence
            || native.time != Some(self.time)
            || native.at != self.at
            || at.checked_duration_since(self.at).is_none_or(|age| age < NATIVE_CLOCK_MAX_AGE)
            || self.lineage.at > self.lineage.plateau_at
            || self.lineage.plateau_at > self.at
        {
            return Err(Cause::ScopeChanged);
        }
        self.time_at(at)
    }

    fn time_at(&self, at: Instant) -> Result<i64, Cause> {
        let elapsed = |origin| -> Result<i64, Cause> {
            at.checked_duration_since(origin)
                .ok_or(Cause::ScopeChanged)?
                .as_secs()
                .try_into()
                .map_err(|_| Cause::ScopeChanged)
        };
        let native = self
            .time
            .checked_add(elapsed(self.at)?)
            .ok_or(Cause::ScopeChanged)?;
        let floor = self
            .lineage
            .time
            .checked_add(elapsed(self.lineage.at)?)
            .ok_or(Cause::ScopeChanged)?;
        let sample_floor = self
            .lineage
            .time
            .checked_add(
                self.at
                    .checked_duration_since(self.lineage.at)
                    .ok_or(Cause::ScopeChanged)?
                    .as_secs()
                    .try_into()
                    .map_err(|_| Cause::ScopeChanged)?,
            )
            .ok_or(Cause::ScopeChanged)?;
        if self.time.checked_add(1).ok_or(Cause::ScopeChanged)? < sample_floor {
            #[cfg(test)]
            eprintln!(
                "[native-time-refusal] method=time_at sample_floor={sample_floor} native={native} floor={floor} sample={self:?}",
            );
            return Err(Cause::ScopeChanged);
        }
        let time = native.max(floor);
        crate::spending::server_day(time).map_err(|_| Cause::ScopeChanged)?;
        Ok(time)
    }

    pub(crate) fn continue_from(mut self, previous: &Self) -> Result<Self, Cause> {
        if self.nonce != previous.nonce
            || self.sequence < previous.sequence
            || self.at < previous.at
            || self.time < previous.time
        {
            #[cfg(test)]
            eprintln!(
                "[native-time-refusal] method=continue_from reason=regression sample={self:?} previous={previous:?}",
            );
            return Err(Cause::ScopeChanged);
        }
        if self.sequence == previous.sequence {
            if self.time != previous.time || self.at != previous.at {
                #[cfg(test)]
                eprintln!(
                    "[native-time-refusal] method=continue_from reason=relabelled-sequence sample={self:?} previous={previous:?}",
                );
                return Err(Cause::ScopeChanged);
            }
            self.lineage = previous.lineage.clone();
            return Ok(self);
        }
        let floor = previous
            .lineage
            .time
            .checked_add(
                self.at
                    .checked_duration_since(previous.lineage.at)
                    .ok_or(Cause::ScopeChanged)?
                    .as_secs()
                    .try_into()
                    .map_err(|_| Cause::ScopeChanged)?,
            )
            .ok_or(Cause::ScopeChanged)?;
        if self.time.checked_add(1).ok_or(Cause::ScopeChanged)? < floor
            || self.time == previous.time
                && self
                    .at
                    .checked_duration_since(previous.lineage.plateau_at)
                    .ok_or(Cause::ScopeChanged)?
                    >= Duration::from_secs(1)
        {
            #[cfg(test)]
            eprintln!(
                "[native-time-refusal] method=continue_from reason=lineage-or-plateau floor={floor} sample={self:?} previous={previous:?}",
            );
            return Err(Cause::ScopeChanged);
        }
        // A fresh native sample does not restart an equal or stronger earlier phase.
        self.lineage = if self.time > floor {
            ClockLineage {
                time: self.time,
                at: self.at,
                plateau_at: self.at,
            }
        } else {
            ClockLineage {
                time: previous.lineage.time,
                at: previous.lineage.at,
                plateau_at: if self.time > previous.time {
                    self.at
                } else {
                    previous.lineage.plateau_at
                },
            }
        };
        Ok(self)
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    #[cfg(test)]
    pub(crate) fn age_for_test(&mut self, elapsed: Duration) {
        self.at -= elapsed;
    }

    #[cfg(test)]
    pub(crate) fn sampled_at_for_test(&self) -> Instant {
        self.at
    }
}

impl NativeClock {
    pub(crate) fn original_sampled_at(&self) -> Instant { self.at }

    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Self {
        let key = match packet.command {
            1199 => Some("time"),
            10102 => Some("timestamp"),
            _ => None,
        };
        let time = key.and_then(|key| {
            let value = complete(codec, packet)?;
            if packet.command == 10102 && value.get("code").and_then(Value::as_u64) != Some(1) {
                return None;
            }
            let time = i64::try_from(value.get(key)?.as_u64()?).ok()?;
            crate::spending::server_day(time).ok()?;
            Some(time)
        });
        Self {
            sequence: packet.sequence,
            time,
            at: Instant::now(),
        }
    }

    pub(crate) fn server_time(&self) -> Option<i64> {
        self.time?
            .checked_add(self.at.elapsed().as_secs().try_into().ok()?)
    }

    pub(crate) fn valid(&self) -> bool {
        self.time.is_some() && self.sequence > 0
    }

    pub(crate) fn recent(&self) -> bool {
        self.recent_for(NativeClockUse::Observation)
    }

    pub(crate) fn recent_for(&self, purpose: NativeClockUse) -> bool {
        self.valid() && purpose.reusable_at(self.at, Instant::now())
    }

    pub(crate) fn observation(&self, nonce: SessionNonce) -> Result<NativeTime, Cause> {
        if !self.recent() {
            return Err(Cause::ScopeChanged);
        }
        let time = self.time.ok_or(Cause::ScopeChanged)?;
        Ok(NativeTime {
            nonce,
            sequence: self.sequence,
            time,
            at: self.at,
            lineage: ClockLineage {
                time,
                at: self.at,
                plateau_at: self.at,
            },
        })
    }

    #[cfg(test)]
    pub(crate) fn age_for_test(&mut self, elapsed: Duration) {
        self.at -= elapsed;
    }

    #[cfg(test)]
    pub(crate) fn sampled_at_for_test(&self) -> Instant {
        self.at
    }
}

impl Constraints {
    pub(crate) fn hold_formation(&self,original:crate::formation::admission::Admission)->Result<(),String>{
        let mut held=self.inner.lock().map_err(|_|"布阵发送条件不可用")?;if held.formation.is_some(){return Err("布阵原发送来源重复".into());}original.current()?;held.formation=Some(original);Ok(())
    }
    pub(crate) fn for_dispatch_result(
        &self,
        phase: Option<Arc<crate::transport::dispatch_actor_read::PhaseGuard>>,
    ) -> Result<Self, String> {
        let mut bounds = self.inner.lock().map_err(|_| "Original result bounds are unavailable")?
            .clone();
        if bounds.result_only || !match (&bounds.dispatch_phase, &phase) {
            (None, None) => true,
            (Some(original), Some(result)) => result.is_result_of(original),
            _ => false,
        } {
            return Err("Original result phase constraints are missing or foreign".into());
        }
        bounds.result_only = true;
        bounds.dispatch_phase = phase;
        Ok(Self { inner: Arc::new(Mutex::new(bounds)) })
    }
    pub(crate) fn hold_dispatch_phase(
        &self, phase: Arc<crate::transport::dispatch_actor_read::PhaseGuard>,
    ) -> Result<(), String> {
        let mut bounds = self.inner.lock().map_err(|_| "Dispatch phase bounds are unavailable")?;
        if bounds.festivalclaim.is_some() || bounds.dispatch_phase.as_ref().is_some_and(|old| !Arc::ptr_eq(old, &phase)) {
            return Err("The original dispatch phase cannot be replaced".into());
        }
        bounds.dispatch_phase = Some(phase);
        Ok(())
    }
    pub(crate) fn hold_joint_idle_lock(&self,lock:Arc<crate::legacy_idle::Guard>)->Result<(),String>{
        let mut held=self.inner.lock().map_err(|_|"Original idle lock bounds unavailable")?;
        if held.festivalclaim.is_some()||held.complete_daily.as_ref().is_none_or(|step|step.key()!="hangji")||held.dispatch_phase.is_some()
            ||held.joint_idle_lock.as_ref().is_some_and(|original|!Arc::ptr_eq(original,&lock)){return Err("Foreign independent idle lock bounds".into());}
        held.joint_idle_lock=Some(lock);Ok(())
    }
    pub(crate) fn hold_festivalclaim(&self,scope:crate::login::service::festivalclaim_scope::StageScope)->Result<(),String>{
        scope.current_owner()?;let mut bounds=self.inner.lock().map_err(|_|"活动发送约束不可用")?;
        if bounds.result_only||bounds.complete_daily.is_some()||bounds.stargod.is_some()||bounds.dispatch_phase.is_some()||bounds.daily_submission.is_some()
            ||bounds.festivalclaim.as_ref().is_some_and(|old|!old.same(&scope)){return Err("原活动发送步骤不能替换或与其它writer混用".into());}
        if let Some(end)=scope.absolute_expiry()?{bounds.absolute_expiry=Some(bounds.absolute_expiry.map_or(end,|old|old.min(end)));}
        if let Some(epoch)=scope.catalog_epoch()?{if bounds.epoch.is_some_and(|old|old!=epoch){return Err("原活动目录epoch不可替换".into());}bounds.epoch=Some(epoch);}
        bounds.festivalclaim=Some(scope);Ok(())
    }
    pub(crate) fn hold_complete_daily(&self,step:Arc<crate::daily_complete::DailyStep>)->Result<(),String>{
        step.read_current(step.nonce())?;let mut bounds=self.inner.lock().map_err(|_|"DAILY bounds unavailable")?;
        if bounds.result_only||bounds.stargod.is_some()||bounds.festivalclaim.is_some()||bounds.complete_daily.as_ref().is_some_and(|old|!Arc::ptr_eq(old,&step)){return Err("Original DAILY bounds cannot be replaced".into());}bounds.complete_daily=Some(step);Ok(())
    }
    pub(crate) fn hold_holy_refine(&self,original:crate::holy_refine::admission::Admission)->Result<(),String>{
        original.current()?;let mut bounds=self.inner.lock().map_err(|_|"洗練原生约束不可用")?;
        if bounds.result_only||bounds.stargod.is_some()||bounds.festivalclaim.is_some()||bounds.complete_daily.is_some()||bounds.dispatch_phase.is_some()||bounds.daily_submission.is_some()||bounds.holy_refine.as_ref().is_some_and(|old|!old.same(&original)){return Err("洗練原生约束不能替换".into());}
        bounds.holy_refine=Some(original);Ok(())
    }
    pub(crate) fn hold_stargod(&self, original: crate::stargod::admission::Admission) -> Result<(), String> {
        original.current().map_err(|error| error.to_string())?;
        let mut bounds = self.inner.lock().map_err(|_| "Star-god bounds unavailable")?;
        if bounds.result_only || bounds.complete_daily.is_some() || bounds.festivalclaim.is_some() || bounds.dispatch_phase.is_some()
            || bounds.stargod.as_ref().is_some_and(|old| !old.same(&original)) {
            return Err("Original star-god admission cannot be replaced".into());
        }
        bounds.stargod = Some(original);
        Ok(())
    }
    pub(crate) fn role_day() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Bounds::default())),
        }
    }

    pub(crate) fn pin_catalog(&mut self, epoch: u64) -> Result<(), String> {
        let mut bounds = self.inner.lock().map_err(|_| "活动约束不可用")?;
        if bounds.epoch.is_some_and(|old| old != epoch) {
            return Err("活动目录约束不能替换".into());
        }
        bounds.epoch = Some(epoch);
        Ok(())
    }

    pub(crate) fn require_idle_headroom(
        &mut self,
        expected_energy: u32,
        headroom: u32,
    ) -> Result<(), String> {
        if headroom > 100_000 {
            return Err("挂机情报预留约束必须为0至100000".into());
        }
        let selected = IdleHeadroom {
            expected_energy,
            headroom,
        };
        let mut bounds = self.inner.lock().map_err(|_| "资产约束不可用")?;
        if bounds.idle_headroom.is_some_and(|old| old != selected) {
            return Err("挂机原定奖励和情报预留约束不能替换".into());
        }
        bounds.idle_headroom = Some(selected);
        Ok(())
    }

    pub(crate) fn require_personal_level(&mut self, minimum: u16) -> Result<(), String> {
        if minimum == 0 {
            return Err("角色最低等级约束无效".into());
        }
        let mut bounds = self.inner.lock().map_err(|_| "资产约束不可用")?;
        bounds.personal_level = Some(
            bounds
                .personal_level
                .map_or(minimum, |old| old.max(minimum)),
        );
        Ok(())
    }

    pub(crate) fn check_assets(
        &self,
        latest: Option<&crate::assets::Snapshot>,
    ) -> Result<(), Cause> {
        let bounds = self.inner.lock().map_err(|_| Cause::ScopeChanged)?;
        if bounds.idle_headroom.is_none() && bounds.personal_level.is_none() {
            return Ok(());
        }
        let assets = latest
            .and_then(|snapshot| snapshot.data.as_ref())
            .filter(|value| crate::login::gateway::valid_assets(value))
            .ok_or(Cause::ScopeChanged)?;
        if let Some(minimum) = bounds.personal_level {
            let level = assets["lev"]
                .as_u64()
                .and_then(|level| u16::try_from(level).ok())
                .ok_or(Cause::ScopeChanged)?;
            if level < minimum {
                return Err(Cause::ScopeChanged);
            }
        }
        if let Some(required) = bounds.idle_headroom {
            let value = |key: &str| {
                assets[key]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or(Cause::ScopeChanged)
            };
            let energy = value("energy")?;
            let capacity = value("energy_max")?;
            if capacity == 0
                || energy > capacity
                || u64::from(energy)
                    + u64::from(required.expected_energy)
                    + u64::from(required.headroom)
                    > u64::from(capacity)
            {
                return Err(Cause::ScopeChanged);
            }
        }
        Ok(())
    }

    pub(crate) fn bound_absolute_expiry(&mut self, expiry: u32) -> Result<(), String> {
        crate::spending::server_day(i64::from(expiry)).map_err(|e| e.to_string())?;
        let mut bounds = self.inner.lock().map_err(|_| "有效期约束不可用")?;
        bounds.absolute_expiry = Some(bounds.absolute_expiry.map_or(expiry, |old| old.min(expiry)));
        Ok(())
    }

    pub(crate) fn bound_deadline(&mut self, deadline: Instant) {
        let mut bounds = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        bounds.deadline = Some(bounds.deadline.map_or(deadline, |old| old.min(deadline)));
    }

    pub(crate) fn pin_ack_window(
        &mut self,
        command: u16,
        after_sequence: u64,
    ) -> Result<(), String> {
        if !matches!(command, 10945 | 13524) || after_sequence == u64::MAX {
            return Err("无标识应答窗口无效".into());
        }
        let mut bounds = self.inner.lock().map_err(|_| "应答窗口约束不可用")?;
        if bounds
            .ack_window
            .is_some_and(|old| old != (command, after_sequence))
        {
            return Err("应答窗口约束不能替换".into());
        }
        bounds.ack_window = Some((command, after_sequence));
        Ok(())
    }

    pub(crate) fn check_ack_window(
        &self,
        cache: &std::collections::VecDeque<Packet>,
        current_sequence: u64,
    ) -> Result<(), Cause> {
        let bounds = self.inner.lock().map_err(|_| Cause::ScopeChanged)?;
        if let Some((command, after)) = bounds.ack_window {
            if current_sequence < after
                || cache
                    .front()
                    .is_none_or(|oldest| oldest.sequence > after + 1)
                || cache
                    .iter()
                    .any(|packet| packet.sequence > after && packet.command == command)
            {
                return Err(Cause::ScopeChanged);
            }
        }
        Ok(())
    }
}

impl RunScope {
    #[cfg(test)]
    pub(crate) fn diagnose_refusal(
        &self,
        reason: &'static str,
        constraints: &Constraints,
        input: ScopeRefusalInput<'_>,
    ) {
        let at = input.at.unwrap_or_else(Instant::now);
        let water_guard = if input.high_water.is_none() {
            self.high_water.try_lock().ok()
        } else {
            None
        };
        let water = input.high_water.or(water_guard.as_deref());
        let bounds_guard = if input.bounds.is_none() {
            constraints.inner.try_lock().ok()
        } else {
            None
        };
        let bounds = input.bounds.or(bounds_guard.as_deref());
        let age_millis = |origin: Instant| {
            at.checked_duration_since(origin)
                .map(|age| age.as_millis().min(u128::from(u64::MAX)) as u64)
        };
        let calculated_floor = input.floor.or_else(|| {
            let water = water?;
            water.time.checked_add(
                at.checked_duration_since(water.at)?
                    .as_secs()
                    .try_into()
                    .ok()?,
            )
        });
        let deadline = bounds.and_then(|bounds| bounds.deadline);
        eprintln!(
            "[native-scope-refusal] reason={reason} nonce_matches={} role_sequence={:?} clock_sequence={:?} raw_base={:?} clock_age_ms={:?} clock_valid={:?} decision_at_available={}",
            input.nonce == self.nonce,
            input.role.map(|role| role.sequence),
            input.clock.map(|clock| clock.sequence),
            input.clock.and_then(|clock| clock.time),
            input.clock.and_then(|clock| age_millis(clock.at)),
            input.clock.map(NativeClock::valid),
            input.at.is_some(),
        );
        eprintln!(
            "[native-scope-floor] reason={reason} started={} service_day={} native_at_decision={:?} retained_floor={calculated_floor:?} floor_from_decision={} watermark_available={} watermark_base={:?} watermark_age_ms={:?} floor_phase_ms={:?} retained_native_base={:?} plateau_age_ms={:?} retained_role_sequence={:?} retained_clock_sequence={:?}",
            self.started,
            self.day,
            input.native_time,
            input.floor.is_some(),
            water.is_some(),
            water.map(|water| water.time),
            water.and_then(|water| age_millis(water.at)),
            water.and_then(|water| age_millis(water.at)).map(|age| age % 1000),
            water.and_then(|water| water.native_time),
            water.and_then(|water| age_millis(water.native_at)),
            water.map(|water| water.role_sequence),
            water.map(|water| water.clock_sequence),
        );
        eprintln!(
            "[native-scope-bounds] reason={reason} actual_epoch={} bounds_available={} expected_epoch={:?} absolute_expiry={:?} deadline_expired={:?} deadline_remaining_ms={:?} ack_window={:?} idle_predicate_enabled={} level_predicate_enabled={}",
            input.epoch,
            bounds.is_some(),
            bounds.and_then(|bounds| bounds.epoch),
            bounds.and_then(|bounds| bounds.absolute_expiry),
            deadline.map(|deadline| at >= deadline),
            deadline.and_then(|deadline| deadline.checked_duration_since(at))
                .map(|remaining| remaining.as_millis().min(u128::from(u64::MAX)) as u64),
            bounds.and_then(|bounds| bounds.ack_window),
            bounds.is_some_and(|bounds| bounds.idle_headroom.is_some()),
            bounds.is_some_and(|bounds| bounds.personal_level.is_some()),
        );
    }

    pub(crate) fn from_native(
        session: &Session,
        expected: &Role,
        started_server_time: i64,
        observation: &NativeTime,
    ) -> Result<Self, String> {
        let now = observation
            .server_time(session)
            .map_err(|cause| cause.to_string())?;
        Self::anchor_native(expected, started_server_time, observation, now)
    }

    fn anchor_native(
        expected: &Role,
        started_server_time: i64,
        observation: &NativeTime,
        now: i64,
    ) -> Result<Self, String> {
        let mut scope = Self::anchor(expected, started_server_time, observation.nonce)?;
        if now < scope.started || crate::spending::server_day(now).ok() != Some(scope.day) {
            return Err(Cause::ScopeChanged.to_string());
        }
        scope.high_water = Arc::new(Mutex::new(HighWater {
            time: observation.lineage.time,
            at: observation.lineage.at,
            native_time: Some(observation.time),
            native_at: observation.lineage.plateau_at,
            role_sequence: 0,
            clock_sequence: observation.sequence,
        }));
        Ok(scope)
    }

    pub(crate) fn selected_start(&self, session: &Session, expected: &Role) -> Result<i64, Cause> {
        if !session.is_connected()
            || self.nonce != session.scope_nonce()
            || self.rid != expected.rid
            || self.server != expected.server_id
            || self.name != expected.name
        {
            return Err(Cause::ScopeChanged);
        }
        Ok(self.started)
    }

    pub(crate) fn new(
        session: &Session,
        expected: &Role,
        started_server_time: i64,
    ) -> Result<Self, String> {
        if !session.is_connected() {
            return Err("当前连接已断开".into());
        }
        Self::anchor(expected, started_server_time, session.scope_nonce())
    }

    #[cfg(test)]
    pub(crate) fn synthetic(
        expected: &Role,
        started_server_time: i64,
        nonce: SessionNonce,
    ) -> Result<Self, String> {
        Self::anchor(expected, started_server_time, nonce)
    }

    fn anchor(
        expected: &Role,
        started_server_time: i64,
        nonce: SessionNonce,
    ) -> Result<Self, String> {
        if expected.rid == 0
            || !crate::login::directory::valid_server_id(&expected.server_id)
            || expected.name.trim().is_empty()
            || expected.name.len() > 512
        {
            return Err("选定角色身份不完整".into());
        }
        let day = crate::spending::server_day(started_server_time).map_err(|e| e.to_string())?;
        let at = Instant::now();
        Ok(Self {
            nonce,
            rid: expected.rid,
            server: expected.server_id.clone(),
            name: expected.name.clone(),
            started: started_server_time,
            day,
            high_water: Arc::new(Mutex::new(HighWater {
                time: started_server_time,
                at,
                native_time: None,
                native_at: at,
                role_sequence: 0,
                clock_sequence: 0,
            })),
        })
    }

    pub(crate) async fn prepare(
        &self,
        session: &Session,
        constraints: &Constraints,
        cancel: &CancellationToken,
    ) -> Result<SendGuard, Error> {
        session
            .prepare_mutation_guard(self, constraints, cancel)
            .await
    }

    #[cfg(test)]
    pub(crate) fn age_floor_for_test(&self, elapsed: Duration) {
        self.high_water.lock().unwrap().at -= elapsed;
    }

    pub(crate) fn check(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
        constraints: &Constraints,
    ) -> Result<SendGuard, Cause> {
        #[cfg(test)]
        macro_rules! diagnose {
            ($reason:expr $(, $method:ident($($argument:expr),*))* $(,)?) => {
                self.diagnose_refusal(
                    $reason,
                    constraints,
                    ScopeRefusalInput::new(nonce, role, clock, epoch)
                        $(.$method($($argument),*))*,
                )
            };
        }
        #[cfg(test)]
        macro_rules! checked {
            ($result:expr, $($diagnostic:tt)*) => {{
                let result = $result;
                if result.is_err() {
                    diagnose!($($diagnostic)*);
                }
                result
            }};
        }
        #[cfg(not(test))]
        macro_rules! checked {
            ($result:expr, $($diagnostic:tt)*) => {
                $result
            };
        }
        if nonce != self.nonce {
            #[cfg(test)]
            diagnose!("nonce-mismatch");
            return Err(Cause::ScopeChanged);
        }
        let joint_idle_lock=constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.joint_idle_lock.clone();
        if let Some(lock)=joint_idle_lock{lock.check_ownership(self.rid,&self.server).map_err(|_|Cause::ScopeChanged)?;}
        if let Some(scope)=constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.festivalclaim.clone(){scope.check_actor_role(nonce,self.rid,&self.server,&self.name).map_err(|_|Cause::ScopeChanged)?;scope.check_actor_clock(codec,nonce,role,clock,epoch,false)?;}
        let daily=constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.complete_daily.clone();
        if let Some(step)=daily{let result_only=constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.result_only;step.check_actor_role(nonce,self.rid,&self.server,&self.name,result_only).map_err(|_|Cause::ScopeChanged)?;}
        if let Some(original) = constraints.inner.lock().map_err(|_| Cause::ScopeChanged)?.stargod.clone() {
            original.check_actor_role(nonce, self.rid, &self.server, &self.name).map_err(|_| Cause::ScopeChanged)?;
        }
        if let Some(original)=constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.holy_refine.clone(){original.check_actor_role(nonce,self.rid,&self.server,&self.name).map_err(|_|Cause::ScopeChanged)?;}
        let dispatch_phase = constraints.inner.lock().map_err(|_| Cause::ScopeChanged)?
            .dispatch_phase.clone();
        if let Some(phase) = dispatch_phase {
            phase.check_actor_role(nonce, self.rid, &self.server, &self.name)
                .map_err(|_| Cause::ScopeChanged)?;
        }
        let daily_submission = constraints
            .inner
            .lock()
            .map_err(|_| Cause::ScopeChanged)?
            .daily_submission
            .clone();
        if let Some(admission) = daily_submission {
            admission
                .recheck_role(self.rid, &self.server, &self.name)
                .map_err(|_| Cause::ScopeChanged)?;
        }
        let role = checked!(
            role.filter(|packet| packet.command == 10301)
                .ok_or(Cause::ScopeChanged),
            "role-missing-or-command",
        )?;
        let data = checked!(
            complete(codec, role).ok_or(Cause::ScopeChanged),
            "role-incomplete",
        )?;
        if data.get("rid").and_then(Value::as_u64) != Some(u64::from(self.rid))
            || data.get("srv_id").and_then(Value::as_str) != Some(self.server.as_str())
            || data.get("name").and_then(Value::as_str) != Some(self.name.as_str())
        {
            #[cfg(test)]
            diagnose!("role-identity");
            return Err(Cause::ScopeChanged);
        }
        let clock = checked!(
            clock
                .filter(|clock| clock.recent())
                .ok_or(Cause::ScopeChanged),
            "clock-missing-invalid-or-aged",
        )?;
        let at = Instant::now();
        let native_time = checked!(
            clock.server_time().ok_or(Cause::ScopeChanged),
            "native-time-range",
            at(at),
        )?;
        let native_base = checked!(
            clock.time.ok_or(Cause::ScopeChanged),
            "native-base-missing",
            at(at),
            native(native_time),
        )?;
        if crate::spending::server_day(native_time).ok() != Some(self.day) {
            #[cfg(test)]
            diagnose!(
                if crate::spending::server_day(native_time).ok() != Some(self.day) {
                    "native-service-day"
                } else {
                    "native-before-start"
                },
                at(at),
                native(native_time),
            );
            return Err(Cause::ScopeChanged);
        }
        let mut high_water = checked!(
            self.high_water.lock().map_err(|_| Cause::ScopeChanged),
            "watermark-lock",
            at(at),
            native(native_time),
        )?;
        let floor = high_water
            .time
            .checked_add(checked!(
                at.checked_duration_since(high_water.at)
                    .ok_or(Cause::ScopeChanged)?
                    .as_secs()
                    .try_into()
                    .map_err(|_| Cause::ScopeChanged),
                "floor-duration-range",
                at(at),
                native(native_time),
                watermark(None, &high_water),
            )?)
            .ok_or(Cause::ScopeChanged);
        let floor = checked!(
            floor,
            "floor-overflow",
            at(at),
            native(native_time),
            watermark(None, &high_water),
        )?;
        let sample_floor = if let Some(elapsed) = clock.at.checked_duration_since(high_water.at) {
            i64::try_from(elapsed.as_secs())
                .ok()
                .and_then(|elapsed| high_water.time.checked_add(elapsed))
        } else {
            // An initial scalar anchor can be newer than its cached sample.
            high_water
                .at
                .checked_duration_since(clock.at)
                .and_then(|elapsed| {
                    elapsed
                        .as_secs()
                        .checked_add(u64::from(elapsed.subsec_nanos() != 0))
                })
                .and_then(|elapsed| i64::try_from(elapsed).ok())
                .and_then(|elapsed| high_water.time.checked_sub(elapsed))
        }
        .ok_or(Cause::ScopeChanged)?;
        if role.sequence < high_water.role_sequence
            || clock.sequence < high_water.clock_sequence
            || high_water
                .native_time
                .is_some_and(|previous| native_base < previous)
            || checked!(
                native_base.checked_add(1).ok_or(Cause::ScopeChanged),
                "native-plus-one-overflow",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
            )? < sample_floor
            || clock.sequence > high_water.clock_sequence
                && native_base == high_water.native_time.unwrap_or(self.started)
                && (high_water.native_time.is_some() || clock.at >= high_water.at)
                && clock.at.duration_since(high_water.native_at) >= Duration::from_secs(1)
        {
            #[cfg(test)]
            {
                let reason = if role.sequence < high_water.role_sequence {
                    "role-sequence-regressed"
                } else if clock.sequence < high_water.clock_sequence {
                    "clock-sequence-regressed"
                } else if high_water
                    .native_time
                    .is_some_and(|previous| native_base < previous)
                {
                    "native-raw-rollback"
                } else if native_base
                    .checked_add(1)
                    .is_some_and(|time| time < sample_floor)
                {
                    "native-floor-lag"
                } else {
                    "native-plateau"
                };
                diagnose!(
                    reason,
                    at(at),
                    native(native_time),
                    watermark(Some(floor), &high_water),
                );
            }
            return Err(Cause::ScopeChanged);
        }
        // Whole-second observations lose phase; keep the earlier monotonic floor.
        let time = native_time.max(floor);
        // A native anchor retains its validated fractional floor. A rounded
        // projection of that same sample can trail the original start by one
        // second; sequence, rollback and plateau checks above still apply.
        // Scalar anchors have no retained native evidence for this adjustment.
        if time < self.started || native_time < self.started && high_water.native_time.is_none() {
            #[cfg(test)]
            diagnose!("native-before-start", at(at), native(native_time), watermark(Some(floor), &high_water));
            return Err(Cause::ScopeChanged);
        }
        if crate::spending::server_day(time).ok() != Some(self.day) {
            #[cfg(test)]
            diagnose!(
                "retained-floor-service-day",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
            );
            return Err(Cause::ScopeChanged);
        }
        let mut bounds = checked!(
            constraints.inner.lock().map_err(|_| Cause::ScopeChanged),
            "bounds-lock",
            at(at),
            native(native_time),
            watermark(Some(floor), &high_water),
        )?;
        if bounds.epoch.is_some_and(|expected| expected != epoch) {
            #[cfg(test)]
            diagnose!(
                "activity-epoch",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
                bounds(&bounds),
            );
            return Err(Cause::ScopeChanged);
        }
        if let Some(expiry) = bounds.absolute_expiry {
            let base = checked!(
                clock.time.ok_or(Cause::ScopeChanged),
                "expiry-native-base-missing",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
                bounds(&bounds),
            )?;
            let remaining = checked!(
                i64::from(expiry)
                    .checked_sub(base)
                    .filter(|value| *value > 0)
                    .ok_or(Cause::ScopeChanged),
                "absolute-expiry-nonpositive-or-range",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
                bounds(&bounds),
            )?;
            let deadline = checked!(
                clock
                    .at
                    .checked_add(Duration::from_secs(remaining as u64))
                    .ok_or(Cause::ScopeChanged),
                "expiry-monotonic-range",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
                bounds(&bounds),
            )?;
            bounds.deadline = Some(bounds.deadline.map_or(deadline, |old| old.min(deadline)));
            if time >= i64::from(expiry) {
                #[cfg(test)]
                diagnose!(
                    "absolute-expiry-reached",
                    at(at),
                    native(native_time),
                    watermark(Some(floor), &high_water),
                    bounds(&bounds),
                );
                return Err(Cause::ScopeChanged);
            }
        }
        if bounds.deadline.is_some_and(|deadline| at >= deadline) {
            #[cfg(test)]
            diagnose!(
                "monotonic-deadline-reached",
                at(at),
                native(native_time),
                watermark(Some(floor), &high_water),
                bounds(&bounds),
            );
            return Err(Cause::ScopeChanged);
        }
        let checked = Observation {
            role_sequence: role.sequence,
            role_hash: format!("{:x}", Sha256::digest(&role.body)),
            clock_sequence: clock.sequence,
            time,
            at,
            epoch,
            deadline: bounds.deadline,
        };
        if time > floor {
            high_water.time = native_base;
            high_water.at = clock.at;
        }
        if high_water
            .native_time
            .is_none_or(|previous| native_base > previous)
        {
            high_water.native_time = Some(native_base);
            high_water.native_at = clock.at;
        }
        high_water.role_sequence = role.sequence;
        high_water.clock_sequence = clock.sequence;
        Ok(SendGuard {
            scope: self.clone(),
            constraints: constraints.clone(),
            checked,
            wire_assets: Arc::new(OnceLock::new()),
            free_receipt:None,
        })
    }
}

#[cfg(test)]
#[path = "projection_phase_tests.rs"]
#[rustfmt::skip]
mod projection_phase_tests;

impl SendGuard {
    pub(crate) fn formation_admission(&self)->Result<Option<crate::formation::admission::Admission>,Cause>{Ok(self.constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.formation.clone())}
    pub(crate) fn festivalclaim_scope(&self)->Result<Option<crate::login::service::festivalclaim_scope::StageScope>,Cause>{
        Ok(self.constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.festivalclaim.clone())
    }
    pub(crate) fn holy_refine_admission(&self)->Result<Option<crate::holy_refine::admission::Admission>,Cause>{Ok(self.constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.holy_refine.clone())}
    pub(crate) fn stargod_admission(&self) -> Result<Option<crate::stargod::admission::Admission>, Cause> {
        Ok(self.constraints.inner.lock().map_err(|_| Cause::ScopeChanged)?.stargod.clone())
    }
    pub(crate) fn account_send_permit(
        &self,
    ) -> Result<Option<crate::accounts::SendPermit>, Cause> {
        if self.constraints.inner.lock().map_err(|_| Cause::ScopeChanged)?.result_only {
            return Err(Cause::ScopeChanged);
        }
        if let Some(original)=self.formation_admission()?{return original.send_permit().map(Some).map_err(|_|Cause::ScopeChanged);}
        if let Some(original)=self.holy_refine_admission()?{return original.send_permit().map(Some).map_err(|_|Cause::ScopeChanged);}
        if let Some(original) = self.stargod_admission()? {
            return original.send_permit().map(Some).map_err(|_| Cause::ScopeChanged);
        }
        if let Some(step)=self.constraints.inner.lock().map_err(|_|Cause::ScopeChanged)?.complete_daily.clone(){return step.account_send_permit().map(Some).map_err(|_|Cause::ScopeChanged);}
        if let Some(scope)=self.festivalclaim_scope()?{return scope.account_send_permit().map(Some).map_err(|_|Cause::ScopeChanged);}
        let phase = self.constraints.inner.lock().map_err(|_| Cause::ScopeChanged)?
            .dispatch_phase.clone();
        phase.map(|phase| phase.account_send_permit())
            .transpose()
            .map(Option::flatten)
            .map_err(|_| Cause::ScopeChanged)
    }
    #[cfg(test)]
    pub(crate) fn diagnose_refusal(&self, reason: &'static str, input: ScopeRefusalInput<'_>) {
        let at = input.at.unwrap_or_else(Instant::now);
        eprintln!(
            "[native-sendguard-refusal] reason={reason} checked_role_sequence={} checked_clock_sequence={} checked_epoch={} checked_age_ms={:?} checked_deadline_expired={:?} wire_recorded={}",
            self.checked.role_sequence,
            self.checked.clock_sequence,
            self.checked.epoch,
            at.checked_duration_since(self.checked.at)
                .map(|age| age.as_millis().min(u128::from(u64::MAX)) as u64),
            self.checked.deadline.map(|deadline| at >= deadline),
            self.wire_assets.get().is_some(),
        );
        self.scope
            .diagnose_refusal(reason, &self.constraints, input);
    }

    pub(crate) fn check_assets(
        &self,
        latest: Option<&crate::assets::Snapshot>,
    ) -> Result<(), Cause> {
        self.constraints.check_assets(latest)
    }

    pub(crate) fn record_wire_assets(
        &self,
        sequence: u64,
        latest: Option<&crate::assets::Snapshot>,
    ) -> Result<(), Cause> {
        self.check_assets(latest)?;
        if sequence < self.checked.role_sequence.max(self.checked.clock_sequence)
            || latest.is_some_and(|snapshot| snapshot.sequence > sequence)
        {
            return Err(Cause::ScopeChanged);
        }
        // The actor calls this only after final admission, immediately before perform.
        self.wire_assets
            .set(WireAssetObservation {
                sequence,
                snapshot: latest.cloned(),
            })
            .map_err(|_| Cause::ScopeChanged)
    }

    pub(crate) fn wire_assets(&self) -> Option<&WireAssetObservation> {
        self.wire_assets.get()
    }

    pub(crate) fn server_time(&self) -> i64 {
        self.checked.time
    }

    pub(crate) fn publication_time(
        &self,
        session: &Session,
        observation: &NativeTime,
        cancel: &CancellationToken,
    ) -> Result<i64, Cause> {
        if cancel.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        if session.scope_nonce() != self.scope.nonce {
            return Err(Cause::ScopeChanged);
        }
        let high_water = self
            .scope
            .high_water
            .lock()
            .map_err(|_| Cause::ScopeChanged)?;
        let elapsed = high_water
            .at
            .elapsed()
            .as_secs()
            .try_into()
            .map_err(|_| Cause::ScopeChanged)?;
        let floor = high_water
            .time
            .checked_add(elapsed)
            .ok_or(Cause::ScopeChanged)?;
        let now = observation
            .server_time(session)?
            .max(floor)
            .max(self.checked.time);
        let bounds = self
            .constraints
            .inner
            .lock()
            .map_err(|_| Cause::ScopeChanged)?;
        if session.native_role_sequence() != self.checked.role_sequence
            || observation.sequence() != self.checked.clock_sequence
            || now < self.scope.started
            || crate::spending::server_day(now).ok() != Some(self.scope.day)
            || bounds
                .epoch
                .is_some_and(|epoch| epoch != session.activity_epoch())
            || bounds
                .absolute_expiry
                .is_some_and(|expiry| now >= i64::from(expiry))
            || bounds
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            #[cfg(test)]
            eprintln!(
                "[native-time-refusal] method=publication_time role_sequence={} checked_role={} clock_sequence={} checked_clock={} now={now} started={} day={} expiry={:?} deadline={:?} epoch={:?} current_epoch={}",
                session.native_role_sequence(), self.checked.role_sequence,
                observation.sequence(), self.checked.clock_sequence, self.scope.started,
                self.scope.day, bounds.absolute_expiry, bounds.deadline, bounds.epoch,
                session.activity_epoch(),
            );
            return Err(Cause::ScopeChanged);
        }
        if cancel.is_cancelled() {
            return Err(Cause::Cancelled);
        }
        Ok(now)
    }
    pub(crate) fn service_day(&self) -> i64 {
        self.scope.day
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"native-send-scope",
            "rid":self.scope.rid,"server":self.scope.server,"name":self.scope.name,
            "startedServerTime":self.scope.started,"serviceDay":self.scope.day,
            "roleSequence":self.checked.role_sequence,"roleBodySha256":self.checked.role_hash,
            "clockSequence":self.checked.clock_sequence,"serverTime":self.checked.time,
            "activityEpoch":self.checked.epoch,
            "checkedElapsedMillis":self.checked.at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
            "remainingMillis":self.checked.deadline.map(|deadline|deadline.saturating_duration_since(Instant::now()).as_millis().min(u128::from(u64::MAX)) as u64),
            "sessionPinned":true,
        })
    }
    pub(crate) fn recheck(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<Self, Cause> {
        if self.wire_assets.get().is_some()
            || self
                .checked
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            #[cfg(test)]
            self.diagnose_refusal(
                if self.wire_assets.get().is_some() {
                    "sendguard-wire-already-recorded"
                } else {
                    "sendguard-checked-deadline-reached"
                },
                ScopeRefusalInput::new(nonce, role, clock, epoch),
            );
            return Err(Cause::ScopeChanged);
        }
        let mut checked = self
            .scope
            .check(codec, nonce, role, clock, epoch, &self.constraints)?;
        checked.wire_assets = Arc::clone(&self.wire_assets);
        Ok(checked)
    }
    pub(crate) fn check_ack_window(
        &self,
        cache: &std::collections::VecDeque<Packet>,
        current_sequence: u64,
    ) -> Result<(), Cause> {
        if let Some(original) = self.stargod_admission()? {
            original.check_equipment_window(cache, current_sequence).map_err(|_| Cause::ScopeChanged)?;
        }
        if let Some(original)=self.holy_refine_admission()?{original.check_window(cache,current_sequence).map_err(|_|Cause::ScopeChanged)?;}
        self.constraints.check_ack_window(cache, current_sequence)
    }
}

fn complete<'a>(codec: &Codec, packet: &'a Packet) -> Option<&'a Value> {
    if !packet.tail.is_empty() {
        return None;
    }
    let data = packet.data.as_ref()?;
    let decoded = codec.decode(packet.command, &packet.body).ok()?;
    (decoded.tail.is_empty() && decoded.data == *data).then_some(data)
}
#[path = "run_scope_daily_submission.rs"]
mod daily_submission;

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1793621877;

    struct Fixture {
        codec: Codec,
        scope: RunScope,
        role: Packet,
    }
    impl Fixture {
        fn new() -> Self {
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let expected = Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Fixture".into(),
                level: 1,
            };
            let data: Value = codec.schema.recv["10301"]
                .iter()
                .map(|field| {
                    let value = match field.name.as_str() {
                        "rid" => json!(expected.rid),
                        "srv_id" => json!(expected.server_id),
                        "name" => json!(expected.name),
                        _ if field.kind == "string" => json!(""),
                        _ if field.kind == "array" => json!([]),
                        _ => json!(0),
                    };
                    (field.name.clone(), value)
                })
                .collect();
            let body = crate::codec::encode_fields(&codec.schema.recv["10301"], &data, 0).unwrap();
            Self {
                scope: RunScope::synthetic(&expected, NOW, SessionNonce::generate()).unwrap(),
                codec,
                role: Packet {
                    sequence: 1,
                    command: 10301,
                    body: body.into(),
                    data: Some(data),
                    tail: vec![].into(),
                },
            }
        }
        fn check(
            &self,
            clock: &NativeClock,
            constraints: &Constraints,
        ) -> Result<SendGuard, Cause> {
            self.scope.check(
                &self.codec,
                self.scope.nonce,
                Some(&self.role),
                Some(clock),
                0,
                constraints,
            )
        }
    }

    fn native_time(nonce: SessionNonce, sequence: u64, time: i64, at: Instant) -> NativeTime {
        NativeTime {
            nonce,
            sequence,
            time,
            at,
            lineage: ClockLineage {
                time,
                at,
                plateau_at: at,
            },
        }
    }

    #[test]
    fn read21_post_ack_refresh_requires_the_exact_expired_native_sample() {
        let nonce = SessionNonce::generate();
        let at = Instant::now() - Duration::from_secs(11);
        let retained = native_time(nonce, 5, NOW, at);
        let current = NativeClock { sequence: 5, time: Some(NOW), at };
        assert!(retained.dispatch_post_ack_read_time(nonce, Some(&current)).unwrap() >= NOW + 11);
        assert!(retained.dispatch_post_ack_read_time(SessionNonce::generate(), Some(&current)).is_err());
        assert!(retained.dispatch_post_ack_read_time(nonce, None).is_err());
        for changed in [
            NativeClock { sequence: 6, time: Some(NOW), at },
            NativeClock { sequence: 5, time: Some(NOW - 1), at },
            NativeClock { sequence: 5, time: None, at },
            NativeClock { sequence: 5, time: Some(NOW), at: at + Duration::from_millis(1) },
        ] {
            assert!(retained.dispatch_post_ack_read_time(nonce, Some(&changed)).is_err());
        }
        let fresh_at = Instant::now();
        let fresh = native_time(nonce, 5, NOW, fresh_at);
        let fresh_native = NativeClock { sequence: 5, time: Some(NOW), at: fresh_at };
        assert!(fresh.dispatch_post_ack_read_time(nonce, Some(&fresh_native)).is_err());
        let mut corrupt = retained;
        corrupt.lineage.plateau_at = at + Duration::from_secs(1);
        assert!(corrupt.dispatch_post_ack_read_time(nonce, Some(&current)).is_err());
    }

    #[test]
    fn native_lineage_rejects_frozen_rollback_lag_foreign_and_regressed_samples() {
        let at = Instant::now();
        let nonce = SessionNonce::generate();
        let origin = at - Duration::from_millis(11050);
        let first = native_time(nonce, 2, NOW, origin);
        for next in [
            native_time(nonce, 3, NOW, at),
            native_time(nonce, 3, NOW - 1, at),
            native_time(nonce, 3, NOW + 8, at),
            native_time(SessionNonce::generate(), 3, NOW + 11, at),
            native_time(nonce, 1, NOW + 11, at),
            native_time(nonce, 2, NOW, at),
        ] {
            assert_eq!(next.continue_from(&first).err(), Some(Cause::ScopeChanged));
        }
        let advancing = native_time(nonce, 3, NOW + 11, at)
            .continue_from(&first)
            .unwrap();
        assert_eq!(advancing.lineage.at, origin);
        assert_eq!(advancing.lineage.time, NOW);
        assert_eq!(
            advancing.at, at,
            "only the actual latest sample supplies freshness"
        );
        assert_eq!(first.at, origin, "the old sample is not revived");
        assert!(first.at.elapsed() >= NATIVE_CLOCK_MAX_AGE);
        let reused = native_time(nonce, 3, NOW + 11, at)
            .continue_from(&advancing)
            .unwrap();
        assert_eq!(reused.lineage.at, origin);
        assert_eq!(
            reused.at, advancing.at,
            "same-sequence reuse cannot renew age"
        );
    }

    #[test]
    fn native_lineage_keeps_first_plateau_and_fractional_floor_phase() {
        let at = Instant::now();
        let nonce = SessionNonce::generate();
        let first = native_time(nonce, 1, NOW, at - Duration::from_millis(1100));
        let middle = native_time(nonce, 2, NOW, at - Duration::from_millis(600))
            .continue_from(&first)
            .unwrap();
        assert_eq!(middle.lineage.plateau_at, first.at);
        assert_eq!(
            native_time(nonce, 3, NOW, at).continue_from(&middle).err(),
            Some(Cause::ScopeChanged),
            "subsecond new frames cannot repeatedly restart a frozen native plateau",
        );
        let first = native_time(nonce, 4, NOW, at - Duration::from_millis(1900));
        let next = native_time(nonce, 5, NOW + 1, at)
            .continue_from(&first)
            .unwrap();
        assert_eq!(next.lineage.at, first.at);
        assert_eq!(next.time_at(at).unwrap(), NOW + 1);
        assert_eq!(
            next.time_at(at + Duration::from_millis(200)).unwrap(),
            NOW + 2
        );
    }

    #[test]
    fn native_scope_retained_fractional_start_does_not_accept_future_scalar_or_raw_rollback() {
        let fixture = Fixture::new();
        let at = Instant::now();
        let nonce = fixture.scope.nonce;
        let first = native_time(nonce, 2, NOW, at - Duration::from_millis(2100));
        let latest = native_time(nonce, 3, NOW + 1, at - Duration::from_millis(200))
            .continue_from(&first).unwrap();
        let started = latest.time_at(at).unwrap();
        assert_eq!(started, NOW + 2);
        let role = Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 1 };
        let scope = RunScope::anchor_native(&role, started, &latest, started).unwrap();
        let clock = NativeClock { sequence: 3, time: Some(NOW + 1), at: latest.at };
        let bounds = Constraints::role_day();
        assert_eq!(scope.check(&fixture.codec, nonce, Some(&fixture.role), Some(&clock), 0, &bounds).unwrap().server_time(), started);
        let scalar = RunScope::anchor(&role, started, nonce).unwrap();
        assert_eq!(scalar.check(&fixture.codec, nonce, Some(&fixture.role), Some(&clock), 0, &bounds).err(), Some(Cause::ScopeChanged));
        let rollback = NativeClock { sequence: 4, time: Some(NOW), at };
        assert_eq!(scope.check(&fixture.codec, nonce, Some(&fixture.role), Some(&rollback), 0, &bounds).err(), Some(Cause::ScopeChanged));
        let mut expired = Constraints::role_day();
        expired.bound_absolute_expiry(u32::try_from(started).unwrap()).unwrap();
        assert_eq!(scope.check(&fixture.codec, nonce, Some(&fixture.role), Some(&clock), 0, &expired).err(), Some(Cause::ScopeChanged));
    }

    #[test]
    fn initial_native_scope_keeps_phase_expiry_and_original_scalar_day() {
        for fault in ["sameDay", "expiry", "midnight"] {
            let fixture = Fixture::new();
            let at = Instant::now();
            let base = if fault == "midnight" {
                (crate::spending::server_day(NOW).unwrap() + 1) * 86400 - 28800 - 2
            } else {
                NOW
            };
            let nonce = fixture.scope.nonce;
            let first = native_time(nonce, 2, base, at - Duration::from_millis(2100));
            let latest = native_time(nonce, 3, base + 1, at - Duration::from_millis(200))
                .continue_from(&first)
                .unwrap();
            let started = latest.time_at(latest.at).unwrap();
            assert_eq!(started, base + 1);
            let now = latest.time_at(at).unwrap();
            assert_eq!(now, base + 2);
            let role = Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Fixture".into(),
                level: 1,
            };
            let scope = RunScope::anchor_native(&role, started, &latest, now);
            if fault == "midnight" {
                assert_eq!(scope.err(), Some(Cause::ScopeChanged.to_string()));
                continue;
            }
            let scope = scope.unwrap();
            assert_eq!(scope.started, started);
            {
                let water = scope.high_water.lock().unwrap();
                assert_eq!(water.time, base);
                assert_eq!(water.at, first.at);
                assert_eq!(water.native_time, Some(base + 1));
                assert_eq!(water.native_at, latest.at);
                assert_eq!(water.clock_sequence, latest.sequence);
            }
            let mut bounds = Constraints::role_day();
            if fault == "expiry" {
                bounds
                    .bound_absolute_expiry(u32::try_from(base + 2).unwrap())
                    .unwrap();
            }
            let clock = NativeClock {
                sequence: 3,
                time: Some(base + 1),
                at: latest.at,
            };
            let guard = scope.check(
                &fixture.codec,
                nonce,
                Some(&fixture.role),
                Some(&clock),
                0,
                &bounds,
            );
            if fault == "expiry" {
                assert_eq!(guard.err(), Some(Cause::ScopeChanged));
            } else {
                assert_eq!(guard.unwrap().server_time(), base + 2);
            }
        }
    }

    #[test]
    fn integral_clock_phase_lag_keeps_monotonic_floor_without_resetting_it() {
        let fixture = Fixture::new();
        let at = Instant::now();
        {
            let mut water = fixture.scope.high_water.lock().unwrap();
            water.at = at - Duration::from_millis(3028);
            water.native_time = Some(NOW + 1);
            water.native_at = at - Duration::from_millis(1200);
            water.clock_sequence = 16;
        }
        let clock = NativeClock {
            sequence: 24,
            time: Some(NOW + 2),
            at: at - Duration::from_millis(212),
        };
        let bounds = Constraints::role_day();
        let guard = fixture.check(&clock, &bounds).unwrap();
        assert_eq!(guard.server_time(), NOW + 3);
        assert_eq!(fixture.scope.high_water.lock().unwrap().time, NOW);
        assert_eq!(
            fixture.scope.high_water.lock().unwrap().at,
            at - Duration::from_millis(3028)
        );
        let again = fixture.check(&clock, &bounds).unwrap();
        assert!(again.server_time() >= guard.server_time());
    }

    #[test]
    fn integral_clock_rejects_raw_rollback_two_second_lag_and_fresh_stagnation() {
        for fault in ["rollback", "lag", "stagnant"] {
            let fixture = Fixture::new();
            let at = Instant::now();
            {
                let mut water = fixture.scope.high_water.lock().unwrap();
                water.clock_sequence = 16;
                water.native_time = Some(if fault == "rollback" {
                    NOW + 3
                } else {
                    NOW + 2
                });
                water.native_at = at - Duration::from_millis(1300);
                water.at = at - Duration::from_millis(if fault == "lag" { 4028 } else { 3028 });
            }
            let clock = NativeClock {
                sequence: 24,
                time: Some(NOW + 2),
                at,
            };
            assert_eq!(
                fixture.check(&clock, &Constraints::role_day()).err(),
                Some(Cause::ScopeChanged),
                "{fault}"
            );
        }
    }

    #[test]
    fn retained_clock_extrapolates_but_a_new_frozen_sample_cannot_restart_it() {
        let fixture = Fixture::new();
        let at = Instant::now();
        let retained = NativeClock {
            sequence: 1,
            time: Some(NOW),
            at: at - Duration::from_secs(4),
        };
        let bounds = Constraints::role_day();
        assert_eq!(
            fixture.check(&retained, &bounds).unwrap().server_time(),
            NOW + 4
        );
        assert!(fixture.check(&retained, &bounds).is_ok());
        let refreshed = NativeClock {
            sequence: 2,
            time: Some(NOW),
            at,
        };
        assert_eq!(
            fixture.check(&refreshed, &bounds).err(),
            Some(Cause::ScopeChanged)
        );
    }

    #[test]
    fn delayed_prepare_measures_stagnation_at_observation_not_check_time() {
        for prior_sample in [false, true] {
            let fixture = Fixture::new();
            let at = Instant::now();
            {
                let mut water = fixture.scope.high_water.lock().unwrap();
                water.at = at - Duration::from_millis(1100);
                water.native_at = water.at;
                water.native_time = prior_sample.then_some(NOW);
                water.clock_sequence = u64::from(prior_sample);
            }
            let clock = NativeClock {
                sequence: 2,
                time: Some(NOW),
                at: at - Duration::from_millis(450),
            };
            let bounds = Constraints::role_day();
            assert_eq!(
                fixture.check(&clock, &bounds).unwrap().server_time(),
                NOW + 1,
                "prior_sample={prior_sample}"
            );
        }
    }

    #[test]
    fn phase_lag_never_extends_expiry_or_the_service_day() {
        for cross_day in [false, true] {
            let mut fixture = Fixture::new();
            let start = if cross_day {
                fixture.scope.day * 86400 - 8 * 3600 + 86397
            } else {
                NOW
            };
            fixture.scope.started = start;
            let at = Instant::now();
            {
                let mut water = fixture.scope.high_water.lock().unwrap();
                water.time = start;
                water.at = at - Duration::from_millis(3028);
                water.native_time = Some(start + 1);
                water.native_at = at - Duration::from_millis(1200);
            }
            let clock = NativeClock {
                sequence: 2,
                time: Some(start + 2),
                at: at - Duration::from_millis(212),
            };
            let mut bounds = Constraints::role_day();
            if !cross_day {
                bounds
                    .bound_absolute_expiry(u32::try_from(start + 3).unwrap())
                    .unwrap();
            }
            assert_eq!(
                fixture.check(&clock, &bounds).err(),
                Some(Cause::ScopeChanged),
                "cross_day={cross_day}"
            );
        }
    }

    #[test]
    fn bounds_only_tighten_and_clones_share_the_first_deadline() {
        let mut bounds = Constraints::role_day();
        bounds.pin_catalog(2).unwrap();
        bounds.pin_catalog(2).unwrap();
        assert!(bounds.pin_catalog(3).is_err());
        bounds.bound_absolute_expiry(1793621977).unwrap();
        bounds.bound_absolute_expiry(1793622877).unwrap();
        bounds.bound_absolute_expiry(1793621900).unwrap();
        assert_eq!(
            bounds.inner.lock().unwrap().absolute_expiry,
            Some(1793621900)
        );
        assert!(bounds.bound_absolute_expiry(0).is_err());
        let mut alias = bounds.clone();
        let first = Instant::now() + Duration::from_secs(5);
        bounds.bound_deadline(first);
        alias.bound_deadline(first + Duration::from_secs(50));
        assert_eq!(bounds.inner.lock().unwrap().deadline, Some(first));
        alias.bound_deadline(first - Duration::from_secs(1));
        assert_eq!(
            bounds.inner.lock().unwrap().deadline,
            Some(first - Duration::from_secs(1))
        );
        bounds.pin_ack_window(10945, 7).unwrap();
        alias.pin_ack_window(10945, 7).unwrap();
        assert!(alias.pin_ack_window(10945, 8).is_err());
        assert!(Constraints::role_day().pin_ack_window(28704, 7).is_err());
        assert!(Constraints::role_day()
            .pin_ack_window(10945, u64::MAX)
            .is_err());
    }

    fn asset_snapshot(value: Value) -> crate::assets::Snapshot {
        crate::assets::Snapshot {
            sequence: 1,
            data: Some(value),
        }
    }

    #[test]
    fn default_asset_constraints_do_not_change_unrelated_consumers() {
        let constraints = Constraints::role_day();
        assert!(constraints.check_assets(None).is_ok());
        assert!(constraints
            .check_assets(Some(&crate::assets::Snapshot {
                sequence: 2,
                data: None,
            }))
            .is_ok());
        let fixture = Fixture::new();
        let clock = NativeClock {
            sequence: 2,
            time: Some(NOW),
            at: Instant::now(),
        };
        assert!(fixture
            .check(&clock, &constraints)
            .unwrap()
            .check_assets(None)
            .is_ok());
    }

    #[test]
    fn idle_asset_predicate_uses_latest_complete_values_widened_sum_and_immutable_pair() {
        let mut constraints = Constraints::role_day();
        constraints.require_idle_headroom(100, 2000).unwrap();
        assert!(constraints.require_idle_headroom(100, 2000).is_ok());
        assert!(constraints.clone().require_idle_headroom(99, 2000).is_err());
        assert!(constraints
            .clone()
            .require_idle_headroom(100, 1999)
            .is_err());
        assert!(Constraints::role_day()
            .require_idle_headroom(1, 100_001)
            .is_err());
        let good = json!({"lev":90,"coin":0,"activity":0,"energy":24900,"energy_max":27000});
        assert!(constraints
            .check_assets(Some(&asset_snapshot(good.clone())))
            .is_ok());
        for value in [
            json!({"lev":90,"coin":0,"activity":0,"energy":24901,"energy_max":27000}),
            json!({"lev":90,"coin":0,"activity":0,"energy":26950,"energy_max":27000}),
            json!({"lev":90,"coin":0,"activity":0,"energy":1000,"energy_max":3000}),
            json!({"lev":90,"coin":0,"activity":0,"energy":1,"energy_max":0}),
            json!({"lev":90,"coin":0,"activity":0,"energy":3001,"energy_max":3000}),
            json!({"lev":90,"coin":0,"activity":0,"energy":true,"energy_max":27000}),
            json!({"lev":90,"coin":0,"activity":0,"energy":1000}),
        ] {
            assert_eq!(
                constraints.check_assets(Some(&asset_snapshot(value))),
                Err(Cause::ScopeChanged)
            );
        }
        assert_eq!(constraints.check_assets(None), Err(Cause::ScopeChanged));
        let mut current = crate::assets::Snapshot::full(1, Some(good));
        current.apply(2, Some(&json!({"assets":[{"label":7,"val":24901}]})));
        assert_eq!(
            constraints.check_assets(Some(&current)),
            Err(Cause::ScopeChanged)
        );
        current.apply(3, Some(&json!({"assets":[{"label":7,"val":1000}]})));
        assert!(constraints.check_assets(Some(&current)).is_ok());
        current.apply(4, Some(&json!({"assets":[{"label":3,"val":123}]})));
        assert!(constraints.check_assets(Some(&current)).is_ok());
        current.apply(5, None);
        assert_eq!(
            constraints.check_assets(Some(&current)),
            Err(Cause::ScopeChanged)
        );
        let mut widened = Constraints::role_day();
        widened.require_idle_headroom(u32::MAX, 100_000).unwrap();
        assert_eq!(
            widened.check_assets(Some(&asset_snapshot(
                json!({"lev":90,"coin":0,"activity":0,"energy":u32::MAX,"energy_max":u32::MAX})
            ))),
            Err(Cause::ScopeChanged)
        );
    }

    #[test]
    fn personal_level_and_guard_asset_checks_accept_growth_but_not_invalidation_or_weaker_rebinding(
    ) {
        let mut constraints = Constraints::role_day();
        constraints.require_personal_level(90).unwrap();
        let mut alias = constraints.clone();
        alias.require_personal_level(80).unwrap();
        assert!(Constraints::role_day().require_personal_level(0).is_err());
        let fixture = Fixture::new();
        let clock = NativeClock {
            sequence: 2,
            time: Some(NOW),
            at: Instant::now(),
        };
        let guard = fixture.check(&clock, &constraints).unwrap();
        for level in [90, 91, 65535] {
            let current = asset_snapshot(json!({"lev":level,"coin":0,"activity":0}));
            assert!(constraints.check_assets(Some(&current)).is_ok());
            assert!(guard.check_assets(Some(&current)).is_ok());
        }
        for current in [
            asset_snapshot(json!({"lev":89,"coin":0,"activity":0})),
            asset_snapshot(json!({"lev":0,"coin":0,"activity":0})),
            asset_snapshot(json!({"lev":65536,"coin":0,"activity":0})),
            asset_snapshot(json!({"lev":90,"activity":0})),
            crate::assets::Snapshot {
                sequence: 3,
                data: None,
            },
        ] {
            assert_eq!(
                constraints.check_assets(Some(&current)),
                Err(Cause::ScopeChanged)
            );
            assert_eq!(guard.check_assets(Some(&current)), Err(Cause::ScopeChanged));
        }
        alias.require_personal_level(91).unwrap();
        assert_eq!(
            guard.check_assets(Some(&asset_snapshot(
                json!({"lev":90,"coin":0,"activity":0})
            ))),
            Err(Cause::ScopeChanged)
        );
        assert!(guard
            .check_assets(Some(&asset_snapshot(
                json!({"lev":91,"coin":123,"activity":0})
            )))
            .is_ok());
    }

    #[test]
    fn wire_asset_record_is_single_use_and_shared_across_clones_and_native_rechecks() {
        let fixture = Fixture::new();
        let clock = NativeClock {
            sequence: 2,
            time: Some(NOW),
            at: Instant::now(),
        };
        let constraints = Constraints::role_day();
        let guard = fixture.check(&clock, &constraints).unwrap();
        let alias = guard.clone();
        let rechecked = guard
            .recheck(
                &fixture.codec,
                fixture.scope.nonce,
                Some(&fixture.role),
                Some(&clock),
                0,
            )
            .unwrap();
        assert!(guard.wire_assets().is_none());
        assert!(alias.wire_assets().is_none());
        assert!(rechecked.wire_assets().is_none());
        let mut latest = crate::assets::Snapshot::full(
            3,
            Some(json!({"lev":90,"coin":0,"activity":0,"energy":1100,"energy_max":27000})),
        );
        rechecked.record_wire_assets(4, Some(&latest)).unwrap();
        latest.apply(5, Some(&json!({"assets":[{"label":7,"val":1200}]})));
        for shared in [&guard, &alias, &rechecked] {
            let observation = shared.wire_assets().unwrap();
            assert_eq!(observation.sequence(), 4);
            assert_eq!(observation.snapshot().unwrap().sequence, 3);
            assert_eq!(
                observation.snapshot().unwrap().data.as_ref().unwrap()["energy"],
                1100
            );
            assert_eq!(
                shared.record_wire_assets(5, Some(&latest)),
                Err(Cause::ScopeChanged)
            );
            assert_eq!(
                shared
                    .recheck(
                        &fixture.codec,
                        fixture.scope.nonce,
                        Some(&fixture.role),
                        Some(&clock),
                        0
                    )
                    .err(),
                Some(Cause::ScopeChanged)
            );
        }
        let independent = fixture.check(&clock, &constraints).unwrap();
        assert!(independent.wire_assets().is_none());
        independent.record_wire_assets(5, Some(&latest)).unwrap();
        assert_eq!(
            independent
                .wire_assets()
                .unwrap()
                .snapshot()
                .unwrap()
                .data
                .as_ref()
                .unwrap()["energy"],
            1200
        );
    }

    #[test]
    fn rejected_asset_native_or_boundary_checks_leave_wire_record_unused() {
        let fixture = Fixture::new();
        let clock = NativeClock {
            sequence: 2,
            time: Some(NOW),
            at: Instant::now(),
        };
        let mut constraints = Constraints::role_day();
        constraints.require_idle_headroom(100, 2000).unwrap();
        let guard = fixture.check(&clock, &constraints).unwrap();
        assert_eq!(
            guard
                .recheck(
                    &fixture.codec,
                    SessionNonce::generate(),
                    Some(&fixture.role),
                    Some(&clock),
                    0
                )
                .err(),
            Some(Cause::ScopeChanged)
        );
        assert!(guard.wire_assets().is_none());
        let bad = crate::assets::Snapshot {
            sequence: 3,
            data: None,
        };
        assert_eq!(guard.check_assets(Some(&bad)), Err(Cause::ScopeChanged));
        assert_eq!(
            guard.record_wire_assets(3, Some(&bad)),
            Err(Cause::ScopeChanged)
        );
        assert!(guard.wire_assets().is_none());
        let good = crate::assets::Snapshot::full(
            3,
            Some(json!({"lev":90,"coin":0,"activity":0,"energy":1100,"energy_max":27000})),
        );
        assert_eq!(guard.record_wire_assets(1, None), Err(Cause::ScopeChanged));
        let earlier = crate::assets::Snapshot::full(0, good.data.clone());
        assert_eq!(
            guard.record_wire_assets(1, Some(&earlier)),
            Err(Cause::ScopeChanged)
        );
        assert!(guard.wire_assets().is_none());
        assert_eq!(
            guard.record_wire_assets(2, Some(&good)),
            Err(Cause::ScopeChanged)
        );
        assert!(guard.wire_assets().is_none());
        guard.record_wire_assets(4, Some(&good)).unwrap();
        assert_eq!(guard.wire_assets().unwrap().sequence(), 4);

        let expired = fixture.check(&clock, &Constraints::role_day()).unwrap();
        expired.constraints.clone().bound_deadline(Instant::now());
        assert_eq!(
            expired
                .recheck(
                    &fixture.codec,
                    fixture.scope.nonce,
                    Some(&fixture.role),
                    Some(&clock),
                    0
                )
                .err(),
            Some(Cause::ScopeChanged)
        );
        assert!(expired.wire_assets().is_none());
    }

    #[test]
    fn default_admission_can_record_missing_or_invalid_assets_without_fabricating_values() {
        for latest in [
            None,
            Some(crate::assets::Snapshot {
                sequence: 3,
                data: None,
            }),
        ] {
            let fixture = Fixture::new();
            let clock = NativeClock {
                sequence: 2,
                time: Some(NOW),
                at: Instant::now(),
            };
            let guard = fixture.check(&clock, &Constraints::role_day()).unwrap();
            guard.record_wire_assets(4, latest.as_ref()).unwrap();
            let observation = guard.wire_assets().unwrap();
            assert_eq!(observation.sequence(), 4);
            assert!(observation
                .snapshot()
                .and_then(|snapshot| snapshot.data.as_ref())
                .is_none());
            assert_eq!(guard.record_wire_assets(5, None), Err(Cause::ScopeChanged));
        }
    }
    #[test]
    fn recorded_current_guard_requires_original_record_and_keeps_pre_send_single_use() {
        let fixture = Fixture::new();
        let clock = NativeClock { sequence: 2, time: Some(NOW), at: Instant::now() };
        let guard = fixture.check(&clock, &Constraints::role_day()).unwrap();
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&clock), 0), Err(Cause::ScopeChanged));
        guard.record_wire_assets(4, None).unwrap();
        let alias = guard.clone();
        for original in [&guard, &alias] {
            let result: Result<(), Cause> = original.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&clock), 0);
            assert!(result.is_ok());
            assert_eq!(original.wire_assets().unwrap().sequence(), 4);
            assert_eq!(original.record_wire_assets(5, None), Err(Cause::ScopeChanged));
            assert_eq!(original.recheck(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&clock), 0).err(), Some(Cause::ScopeChanged));
        }
        assert!(Arc::ptr_eq(&guard.wire_assets, &alias.wire_assets));
    }

    #[test]
    fn recorded_current_guard_rechecks_native_identity_clock_epoch_and_live_deadline() {
        let fixture = Fixture::new();
        let clock = NativeClock { sequence: 2, time: Some(NOW), at: Instant::now() };
        let mut constraints = Constraints::role_day();
        constraints.pin_catalog(0).unwrap();
        let guard = fixture.check(&clock, &constraints).unwrap();
        guard.record_wire_assets(4, None).unwrap();
        assert!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&clock), 0).is_ok());
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, SessionNonce::generate(), Some(&fixture.role), Some(&clock), 0), Err(Cause::ScopeChanged));
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, None, Some(&clock), 0), Err(Cause::ScopeChanged));
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), None, 0), Err(Cause::ScopeChanged));
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&clock), 1), Err(Cause::ScopeChanged));
        let next_day = NativeClock { sequence: 3, time: Some(NOW + 86400), at: Instant::now() };
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&next_day), 0), Err(Cause::ScopeChanged));
        constraints.inner.lock().unwrap().deadline = Some(Instant::now());
        assert_eq!(guard.recheck_recorded_current(&fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&clock), 0), Err(Cause::ScopeChanged));
        assert_eq!(guard.wire_assets().unwrap().sequence(), 4);
        assert_eq!(guard.record_wire_assets(5, None), Err(Cause::ScopeChanged));
    }

}

#[cfg(test)]
#[path = "run_scope_tower_reservation04_tests.rs"]
#[rustfmt::skip]
mod tower_reservation04_tests;

#[cfg(test)]
#[path = "equipment_scope.rs"]
#[rustfmt::skip]
mod equipment_observation;

#[path = "dispatch_wire.rs"]
pub(crate) mod dispatch_execute_wire;

#[path = "dispatch_read_scope.rs"]
pub(crate) mod dispatch_actor_read;

#[path = "stonedun_clock_scope.rs"]
pub(crate) mod stonedun_clock;
#[path="arena_clock_scope.rs"]
pub(crate) mod arena_clock;
#[path="bossrealm_clock_scope.rs"]
pub(crate) mod bossrealm_clock;
#[path="endless2_clock_scope.rs"]
pub(crate) mod endless_clock;

impl SendGuard{
    pub(crate) fn with_free_receipt_owner(&self,owner:Arc<crate::receipts::ordinary::OrdinaryWriteOwner>)->Result<Self,Cause>{
        if self.free_receipt.is_some()||self.festivalclaim_scope()?.is_some(){return Err(Cause::ScopeChanged);}owner.require_guard(self).map_err(|_|Cause::ScopeChanged)?;let mut value=self.clone();value.free_receipt=Some(owner);Ok(value)
    }
    pub(crate) fn free_receipt_owner(&self)->Option<Arc<crate::receipts::ordinary::OrdinaryWriteOwner>>{self.free_receipt.clone()}
}

impl SendGuard{pub(crate) fn free_receipt_role(&self)->(u32,&str){(self.scope.rid,&self.scope.server)}}

impl SendGuard {
    // Actor has already captured the single-use wire assets before perform.
    // Validate the same live constraints after a SQL wait without issuing a
    // replacement SendGuard or clearing/replacing the original OnceLock.
    pub(crate) fn recheck_recorded_current(
        &self,
        codec: &Codec,
        nonce: SessionNonce,
        role: Option<&Packet>,
        clock: Option<&NativeClock>,
        epoch: u64,
    ) -> Result<(), Cause> {
        if self.wire_assets.get().is_none()
            || self.checked.deadline.is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(Cause::ScopeChanged);
        }
        self.scope.check(codec, nonce, role, clock, epoch, &self.constraints)?;
        Ok(())
    }
}

#[path="blackshop_clock_scope.rs"]
pub(crate) mod blackshop_clock;
#[path="guildsecret_clock_scope.rs"]
pub(crate) mod guildsecret_clock;

#[path="interstellar_clock_scope.rs"]pub(crate) mod interstellar_clock;

#[path="crossarena_clock.rs"]pub(crate) mod crossarena_clock;
#[path="labyrinth_clock_scope.rs"]pub(crate) mod labyrinth_clock;
#[path="crossladder_clock.rs"]pub(crate) mod crossladder_clock;

#[path="stargod_draw_clock.rs"]pub(crate) mod stargod_draw_clock;
#[path="shop_purchase_clock.rs"]pub(crate) mod shop_purchase_clock;

#[path="home_progression_clock.rs"]pub(crate) mod home_progression_clock;

#[path="guild_modes_clock.rs"]pub(crate) mod guild_modes_clock;
