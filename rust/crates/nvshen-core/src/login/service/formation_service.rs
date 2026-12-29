//! Public formation path reserves the existing foreground Operation and Context.
use super::*;
use crate::formation::{
    self,
    admission::{Admission, Original},
    native::Port,
    Applied, Apply, Editor, HallowRefresh, Input, State,
};
enum Action {
    Query,
    Hallows,
    Preview(Apply),
    Apply(Apply),
}
enum Output {
    Editor(Editor),
    Hallows(HallowRefresh),
    Preview(State),
    Applied(Applied),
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
    pub async fn query_formation(
        &self,
        settings: crate::settings::Store,
        input: Input,
    ) -> Result<Editor, String> {
        match Box::pin(self.formation_run(settings, input, Action::Query)).await? {
            Output::Editor(v) => Ok(v),
            _ => Err(formation::bad()),
        }
    }
    pub async fn query_formation_hallows(
        &self,
        settings: crate::settings::Store,
        input: Input,
    ) -> Result<HallowRefresh, String> {
        if !input.mode.editable() {
            return Err("当前玩法不使用星舰编辑器".into());
        }
        match Box::pin(self.formation_run(settings, input, Action::Hallows)).await? {
            Output::Hallows(value) => Ok(value),
            _ => Err(formation::bad()),
        }
    }
    pub async fn preview_formation(
        &self,
        settings: crate::settings::Store,
        request: Apply,
    ) -> Result<State, String> {
        match Box::pin(self.formation_run(
            settings,
            request.input.clone(),
            Action::Preview(request),
        ))
        .await?
        {
            Output::Preview(v) => Ok(v),
            _ => Err(formation::bad()),
        }
    }
    pub async fn apply_formation(
        &self,
        settings: crate::settings::Store,
        request: Apply,
    ) -> Result<Applied, String> {
        match Box::pin(self.formation_run(settings, request.input.clone(), Action::Apply(request)))
            .await?
        {
            Output::Applied(v) => Ok(v),
            _ => Err(formation::bad()),
        }
    }
    async fn formation_run(
        &self,
        settings: crate::settings::Store,
        input: Input,
        action: Action,
    ) -> Result<Output, String> {
        let operation = self.begin_page()?;
        let _finish = Finish {
            service: self,
            operation: &operation,
        };
        self.active(&operation)?;
        let held = self.context.lock().await;
        let context = held
            .as_ref()
            .filter(|c| c.generation == input.generation)
            .ok_or("布阵连接已变化，请重新查询")?;
        let role = context
            .selected
            .as_ref()
            .filter(|r| r.rid == input.rid && r.server_id == input.server_id)
            .ok_or("布阵当前角色身份不符")?;
        let session = context
            .session
            .as_ref()
            .filter(|s| s.is_connected())
            .ok_or("布阵原连接已关闭")?;
        let account = context
            .account_guard
            .as_ref()
            .ok_or("布阵需要原始已保存账号")?;
        account
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        account.recheck().map_err(|e| e.to_string())?;
        self.check_policy(&operation).await?;
        self.license
            .lock()
            .await
            .check(&context.account, role, chrono::Utc::now().timestamp())
            .map_err(|e| e.to_string())?;
        self.active(&operation)?;
        let mutation = matches!(&action, Action::Apply(_));
        let original = settings.formation_original(input.revision.as_deref(), mutation)?;
        let admission = Admission::capture(Original {
            account: account.clone(),
            account_source: account
                .recruit_source_custody(&context.account, context.channel.id(), role)
                .map_err(|e| e.to_string())?,
            settings: original,
            name: context.account.to_string(),
            channel: context.channel.id().into(),
            role: role.clone(),
            nonce: session.scope_nonce(),
            account_lease: context
                ._account_lease
                .dispatch_account_witness(&context.account, context.channel)?,
            role_lease: context
                .role_lease
                .as_ref()
                .ok_or("布阵原角色锁缺失")?
                .dispatch_role_witness(role.rid, &role.server_id)?,
            generation: std::sync::Arc::downgrade(&self.generation),
            operation: operation.generation,
            live: std::sync::Arc::downgrade(&operation.dispatch_read_live),
            observer: session.observer(),
            cancel: operation.cancel.clone(),
        })?;
        let port = Port::new(session, admission, operation.cancel.clone())?;
        self.phase("loadingFormation");
        let output = match action {
            Action::Query => Output::Editor(port.editor(&input).await?),
            Action::Hallows => Output::Hallows(HallowRefresh {
                hallows: port.hallows().await?,
                input,
            }),
            Action::Preview(request) => Output::Preview(port.preview(&request).await?),
            Action::Apply(request) => Output::Applied(port.apply(&request).await?),
        };
        self.active(&operation)?;
        Ok(output)
    }
}
