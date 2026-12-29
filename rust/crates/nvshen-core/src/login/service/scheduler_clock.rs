//! A scheduler observation has no Session or business-send authority.
use super::*;
use crate::economic_callers::dispatch_plan::read_admission::PreparedRead;
use std::time::Duration;
use tokio::time::Instant;

const MAX_FRESH_AGE: Duration = crate::run_scope::live_window(9, 45);

#[derive(Clone, Debug)]
pub(crate) struct SchedulerTime {
    server_seconds: i64,
    sampled_at: Instant,
}

impl SchedulerTime {
    pub(crate) fn fresh_seconds(&self) -> Result<i64, String> {
        let now = Instant::now();
        let age = now
            .checked_duration_since(self.sampled_at)
            .ok_or("托管原生时间样本来自未来")?;
        if age >= MAX_FRESH_AGE {
            return Err("托管原生时间样本已过期".into());
        }
        self.seconds_at(now)
    }

    // Wake estimates never replace a new admitted native observation.
    pub(crate) fn estimated_seconds(&self) -> Result<i64, String> {
        self.seconds_at(Instant::now())
    }

    pub(crate) fn sampled_at(&self) -> Instant {
        self.sampled_at
    }

    fn seconds_at(&self, now: Instant) -> Result<i64, String> {
        let elapsed: i64 = now
            .checked_duration_since(self.sampled_at)
            .ok_or("托管原生时间样本来自未来")?
            .as_secs()
            .try_into()
            .map_err(|_| "托管原生时间间隔无效")?;
        let seconds = self
            .server_seconds
            .checked_add(elapsed)
            .ok_or("托管原生时间已越界")?;
        crate::spending::server_day(seconds).map_err(|error| error.to_string())?;
        Ok(seconds)
    }

    #[cfg(test)]
    pub(crate) fn for_test(server_seconds: i64, sampled_at: Instant) -> Self {
        Self {
            server_seconds,
            sampled_at,
        }
    }
}

impl LoginService {
    fn check_scheduler_context(
        &self,
        generation: u64,
        context: &Context,
        operation: &Operation,
        original: &crate::tasks::ExecutionAdmission,
        prepared: &PreparedRead,
    ) -> Result<(), String> {
        self.active(operation)?;
        if context.generation != generation {
            return Err("托管校时连接已变化".into());
        }
        if prepared.entry() != crate::dispatch_plan::Entry::Maintenance
            || prepared.retained_plan().caretaker_owner().is_some()
            || prepared.read_check().is_some()
        {
            return Err("托管校时只能使用未预约的原维护选择".into());
        }
        prepared.check_new_work()?;
        let role = context.selected.as_ref().ok_or("托管校时角色未确认")?;
        prepared.recheck_for(original, &context.account, context.channel.id(), role)?;
        match (prepared.account_guard(), context.account_guard.as_ref()) {
            (Some(original), Some(held)) if original.same(held) => {}
            (None, None) => {}
            _ => return Err("托管校时没有保留原账号库选择".into()),
        }
        check_account_source(context.account_guard.as_ref())?;
        if let Some(guard) = &context.account_guard {
            guard
                .require_original(&context.account, context.channel.id(), role)
                .map_err(|error| error.to_string())?;
        }
        context
            ._account_lease
            .dispatch_account_witness(&context.account, context.channel)?
            .recheck()?;
        context
            .role_lease
            .as_ref()
            .ok_or("托管校时未持有原角色会话")?
            .dispatch_role_witness(role.rid, &role.server_id)?
            .recheck()?;
        if !context.session.as_ref().is_some_and(Session::is_connected) {
            return Err("托管校时连接不可用".into());
        }
        self.active(operation)
    }

    async fn scheduler_policy(
        &self,
        generation: u64,
        context: &Context,
        operation: &Operation,
        original: &crate::tasks::ExecutionAdmission,
        prepared: &PreparedRead,
    ) -> Result<(), String> {
        let check =
            || self.check_scheduler_context(generation, context, operation, original, prepared);
        check()?;
        let client = self.client.for_account(context.account_guard.clone());
        self.phase("checkingPolicy");
        let policy = version::fetch(&client, &operation.cancel).await;
        check()?;
        let policy = policy?;
        let mut previous = self.version.lock().await;
        check()?;
        if let Some(previous) = &*previous {
            policy
                .accept_after(previous)
                .map_err(|error| error.to_string())?;
        }
        let required = policy.requires_update(crate::updater::build_sequence()?);
        *previous = Some(policy);
        drop(previous);
        if required {
            return Err("当前版本必须更新，未启动托管校时".into());
        }
        let mut license = self.license.lock().await;
        check()?;
        let refreshed = license.refresh(&client, &operation.cancel).await;
        check()?;
        refreshed.map_err(|error| error.to_string())?;
        let role = context.selected.as_ref().ok_or("托管校时角色未确认")?;
        license
            .check(&context.account, role, chrono::Utc::now().timestamp())
            .map_err(|error| error.to_string())?;
        check()
    }

    pub(crate) async fn scheduler_time(
        &self,
        generation: u64,
        original: crate::tasks::ExecutionAdmission,
        prepared: PreparedRead,
    ) -> Result<SchedulerTime, String> {
        prepared.check_new_work()?;
        if prepared.entry() != crate::dispatch_plan::Entry::Maintenance
            || prepared.retained_plan().caretaker_owner().is_some()
            || prepared.read_check().is_some()
        {
            return Err("托管校时只能使用未预约的原维护选择".into());
        }
        let operation = self.begin()?;
        let result = async {
            let held = self.context.lock().await;
            self.active(&operation)?;
            let context = held
                .as_ref()
                .filter(|context| context.generation == generation)
                .ok_or("托管校时连接已变化")?;
            let check = || {
                self.check_scheduler_context(generation, context, &operation, &original, &prepared)
            };
            check()?;
            let preflight = prepared.clone();
            let checked = tokio::task::spawn_blocking(move || preflight.public_preflight())
                .await
                .map_err(|_| "托管校时前核查未完成");
            check()?;
            checked??;
            super::super::legacy_process::ensure_absent()?;
            self.scheduler_policy(generation, context, &operation, &original, &prepared)
                .await?;
            check()?;
            let session = context.session.as_ref().ok_or("托管校时连接不可用")?;
            self.phase("observingSchedulerTime");
            let clock = session
                .observe_clock_for(
                    &operation.cancel,
                    crate::run_scope::NativeClockUse::MutationPreparation,
                )
                .await;
            check()?;
            let clock = clock.map_err(|error| error.to_string())?;
            self.phase("checkingSchedulerTimeLicense");
            let license = self.license.lock().await;
            check()?;
            let role = context.selected.as_ref().ok_or("托管校时角色未确认")?;
            license
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|error| error.to_string())?;
            drop(license);
            let now = clock
                .server_time_for(
                    session,
                    crate::run_scope::NativeClockUse::MutationPreparation,
                )
                .map_err(|error| error.to_string())?;
            crate::run_scope::RunScope::from_native(session, role, now, &clock)?;
            let (server_seconds, sampled_at) = clock
                .scheduler_sample(session)
                .map_err(|error| error.to_string())?;
            let sample = SchedulerTime {
                server_seconds,
                sampled_at,
            };
            check()?;
            sample.fresh_seconds()?;
            Ok(sample)
        }
        .await;
        self.finish(&operation);
        result
    }
}

#[cfg(all(test, windows))]
#[path = "scheduler_clock_tests.rs"]
mod tests;
