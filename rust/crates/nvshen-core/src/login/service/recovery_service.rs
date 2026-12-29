use super::*;

impl LoginService {
    pub async fn set_auto_reconnect(&self, enabled: bool) {
        self.auto_reconnect.store(enabled, Ordering::SeqCst);
        if !enabled {
            if let Ok(operation) = self.operation.lock() {
                if let Some(operation) = operation.as_ref().filter(|op| op.automatic) {
                    operation.cancel.cancel();
                }
            }
        } else if let Ok(mut context) = self.context.try_lock() {
            if let Some(context) = context.as_mut() {
                context.recovery.reset();
            }
        }
    }

    pub async fn recovery_tick(&self) {
        if !self.auto_reconnect.load(Ordering::SeqCst) || self.recovery_held.load(Ordering::SeqCst)
        {
            return;
        }
        if self.operation.lock().map_or(true, |op| op.is_some()) {
            return;
        }
        let eligible = {
            let Ok(mut context) = self.context.try_lock() else {
                return;
            };
            let Some(context) = context.as_mut().filter(|c| c.selected.is_some()) else {
                return;
            };
            context.recovery.eligible(
                std::time::Instant::now(),
                context.session.as_ref().is_some_and(Session::is_connected),
            )
        };
        if eligible {
            let _ = self.reconnect(false).await;
        }
    }

    pub async fn reconnect(&self, manual: bool) -> Result<Snapshot, String> {
        let operation = self.begin_kind(!manual)?;
        let result: Result<(), String> = async {
            let mut context = self.context.lock().await;
            let context = context.as_mut().ok_or("没有可重连的角色")?;
            self.reconnect_context(context,&operation,manual).await
        }
        .await;
        self.finish(&operation);
        result?;
        Ok(self.snapshot().await)
    }

    pub(super) async fn reconnect_context(
        &self,context:&mut Context,operation:&Operation,manual:bool,
    )->Result<(),String>{
        let original = context.selected.clone().ok_or("尚未进入角色，不能重连")?;
        check_account_source(context.account_guard.as_ref())?;
        if let Some(guard) = &context.account_guard {
            guard
                .require_original(&context.account, context.channel.id(), &original)
                .map_err(|e| e.to_string())?;
        }
        if context.role_lease.is_none() {
            return Err("原角色占用身份未确认，未重连".into());
        }
        if !manual
            && (!self.auto_reconnect.load(Ordering::SeqCst)
                || self.recovery_held.load(Ordering::SeqCst)
                || !context.recovery.eligible(
                    std::time::Instant::now(),
                    context.session.as_ref().is_some_and(Session::is_connected),
                ))
        {
            return Ok(());
        }
        context.recovery.begin(manual);
        if manual {
            self.recovery_held.store(false, Ordering::SeqCst);
        }
        self.phase("reconnecting");
        context.assets = None;
        context.activities = None;
        context.activity_details.clear();
        if let Some(session) = context.session.take() {
            session.close().await;
        }
        let result: Result<(), String> = async {
            crate::login::legacy_process::ensure_absent()?;
            self.check_policy_for(operation, context.account_guard.as_ref())
                .await?;
            check_account_source(context.account_guard.as_ref())?;
            let client = self.client.for_account(context.account_guard.clone());
            self.phase("reconnecting");
            let credentials = client
                .authenticate(
                    &context.account,
                    &context.password,
                    context.channel,
                    &operation.cancel,
                )
                .await
                .map_err(|e| e.to_string())?;
            check_account_source(context.account_guard.as_ref())?;
            let directory = client
                .prepare_directory(
                    &credentials,
                    context.channel,
                    Some(&original.server_id),
                    &operation.cancel,
                )
                .await
                .map_err(|e| e.to_string())?;
            check_account_source(context.account_guard.as_ref())?;
            let discovery = gateway::discover_for_account(
                &credentials,
                &context.account,
                context.channel,
                &directory,
                &[],
                Some(&original.server_id),
                &operation.cancel,
                context.account_guard.as_ref(),
            )
            .await
            .map_err(|e| e.to_string())?;
            check_account_source(context.account_guard.as_ref())?;
            if !discovery.contains(&original) {
                return Err("重连未返回原角色身份与名字，未进入其他角色".into());
            }
            self.license
                .lock()
                .await
                .check(&context.account, &original, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            check_account_source(context.account_guard.as_ref())?;
            let (session, assets) = gateway::connect_role_for_account(
                &credentials,
                &context.account,
                context.channel,
                &directory,
                &discovery,
                &original,
                &operation.cancel,
                context.account_guard.as_ref(),
            )
            .await
            .map_err(|e| e.to_string())?;
            check_account_source(context.account_guard.as_ref())?;
            self.active(operation)?;
            context.credentials = credentials;
            context.directory = directory;
            context.discovery = discovery;
            context.session = Some(session);
            context.assets = Some(assets);
            context.generation = operation.generation;
            context.recovery.succeeded(std::time::Instant::now());
            Ok(())
        }
        .await;
        if let Err(error) = &result {
            context
                .recovery
                .failed(std::time::Instant::now(), error.clone());
            if operation.cancel.is_cancelled() {
                context.recovery.pause("重连已取消，可手动重试".into());
            }
        }
        result
    }

    pub fn hold_recovery(&self) {
        self.recovery_held.store(true, Ordering::SeqCst);
        if let Ok(operation) = self.operation.lock() {
            if let Some(operation) = operation.as_ref().filter(|op| op.automatic) {
                operation.cancel.cancel();
            }
        }
    }
}
