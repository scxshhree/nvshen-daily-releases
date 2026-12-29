//! Maintenance uses the held login context, never the manual task entry.
use super::*;
use crate::economic_callers::dispatch_plan::read_admission::PreparedRead;
use std::sync::Arc;

impl LoginService {
    pub(crate) async fn recover_maintenance_read(
        &self,
        generation: u64,
        original: crate::tasks::ExecutionAdmission,
        prepared: PreparedRead,
    ) -> Result<crate::care::runtime_store::recovery::ReadResult, String> {
        prepared.recheck()?;
        let operation = self.begin()?;
        let result = async {
            let mut held = self.context.lock().await;
            let context = held
                .as_mut()
                .filter(|context| context.generation == generation)
                .ok_or("核查连接已变化")?;
            let role = context.selected.as_ref().ok_or("核查角色缺失")?;
            let session = context
                .session
                .as_ref()
                .filter(|session| session.is_connected())
                .ok_or("核查连接不可用")?;
            prepared.recheck_for(&original, &context.account, context.channel.id(), role)?;
            let preflight = prepared.clone();
            tokio::task::spawn_blocking(move || preflight.public_preflight())
                .await
                .map_err(|_| "末态只读预检未完成")??;
            self.active(&operation)?;
            super::super::legacy_process::ensure_absent()?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|error| error.to_string())?;
            let clock = session
                .observe_clock_for(
                    &operation.cancel,
                    crate::run_scope::NativeClockUse::MutationPreparation,
                )
                .await
                .map_err(|error| error.to_string())?;
            let now = clock
                .server_time(session)
                .map_err(|error| error.to_string())?;
            let scope = crate::run_scope::RunScope::from_native(session, role, now, &clock)?;
            let admission =
                self.bind_dispatch_read_in_context(context, &operation, &prepared, &scope, &clock)?;
            let saved = admission.selected_plan(None)?;
            let admission = tokio::task::spawn_blocking(move || admission.hold_legacy(&saved))
                .await
                .map_err(|_| "末态只读旧记录核验未完成")??;
            let check = admission
                .read_check()
                .cloned()
                .ok_or("缺少原末态只读核查")?;
            let rules = Arc::new(crate::dispatch_plan::rules::Rules::from_pinned(
                include_bytes!("../../../../../bot/dispatch_cfg.json"),
            )?);
            self.active(&operation)?;
            let snapshot =
                Box::pin(session.read_dispatch_monitor(admission, rules, &operation.cancel))
                    .await
                    .map_err(|error| error.to_string())?;
            self.active(&operation)?;
            check.apply_monitor(&snapshot, session)
        }
        .await;
        self.finish(&operation);
        result
    }
    pub(crate) async fn run_maintenance_dispatch(
        &self,
        generation: u64,
        original: crate::tasks::ExecutionAdmission,
        prepared: PreparedRead,
    ) -> Result<DispatchRun, String> {
        prepared.recheck()?;
        if prepared.entry() != crate::dispatch_plan::Entry::Maintenance
            || prepared.retained_plan().caretaker_owner().is_none()
        {
            return Err("维护任务缺少原托管预约".into());
        }
        let operation = self.begin()?;
        let result = async {
            let mut held = self.context.lock().await;
            let context = held
                .as_mut()
                .filter(|context| context.generation == generation)
                .ok_or("托管连接已变化，未执行维护")?;
            let role = context.selected.as_ref().ok_or("托管角色未确认")?;
            if context.role_lease.is_none()
                || !context.session.as_ref().is_some_and(Session::is_connected)
            {
                return Err("托管连接不可用，未自动切换账号".into());
            }
            prepared.recheck_for(&original, &context.account, context.channel.id(), role)?;
            let preflight = prepared.clone();
            tokio::task::spawn_blocking(move || preflight.public_preflight())
                .await
                .map_err(|_| "维护执行前核查未结束")??;
            self.active(&operation)?;
            super::super::legacy_process::ensure_absent()?;
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, chrono::Utc::now().timestamp())
                .map_err(|error| error.to_string())?;
            self.active(&operation)?;
            self.phase("runningTask");
            Ok(Box::pin(self.run_dispatch_prepared_in_context(
                context,
                &operation,
                &original,
                crate::dispatch_plan::Entry::Maintenance,
                Some(Box::new(prepared)),
            ))
            .await)
        }
        .await;
        self.finish(&operation);
        result
    }
}
