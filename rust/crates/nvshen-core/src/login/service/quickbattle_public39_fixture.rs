use super::super::{
    super::{
        auth::{scripted, AuthClient},
        directory::{Directory, IdentityMode},
        gateway::{Discovery, Role},
        lease::Lease,
        recovery::Recovery,
        Channel, Credentials,
    },
    Context, LoginService, ManualDailyStep,
};
use crate::{
    tasks::{Batch, ExecutionAdmission},
    transport::Session,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};
use zeroize::Zeroizing;

impl LoginService {
    pub(crate) async fn quickbattle_public39_fixture(
        session: Session,
        original: ExecutionAdmission,
        destination: &Path,
        account_guard: Option<crate::accounts::AccountGuard>,
    ) -> (Batch, Value) {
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
        let root = destination.join("quickbattle-public39-leases");
        let mut service = LoginService::with_lease_root(root.clone()).unwrap();
        service.client = AuthClient::with_scripted(http.clone()).unwrap();
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let account = Lease::account(&root, "fixture", Channel::Gjx).unwrap();
        let selected = Lease::role(&root, role.rid, &role.server_id).unwrap();
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "fixture-code".into(),
                "fixture-token".into(),
                false,
            )
            .unwrap(),
            account: Zeroizing::new("fixture".into()),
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
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: 7,
            _account_lease: account,
            role_lease: Some(selected),
            recovery: Recovery::default(),
        });
        assert!(service
            .run_tasks(
                vec!["fastcombat".into()],
                7,
                7,
                "ns_300".into(),
                original.reward_admission().clone(),
            )
            .await
            .is_err());
        for key in ["fastcombat", "unknown-task", "fx_fast", "fx_fastcombat"] {
            assert!(service
                .run_admitted_tasks(
                    vec!["fastcombat".into(), key.into()],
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
                    vec!["fastcombat".into()],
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
        let keys = vec!["fastcombat".into(), "resources".into()];
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<ManualDailyStep>::new()));
        let output = events.clone();
        let batch = service
            .run_admitted_tasks(keys, 7, 7, "ns_300".into(), original.observe_manual_daily(move |step| {
                output.lock().unwrap().push(step);
            }))
            .await
            .unwrap();
        assert!(service.operation.lock().unwrap().is_none());
        assert_eq!(http.completed(), (0, expected));
        let history = serde_json::to_value(
            crate::history::Store::new(&destination.join("run-history-v1.sqlite3"))
                .list(&crate::history::Query {
                    limit: 20,
                    ..Default::default()
                })
                .unwrap(),
        )
        .unwrap();
        let rows = history["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], batch.history_id.as_ref().unwrap().as_str());
        assert_eq!(rows[0]["stepSource"], "selectedTasks");
        let events = events.lock().unwrap();
        assert!(events.iter().all(|step| (step.rid, step.server_id.as_str(), step.role_name.as_str()) == (7, "ns_300", "Fixture")));
        assert_eq!(rows[0]["steps"], json!(events.iter().map(|step|
            json!({"task":step.task,"phase":step.phase,"detail":step.detail})).collect::<Vec<_>>()));
        drop(events);
        service.disconnect().await;
        (batch, history)
    }
}
