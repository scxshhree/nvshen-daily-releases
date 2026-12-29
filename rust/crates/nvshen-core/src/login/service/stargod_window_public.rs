//! Child of login::service. Checks actual current Context before and after cloud await.
use super::*;
impl LoginService {
    pub(crate) async fn stargod_window_current(
        &self,
        window: &crate::stargod::access::Window,
    ) -> Result<(), String> {
        if self.closing.load(std::sync::atomic::Ordering::SeqCst) {return Err("星神穿戴正在退出收尾".into());}
        let held = self.context.lock().await;
        if self.closing.load(std::sync::atomic::Ordering::SeqCst) {return Err("星神穿戴正在退出收尾".into());}
        let context = held.as_ref().ok_or("星神穿戴原连接已关闭")?;
        let session = context
            .session
            .as_ref()
            .filter(|s| s.is_connected())
            .ok_or("星神穿戴原连接已关闭")?;
        let role = context.selected.as_ref().ok_or("星神穿戴原角色缺失")?;
        let guard = context
            .account_guard
            .as_ref()
            .ok_or("星神穿戴原保存账号缺失")?;
        guard
            .require_original(&context.account, context.channel.id(), role)
            .map_err(|e| e.to_string())?;
        guard.recheck().map_err(|e| e.to_string())?;
        context
            ._account_lease
            .dispatch_account_witness(&context.account, context.channel)?
            .recheck()?;
        context
            .role_lease
            .as_ref()
            .ok_or("星神穿戴原角色锁缺失")?
            .dispatch_role_witness(role.rid, &role.server_id)?
            .recheck()?;
        window
            .current_for(
                &crate::stargod::domain::Identity(role.rid, role.server_id.clone()),
                session.scope_nonce(),
            )
            .map_err(|e| e.to_string())
    }
}
