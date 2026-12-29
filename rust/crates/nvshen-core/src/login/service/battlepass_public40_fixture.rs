use super::super::{
    super::{
        auth::{scripted, AuthClient},
        directory::{Directory, IdentityMode},
        gateway::{Discovery, Role},
        lease::Lease,
        recovery::Recovery,
        Channel, Credentials,
    },
    Context, LoginService,
};
use crate::{
    accounts::AccountGuard,
    tasks::{Batch, ExecutionAdmission},
    transport::Session,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};
use zeroize::Zeroizing;

impl LoginService {
    async fn battlepass_fixture_service(
        session: Session,
        destination: &Path,
        account_name: &str,
        account_guard: Option<AccountGuard>,
    ) -> (Self, scripted::Transport, Vec<String>) {
        let policy = "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
        let mut license = reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();
        license.query_pairs_mut().extend_pairs([
            ("u", ""),
            ("id", "DT0pmaG1pUVJqcmNy"),
            ("normal", "1"),
            ("outformat", "1"),
            ("noEscape", "1"),
            ("commandsFormat", "1"),
            ("doc_chunk_version", "3"),
            ("preview_token", ""),
            ("doc_chunk_flag", "1"),
            ("callback", "cb"),
            ("xsrf", ""),
        ]);
        let expected = vec![policy.to_owned(), license.to_string()];
        let http = scripted::Transport::new(vec![
            scripted::Response {
                url: expected[0].clone(),
                status: 200,
                body: include_str!("../../../../../data/published-update-policy.json").into(),
            },
            scripted::Response {
                url: expected[1].clone(),
                status: 200,
                body: json!({"enabled":true,"allow":[[7,"ns_300"]],"deny":[],
                    "expire":"","unknown_policy":"reject","deny_policy":"reject"})
                .to_string(),
            },
        ]);
        let root = destination.join("battlepass-public40-leases");
        let mut service = LoginService::with_lease_root(root.clone()).unwrap();
        service.client = AuthClient::with_scripted(http.clone()).unwrap();
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let account = Lease::account(&root, account_name, Channel::Gjx).unwrap();
        let selected = Lease::role(&root, role.rid, &role.server_id).unwrap();
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: Zeroizing::new(account_name.into()),
            password: Zeroizing::new("fixture-password".into()),
            channel: Channel::Gjx,
            account_guard,
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: Zeroizing::new("fixture-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(role.clone()),
            session: Some(session),
            selected: Some(role),
            assets: Some(json!({"fixture":"stale cached wallet"})),
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });
        (service, http, expected)
    }

    pub(crate) async fn battlepass_public40_fixture(
        session: Session,
        original: ExecutionAdmission,
        destination: &Path,
        account_name: &str,
    ) -> (Batch, Value) {
        let (service, http, expected) =
            Self::battlepass_fixture_service(session, destination, account_name, None).await;
        assert!(service
            .run_tasks(
                vec!["battlepass".into()],
                7,
                7,
                "ns_300".into(),
                original.reward_admission().clone(),
            )
            .await
            .is_err());
        for key in ["battlepass", "fx_guilddonate", "unknown-task"] {
            assert!(service
                .run_admitted_tasks(
                    vec!["battlepass".into(), key.into()],
                    7,
                    7,
                    "ns_300".into(),
                    original.clone(),
                )
                .await
                .is_err());
        }
        for (generation, rid, server) in [(8, 7, "ns_300"), (7, 8, "ns_300"), (7, 7, "ns_301")] {
            assert!(service
                .run_admitted_tasks(
                    vec!["battlepass".into()],
                    generation,
                    rid,
                    server.into(),
                    original.clone(),
                )
                .await
                .is_err());
        }
        assert_eq!(http.completed(), (2, vec![]));
        assert!(service.operation.lock().unwrap().is_none());
        assert!(!destination.join("run-history-v1.sqlite3").exists());
        let batch = service
            .run_admitted_tasks(
                vec!["battlepass".into(), "resources".into()],
                7,
                7,
                "ns_300".into(),
                original,
            )
            .await
            .unwrap();
        assert!(service.operation.lock().unwrap().is_none());
        assert_eq!(http.completed(), (0, expected));
        if batch.stop_reason.is_some() {
            assert!(service
                .context
                .lock()
                .await
                .as_ref()
                .unwrap()
                .assets
                .is_none());
        }
        let history = serde_json::to_value(
            crate::history::Store::new(&destination.join("run-history-v1.sqlite3"))
                .list(&crate::history::Query {
                    limit: 20,
                    ..Default::default()
                })
                .unwrap(),
        )
        .unwrap();
        service.disconnect().await;
        (batch, history)
    }

    pub(crate) async fn battlepass_local_fixture(
        session: Session,
        original: ExecutionAdmission,
        destination: &Path,
        account_name: &str,
        account_guard: AccountGuard,
    ) -> Result<Batch, String> {
        let (service, http, _) =
            Self::battlepass_fixture_service(session, destination, account_name, Some(account_guard))
                .await;
        http.repeat_first_pending_for_fixture(1);
        let result = service.run_prepared_tasks(
            vec!["battlepass".into()],
            7,
            7,
            "ns_300".into(),
            original,
        ).await;
        service.disconnect().await;
        result
    }
}
