//! Only the original license/update HTTP transport is scripted; game I/O is TCP.
use super::*;
use serde_json::json;
use crate::login::auth::{scripted,AuthClient};
pub(crate) fn install(service:&mut LoginService)->scripted::Transport {
    install_roles315(service,json!([[7,"ns_300"]]))
}
pub(crate) fn install_roles315(service:&mut LoginService,roles:Value)->scripted::Transport {
    let mut license=reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();
    license.query_pairs_mut().extend_pairs([
        ("u",""),("id","DT0pmaG1pUVJqcmNy"),("normal","1"),("outformat","1"),
        ("noEscape","1"),("commandsFormat","1"),("doc_chunk_version","3"),
        ("preview_token",""),("doc_chunk_flag","1"),("callback","cb"),("xsrf",""),
    ]);
    let http=scripted::Transport::new(vec![
        scripted::Response {url:"https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json".into(),
            status:200,body:include_str!("../../../../../data/published-update-policy.json").into()},
        scripted::Response {url:license.to_string(),status:200,body:json!({"enabled":true,
            "allow":roles,"deny":[],"expire":"","unknown_policy":"reject","deny_policy":"reject"}).to_string()},
    ]);
    service.client=AuthClient::with_scripted(http.clone()).unwrap();http
}
impl LoginService {
    // Opt-in timer fixture handshake: a real typed read on the same held
    // Session. No clock object, native timestamp or admission is patched.
    pub(crate) async fn recruit_timer_native_clock315(&self,cancel:&tokio_util::sync::CancellationToken)->Result<(),String> {
        let operation=self.begin()?;
        let result=async {
            self.active(&operation)?;
            if cancel.is_cancelled() {return Err("Timer fixture stopped before native clock".into());}
            let held=self.context.lock().await;let context=held.as_ref().ok_or("Original timer Context missing")?;
            let role=context.selected.as_ref().ok_or("Original timer role missing")?;
            let guard=context.account_guard.as_ref().ok_or("Original timer account selection missing")?;
            guard.require_original(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;
            guard.recheck().map_err(|error|error.to_string())?;
            context._account_lease.dispatch_account_witness(&context.account,context.channel)?.recheck()?;
            context.role_lease.as_ref().ok_or("Original timer role lease missing")?
                .dispatch_role_witness(role.rid,&role.server_id)?.recheck()?;
            let session=context.session.as_ref().ok_or("Original timer Session missing")?;
            let packet=session.request(crate::codec::Codec::bundled().map_err(|error|error.to_string())?,
                crate::transport::RequestSpec {command:1199,expected:1199,effect:crate::transport::Effect::ReadOnly,
                    timeout:std::time::Duration::from_secs(6)},&json!({}),cancel).await.map_err(|error|error.to_string())?;
            if packet.command!=1199||!packet.tail.is_empty() {return Err("Original timer clock result incomplete".into());}
            self.active(&operation)?;guard.recheck().map_err(|error|error.to_string())?;
            if cancel.is_cancelled() {return Err("Timer fixture stopped after native clock".into());}
            Ok(())
        }.await;
        self.finish(&operation);result
    }
    pub(crate) async fn arena315_fixture_account(&self,account:&str,password:&str)->Result<(),String> {
        let lease=crate::login::lease::Lease::account(&self.lease_root,account,crate::login::Channel::Gjx)?;
        let mut held=self.context.lock().await;let context=held.as_mut().ok_or("Original local arena context missing")?;
        context.account=zeroize::Zeroizing::new(account.into());context.password=zeroize::Zeroizing::new(password.into());
        context._account_lease=lease;context.account_guard=None;Ok(())
    }
    // Retain the same BatchSelection while its exact guard enters the real Context.
    // Scheduler preparation and the later reservation both keep that owner.
    pub(crate) async fn recruit180_connected_guard_fixture(&self,guard:crate::accounts::AccountGuard)->Result<Snapshot,String>{
        guard.recheck().map_err(|error|error.to_string())?;
        {
            let mut held=self.context.lock().await;
            let context=held.as_mut().ok_or("Missing original fixture context")?;
            let role=context.selected.as_ref().ok_or("Missing original fixture role")?;
            if let Some(previous)=&context.account_guard{previous.recheck().map_err(|error|error.to_string())?;previous.require_original(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;}
            guard.require_original(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;
            context.account_guard=Some(guard);
        }
        Ok(self.snapshot().await)
    }
    pub(crate) async fn recruit180_connected_selected_fixture(&self,selected:crate::accounts::SelectedLogin)
        ->Result<Snapshot,String> {
        selected.recheck().map_err(|error|error.to_string())?;
        let (account,guard)=selected.into_parts();
        {
            let mut held=self.context.lock().await;
            let context=held.as_mut().ok_or("Missing original fixture context")?;
            let role=context.selected.as_ref().ok_or("Missing original fixture role")?;
            if account.account.as_str()!=context.account.as_str() || account.channel!=context.channel
                || account.binding.as_ref().is_none_or(|binding|binding.rid!=role.rid
                    ||binding.server_id!=role.server_id||binding.name!=role.name) {
                return Err("Connected loopback selection differs from original role".into());
            }
            let guard=guard.ok_or("Original batch selection guard missing")?;
            guard.require_original(&context.account,context.channel.id(),role).map_err(|error|error.to_string())?;
            context.account_guard=Some(guard);
        }
        Ok(self.snapshot().await)
    }
}
