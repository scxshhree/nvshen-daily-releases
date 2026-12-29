//! Local coordinator tests still execute the original native service methods.
use super::*;
use crate::login::{
    auth::origin_staged::{self, Stage},
    directory::{Directory, IdentityMode},
    gateway::Discovery,
    lease::Lease,
    recovery::Recovery,
};
use reqwest::Method;
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf};

impl LoginService {
    pub(crate) fn caretaker32_fixture_service(
        lease_root: PathBuf,
        role: &Role,
    ) -> (Self, origin_staged::Transport) {
        let http = origin_staged::Transport::new(vec![
            Stage {
                method: Method::GET,
                url: "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json".into(),
                status: 200,
                body: include_str!("../../../../../data/published-update-policy.json").into(),
                pause: None,
            },
            Stage {
                method: Method::GET,
                url: "https://docs.qq.com/dop-api/opendoc".into(),
                status: 200,
                body: json!({
                    "enabled":true,"allow":[[role.rid,role.server_id]],"deny":[],
                    "expire":"","unknown_policy":"reject","deny_policy":"reject"
                }).to_string(),
                pause: None,
            },
        ]);
        let mut service = Self::with_lease_root(lease_root).unwrap();
        service.client = AuthClient::with_origin_staged(http.clone()).unwrap();
        service.auto_reconnect.store(false, Ordering::SeqCst);
        (service, http)
    }

    pub(crate) async fn caretaker32_preconnected_fixture(
        session: Session,
        lease_root: PathBuf,
        expected: &Role,
    ) -> (Self, origin_staged::Transport) {
        let (service, http) = Self::caretaker32_fixture_service(lease_root.clone(), expected);
        assert!(session.is_connected());
        let account_lease = Lease::account(&lease_root, "account", Channel::Gjx).unwrap();
        let role_lease = Lease::role(&lease_root, expected.rid, &expected.server_id).unwrap();
        service.generation.store(7, Ordering::SeqCst);
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "caretaker32-private-code".into(),
                "caretaker32-private-token".into(),
                false,
            )
            .unwrap(),
            account: Zeroizing::new("account".into()),
            password: Zeroizing::new("caretaker32-selected-password".into()),
            channel: Channel::Gjx,
            account_guard: None,
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: Zeroizing::new("caretaker32-private-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(expected.clone()),
            session: Some(session),
            selected: Some(expected.clone()),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account_lease,
            role_lease: Some(role_lease),
            recovery: Recovery::default(),
        });
        (service, http)
    }

    pub(crate) async fn caretaker32_connect_fixture(
        &self,
        selected: crate::accounts::SelectedLogin,
    ) -> Result<Snapshot, String> {
        selected.recheck().map_err(|error| error.to_string())?;
        let (login, account_guard) = selected.into_parts();
        let account_guard =
            account_guard.ok_or("Coordinator fixture requires a real selected owner")?;
        let binding = login
            .binding
            .as_ref()
            .ok_or("Coordinator fixture role is unbound")?;
        let mut held = self.context.lock().await;
        account_guard.recheck().map_err(|error| error.to_string())?;
        if self
            .operation
            .lock()
            .map_err(|_| "Fixture operation unavailable")?
            .is_some()
        {
            return Err("Coordinator fixture cannot replace an operation".into());
        }
        let context = held
            .as_mut()
            .ok_or("Coordinator fixture Context is absent")?;
        let expected = context
            .selected
            .as_ref()
            .ok_or("Coordinator fixture role is absent")?;
        if context.account_guard.is_some()
            || context.account.as_str() != login.account.as_str()
            || context.password.as_str() != login.password.as_str()
            || context.channel != login.channel
            || binding.rid != expected.rid
            || binding.server_id != expected.server_id
            || binding.name != expected.name
            || self.closing.load(Ordering::SeqCst)
            || !context.session.as_ref().is_some_and(Session::is_connected)
        {
            return Err(
                "Coordinator fixture cannot adopt a foreign or repeated login owner".into(),
            );
        }
        account_guard
            .require_original(&login.account, login.channel.id(), expected)
            .map_err(|error| error.to_string())?;
        context
            ._account_lease
            .dispatch_account_witness(&login.account, login.channel)?
            .recheck()?;
        context
            .role_lease
            .as_ref()
            .ok_or("Coordinator fixture role lease is absent")?
            .dispatch_role_witness(expected.rid, &expected.server_id)?
            .recheck()?;
        account_guard.recheck().map_err(|error| error.to_string())?;
        context.account = login.account;
        context.password = login.password;
        context.account_guard = Some(account_guard);
        drop(held);
        Ok(self.snapshot().await)
    }
}
