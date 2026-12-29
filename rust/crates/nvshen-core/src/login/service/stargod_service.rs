//! Intended path login/service/stargod_service.rs. Called by a typed command owner.
use super::*;
use crate::{
    codec::Codec,
    run_scope::{NativeClockUse, RunScope},
    settings::stargod_paths::RuleSource,
    stargod::{
        self,
        access::{Grant, Window},
        admission::{Admission, Original},
        domain::{Identity, Plan, Selection},
        native::Port,
        receipts::Store,
        runtime::{Native316, Runner},
    },
};
use std::path::Path;
use std::sync::Arc;

pub(crate) enum StargodAction {
    Catalog,
    Receipts,
    Preview(Selection),
    Apply(Plan),
    Restore(String),
}
pub(crate) enum StargodOutput {
    Catalog(crate::stargod::domain::Snapshot, Vec<(String, crate::stargod::receipts::Receipt)>),
    Receipts(Vec<(String, crate::stargod::receipts::Receipt)>),
    Preview(Plan),
    Applied(String),
    Restored,
}
struct Finish<'a> {
    service: &'a LoginService,
    operation: &'a Operation,
}
impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.service.finish(self.operation);
    }
}
impl LoginService {
    pub(crate) async fn open_stargod_window(&self) -> Result<Window, String> {
        let held = self.context.lock().await;
        let context = held.as_ref().ok_or("星神穿戴需要当前连接")?;
        let session = context
            .session
            .as_ref()
            .filter(|v| v.is_connected())
            .ok_or("星神穿戴连接已关闭")?;
        let role = context.selected.as_ref().ok_or("星神穿戴需要当前角色")?;
        let guard = context
            .account_guard
            .as_ref()
            .ok_or("星神穿戴需要原始保存账号")?;
        guard
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        Window::begin(
            Identity(role.rid, role.server_id.clone()),
            session.scope_nonce(),
        )
        .map_err(|e| e.to_string())
    }
    fn bind_stargod_original(
        &self,
        context: &Context,
        operation: &Operation,
        grant: Grant,
        settings_source: crate::settings::account_source::Custody,
        rule_source: &RuleSource,
    ) -> Result<Admission, String> {
        self.active(operation)?;
        let session = context.session.as_ref().ok_or("星神穿戴原连接缺失")?;
        let role = context.selected.as_ref().ok_or("星神穿戴原角色缺失")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("星神穿戴需要原始保存账号")?;
        let role_lease = context.role_lease.as_ref().ok_or("星神穿戴原角色锁缺失")?;
        let original = Original {
            account: account.clone(),
            settings_source,
            account_source: account
                .recruit_source_custody(&context.account, context.channel.id(), role)
                .map_err(|e| e.to_string())?,
            rule_source: rule_source.clone(),
            account_name: context.account.to_string(),
            channel: context.channel.id().into(),
            role: role.clone(),
            nonce: session.scope_nonce(),
            account_lease: context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease: role_lease.dispatch_role_witness(role.rid, &role.server_id)?,
            generation: Arc::downgrade(&self.generation),
            operation_generation: operation.generation,
            // Existing flag is the original Operation lifetime, set false by finish().
            operation_live: Arc::downgrade(&operation.dispatch_read_live),
            observer: session.observer(),
            cancel: operation.cancel.clone(),
        };
        Admission::capture(original, grant).map_err(|e| e.to_string())
    }
    // Paths come from the application-owned legacy-source/data resolution, never JS arguments.
    pub(crate) async fn run_stargod_equipment(
        &self,
        grant: Grant,
        settings_source: crate::settings::account_source::Custody,
        rule_source: &RuleSource,
        receipt_root: &Path,
        action: StargodAction,
    ) -> Result<StargodOutput, String> {
        let operation = self.begin()?;
        let _finish = Finish {
            service: self,
            operation: &operation,
        };
        let held = self.context.lock().await;
        let context = held.as_ref().ok_or("星神穿戴原连接缺失")?;
        self.active(&operation)?;
        super::super::legacy_process::ensure_absent()?;
        self.check_policy(&operation).await?;
        let role = context.selected.as_ref().ok_or("星神穿戴原角色缺失")?;
        self.license
            .lock()
            .await
            .check(&context.account, role, chrono::Utc::now().timestamp())
            .map_err(|e| e.to_string())?;
        let session = context.session.as_ref().ok_or("星神穿戴原连接缺失")?;
        let admission = self.bind_stargod_original(context, &operation, grant, settings_source, rule_source)?;
        let clock = session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|e| e.to_string())?;
        let now = clock
            .server_time_for(session, NativeClockUse::MutationPreparation)
            .map_err(|e| e.to_string())?;
        let scope = RunScope::from_native(session, role, now, &clock)?;
        let port = Port::from_original(
            session,
            Codec::bundled().map_err(|_| "星神协议缺失")?,
            admission,
            scope,
            operation.cancel.clone(),
        )
        .map_err(|e| e.to_string())?;
        let store =
            Store::acquire(receipt_root, port.identity().clone()).map_err(|e| e.to_string())?;
        let mut runner = Runner {
            port,
            store,
            rules: stargod::domain::Rules::bundled().map_err(|e| e.to_string())?,
        };
        match action {
            StargodAction::Catalog => {
                match runner.port.snapshot().await {
                    Ok(snapshot) => runner.store.all().map(|receipts| StargodOutput::Catalog(snapshot, receipts)),
                    Err(error) => Err(error),
                }
            }
            StargodAction::Receipts => runner.store.all().map(StargodOutput::Receipts),
            StargodAction::Preview(selection) => {
                runner.preview(&selection).await.map(StargodOutput::Preview)
            }
            StargodAction::Apply(plan) => runner.execute(&plan).await.map(StargodOutput::Applied),
            StargodAction::Restore(name) => runner
                .restore(&name)
                .await
                .map(|()| StargodOutput::Restored),
        }
        .map_err(|e| e.to_string())
    }
}
