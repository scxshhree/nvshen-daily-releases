use super::super::{
    super::{
        auth::{scripted, AuthClient},
        directory::{Directory, IdentityMode},
        gateway::{Discovery, Role},
        lease::Lease,
        recovery::Recovery,
        Channel, Credentials,
    },
    Context as ServiceContext, LoginService,
};
use crate::free_rewards::{
    daily_submission::tests::{Fault, Harness},
    Kind,
};
use serde_json::json;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 1,
    }
}

async fn service(h: &mut Harness) -> (LoginService, scripted::Transport) {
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
    let http = scripted::Transport::new(vec![
        scripted::Response {
            url: policy.into(),
            status: 200,
            body: include_str!("../../../../../data/published-update-policy.json").into(),
        },
        scripted::Response {
            url: license.to_string(),
            status: 200,
            body: json!({
                "enabled":true,"allow":[[7,"ns_300"]],"deny":[],
                "expire":"","unknown_policy":"reject","deny_policy":"reject"
            })
            .to_string(),
        },
    ]);
    let lease_root = h.destination.path().join("daily-service-leases");
    let mut service = LoginService::with_lease_root(lease_root.clone()).unwrap();
    service.client = AuthClient::with_scripted(http.clone()).unwrap();
    let account = Lease::account(&lease_root, "fixture", Channel::Gjx).unwrap();
    let own_role = Lease::role(&lease_root, 7, "ns_300").unwrap();
    *service.context.lock().await = Some(ServiceContext {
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
        account_guard: None,
        directory: Directory {
            servers: BTreeMap::new(),
            origin: "http://127.0.0.1".into(),
            salt: Zeroizing::new("fixture-salt".into()),
            identity_mode: IdentityMode::MappedIdentity,
        },
        discovery: Discovery::scripted_role(role()),
        session: Some(h.take_session()),
        selected: Some(role()),
        assets: None,
        activities: None,
        activity_details: Default::default(),
        generation: 7,
        _account_lease: account,
        role_lease: Some(own_role),
        recovery: Recovery::default(),
    });
    (service, http)
}

#[tokio::test]
async fn admitted_mixed_batch_runs_real_alias_then_canonical_without_duplicate_claim_or_chest() {
    let mut h = Harness::new(Fault::Stable, json!({"only_ready":false,"stop_at":0}), 1).await;
    let (service, _http) = service(&mut h).await;
    let batch = service
        .run_admitted_tasks(
            vec!["resources".into(), "dailytask".into(), "mainquest".into()],
            7,
            7,
            "ns_300".into(),
            h.original.clone(),
        )
        .await;
    let history = crate::history::Store::new(&h.destination.path().join("run-history-v1.sqlite3"))
        .list(&crate::history::Query {
            limit: 10,
            ..Default::default()
        });
    service.disconnect().await;
    let (writes, _destination) = h.finish().await;
    let batch = batch.unwrap();
    assert_eq!(batch.results.len(), 2);
    assert_eq!(batch.results[0].task, "dailytask");
    assert_eq!(batch.results[0].kind, Kind::Completed);
    assert_eq!(batch.results[0].done, 1);
    assert_eq!(batch.results[1].task, "mainquest");
    assert_eq!(batch.results[1].done, 0);
    assert!(batch.remaining.is_empty() && batch.stop_reason.is_none());
    assert!(batch.resources.is_some());
    assert!(batch.history_error.is_none() && history.is_ok());
    assert_eq!(writes, vec![(10406, json!({"id":90000}))]);
}

#[tokio::test]
async fn invalid_hidden_row_and_unmigrated_mixed_key_refuse_before_policy_or_native_work() {
    for (row, keys) in [
        (
            json!({"dry_run":"false"}),
            vec!["dailytask".into(), "mainquest".into()],
        ),
        (json!({}), vec!["dailytask".into(), "unknown-task".into()]),
    ] {
        let mut h = Harness::new(Fault::Stable, row, 1).await;
        let (service, http) = service(&mut h).await;
        let result = service
            .run_admitted_tasks(keys, 7, 7, "ns_300".into(), h.original.clone())
            .await;
        let no_journal = !h
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists();
        let completed = http.completed();
        service.disconnect().await;
        let (writes, _destination) = h.finish().await;
        assert!(result.is_err());
        assert!(writes.is_empty() && no_journal);
        assert_eq!(completed, (2, vec![]));
    }
}

#[tokio::test]
async fn unsealed_reward_entry_cannot_authorize_the_daily_alias() {
    let h = Harness::new(Fault::Stable, json!({"dry_run":true}), 1).await;
    let service = LoginService::with_lease_root(h.destination.path().join("leases")).unwrap();
    let forged = h.original.reward_admission().clone();
    let result = service
        .run_tasks(vec!["dailytask".into()], 7, 7, "ns_300".into(), forged)
        .await;
    let (writes, _destination) = h.finish().await;
    assert!(result.is_err());
    assert!(writes.is_empty());
    assert!(
        crate::plan(&["dailytask".into(), "equipmake".into()])
            .unwrap()
            .runnable
    );
}
