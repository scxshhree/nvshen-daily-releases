#![cfg(windows)]

use super::{
    super::{
        auth::{scripted, AuthClient},
        directory::{Directory, IdentityMode},
        gateway::Discovery,
        lease::Lease,
        recovery::Recovery,
        Channel, Credentials,
    },
    Context, LoginService,
};
use crate::{
    economic_callers::ExecutionAdmission,
    free_rewards::Kind,
    transport::tower_sweep_tests::{row, Case, Harness, State},
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::{sync::Notify, time::timeout};
use zeroize::Zeroizing;

const GENERATION: u64 = 7;
const POLICY_URL: &str =
    "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";

pub(super) struct BatchPause {
    reached: Notify,
    release: Notify,
}

impl BatchPause {
    fn new() -> Self {
        Self {
            reached: Notify::new(),
            release: Notify::new(),
        }
    }

    pub(super) async fn before_task(&self, key: &str) {
        if key == "tower" {
            self.reached.notify_one();
            self.release.notified().await;
        }
    }
}

fn policy_responses() -> (scripted::Transport, Vec<String>) {
    let mut license_url = reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();
    license_url.query_pairs_mut().extend_pairs([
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
    let expected = vec![POLICY_URL.to_owned(), license_url.to_string()];
    let signed = include_str!("../../../../../../data/published-update-policy.json").to_owned();
    let transport = scripted::Transport::new(vec![
        scripted::Response {
            url: expected[0].clone(),
            status: 200,
            body: signed,
        },
        scripted::Response {
            url: expected[1].clone(),
            status: 200,
            body: json!({
                "enabled":true,
                "allow":[[7,"ns_300"]],
                "deny":[],
                "expire":"",
                "unknown_policy":"reject",
                "deny_policy":"reject"
            })
            .to_string(),
        },
    ]);
    (transport, expected)
}

async fn service(
    h: &mut Harness,
    pause: Option<Arc<BatchPause>>,
) -> (LoginService, scripted::Transport, Vec<String>) {
    let saved = h
        .store
        .save_task(h.revision.as_deref(), "mainquest", json!({"dry_run":true}))
        .unwrap();
    h.revision = saved.revision;
    h.admission = ExecutionAdmission::load(
        &h.store,
        h.revision.as_deref(),
        &h.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let lease_root = h.destination.path().join("public-service-leases");
    let (http, expected_http) = policy_responses();
    let mut service = LoginService::with_lease_root(lease_root.clone()).unwrap();
    service.client = AuthClient::with_scripted(http.clone()).unwrap();
    service.tower_batch_pause = pause;
    let account_lease = Lease::account(&lease_root, "fixture", Channel::Gjx).unwrap();
    let role_lease = Lease::role(&lease_root, h.role.rid, &h.role.server_id).unwrap();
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
        account_guard: None,
        directory: Directory {
            servers: BTreeMap::new(),
            origin: "http://127.0.0.1".into(),
            salt: Zeroizing::new("fixture-salt".into()),
            identity_mode: IdentityMode::MappedIdentity,
        },
        discovery: Discovery::scripted_role(h.role.clone()),
        session: Some(h.session_for_public_batch_tests()),
        selected: Some(h.role.clone()),
        assets: None,
        activities: None,
        activity_details: Default::default(),
        generation: GENERATION,
        _account_lease: account_lease,
        role_lease: Some(role_lease),
        recovery: Recovery::default(),
    });
    (service, http, expected_http)
}

fn keys() -> Vec<String> {
    ["mainquest", "tower", "resources"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn history(h: &Harness) -> Value {
    serde_json::to_value(
        crate::history::Store::new(&h.destination.path().join("run-history-v1.sqlite3"))
            .list(&crate::history::Query {
                limit: 10,
                ..Default::default()
            })
            .unwrap(),
    )
    .unwrap()
}

fn no_tower_store(h: &Harness) -> bool {
    !h.source.path().join("diamond_spending.sqlite3").exists()
        && !h.source.path().join("tower_receipts").exists()
}

fn assert_sibling_and_history(batch: &crate::tasks::Batch, history: &Value) {
    assert_eq!(batch.role.rid, 7);
    assert_eq!(batch.role.server_id, "ns_300");
    assert_eq!(batch.generation, GENERATION);
    assert_eq!(batch.results[0].task, "mainquest");
    assert_eq!(batch.results[0].kind, Kind::Queried);
    assert_eq!(batch.results[0].done, 0);
    assert!(batch.results[0]
        .evidence
        .iter()
        .any(|value| value["command"] == 10400));
    assert!(batch.history_error.is_none());
    assert!(batch.history_id.is_some());
    assert_eq!(history["total"], 1);
    let saved = &history["rows"][0];
    assert_eq!(saved["id"].as_str(), batch.history_id.as_deref());
    assert_eq!(saved["results"][0]["task"], "mainquest");
    assert_eq!(saved["results"][0]["kind"], "queried");
    assert_eq!(saved["results"][0]["detail"], batch.results[0].detail);
    assert_eq!(saved["remaining"], json!(batch.remaining));
    assert_eq!(saved["stopReason"], json!(batch.stop_reason));
}

#[tokio::test]
async fn tower_public_malformed_original_stops_whole_mixed_batch_before_policy_or_wire() {
    for options in [json!({"mode":"challenge"}), json!({"times":true})] {
        let mut h = Harness::new(Case::Success, Some(options), State::default()).await;
        let (service, http, _expected_http) = service(&mut h, None).await;
        let result = service
            .run_admitted_tasks(keys(), GENERATION, 7, "ns_300".into(), h.admission.clone())
            .await;
        let no_store = no_tower_store(&h);
        let no_history = !h.destination.path().join("run-history-v1.sqlite3").exists();
        let finished = service.operation.lock().unwrap().is_none();
        let policy = http.completed();
        service.disconnect().await;
        let trace = h.finish().await;

        assert!(result.is_err());
        assert!(no_store && no_history && finished);
        assert_eq!(policy, (2, vec![]));
        assert!(trace.commands.is_empty() && trace.mutations.is_empty());
    }
}

#[tokio::test]
async fn tower_public_mixed_zero_preserves_both_siblings_without_tower_io_or_lease() {
    let mut options = row();
    options["times"] = json!(0);
    let mut h = Harness::new(Case::Success, Some(options), State::default()).await;
    let before = std::fs::read(h.source.path().join("task_params.json")).unwrap();
    let (service, http, expected_http) = service(&mut h, None).await;
    let result = service
        .run_admitted_tasks(keys(), GENERATION, 7, "ns_300".into(), h.admission.clone())
        .await;
    let saved_history = history(&h);
    let no_store = no_tower_store(&h);
    let unchanged = std::fs::read(h.source.path().join("task_params.json")).unwrap() == before;
    let finished = service.operation.lock().unwrap().is_none();
    let policy = http.completed();
    service.disconnect().await;
    let trace = h.finish().await;

    let batch = result.unwrap();
    assert_sibling_and_history(&batch, &saved_history);
    assert_eq!(batch.results.len(), 2);
    assert_eq!(batch.results[1].task, "tower");
    assert_eq!(batch.results[1].kind, Kind::Skipped);
    assert_eq!(batch.results[1].done, 0);
    assert!(batch.results[1].evidence.is_empty());
    assert!(batch.resources.is_some());
    assert!(batch.remaining.is_empty() && batch.stop_reason.is_none());
    assert!(finished && no_store && unchanged);
    assert_eq!(policy, (0, expected_http));
    assert!(trace.commands.iter().all(|command| [10400, 1199].contains(command)));
    assert_eq!(trace.commands.iter().filter(|command| **command == 10400).count(), 1);
    assert!(trace.mutations.is_empty());
}

#[tokio::test]
async fn tower_public_mixed_dry_preserves_sibling_results_and_never_reserves_mutations() {
    let mut options = row();
    options["dry_run"] = json!(true);
    let mut h = Harness::new(Case::Success, Some(options), State::default()).await;
    let (service, http, expected_http) = service(&mut h, None).await;
    let result = service
        .run_admitted_tasks(keys(), GENERATION, 7, "ns_300".into(), h.admission.clone())
        .await;
    let saved_history = history(&h);
    let no_store = no_tower_store(&h);
    let finished = service.operation.lock().unwrap().is_none();
    let policy = http.completed();
    service.disconnect().await;
    let trace = h.finish().await;

    let batch = result.unwrap();
    assert_sibling_and_history(&batch, &saved_history);
    assert_eq!(batch.results.len(), 2);
    assert_eq!(batch.results[1].kind, Kind::Queried);
    assert_eq!(batch.results[1].done, 0);
    assert!(batch.resources.is_some());
    assert!(batch.remaining.is_empty() && batch.stop_reason.is_none());
    assert!(finished && no_store);
    assert_eq!(policy, (0, expected_http));
    assert!(trace.mutations.is_empty());
    assert_eq!(trace.commands.iter().filter(|command| **command == 11320).count(), 1);
    assert_eq!(
        trace.commands.iter().copied().filter(|command| *command != 1199).collect::<Vec<_>>(),
        vec![10400, 11320, 10400, 20030, 10300],
    );
}

#[tokio::test]
async fn tower_public_mixed_cancellation_keeps_prior_sibling_and_does_not_begin_tower() {
    let mut h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let pause = Arc::new(BatchPause::new());
    let (service, http, expected_http) = service(&mut h, Some(pause.clone())).await;
    let running = service.run_admitted_tasks(
        keys(), GENERATION, 7, "ns_300".into(), h.admission.clone(),
    );
    let cancel = async {
        timeout(Duration::from_secs(8), pause.reached.notified()).await.unwrap();
        service.cancel();
        pause.release.notify_one();
    };
    let (result, ()) = tokio::join!(running, cancel);
    let saved_history = history(&h);
    let no_store = no_tower_store(&h);
    let finished = service.operation.lock().unwrap().is_none();
    let policy = http.completed();
    service.disconnect().await;
    let trace = h.finish().await;

    let batch = result.unwrap();
    assert_sibling_and_history(&batch, &saved_history);
    assert_eq!(batch.results.len(), 1);
    assert_eq!(batch.remaining, vec!["tower", "resources"]);
    assert!(batch.stop_reason.is_some());
    assert!(batch.resources.is_none());
    assert!(finished && no_store);
    assert_eq!(policy, (0, expected_http));
    assert!(trace.commands.iter().all(|command| [10400, 1199].contains(command)));
    assert!(trace.mutations.is_empty());
}

#[tokio::test]
async fn tower_public_mixed_unknown_tail_stops_later_sibling_and_keeps_durable_prefix() {
    let mut h = Harness::new(Case::SecondWrongDaily, Some(row()), State::default()).await;
    let (service, http, expected_http) = service(&mut h, None).await;
    let result = service
        .run_admitted_tasks(keys(), GENERATION, 7, "ns_300".into(), h.admission.clone())
        .await;
    let saved_history = history(&h);
    let states = h.sweep_states();
    let locked = h.lock_exists();
    let finished = service.operation.lock().unwrap().is_none();
    let policy = http.completed();
    service.disconnect().await;
    let trace = h.finish().await;

    let batch = result.unwrap();
    assert_sibling_and_history(&batch, &saved_history);
    assert_eq!(batch.results.len(), 2);
    let tower = &batch.results[1];
    assert_eq!(tower.task, "tower");
    assert_eq!(tower.kind, Kind::Failed);
    assert_eq!(tower.done, 1);
    assert_eq!(tower.remaining_rewards, 2);
    assert_eq!(batch.remaining, vec!["resources"]);
    assert_eq!(batch.stop_reason.as_deref(), Some(tower.detail.as_str()));
    assert!(batch.resources.is_none());
    assert_eq!(states, vec!["confirmed", "attempted"]);
    assert!(locked && finished);
    assert_eq!(trace.mutations, vec![11324, 11324]);
    assert_eq!(policy, (0, expected_http));
    assert_eq!(
        tower.evidence.iter().filter(|value| value["kind"] == "committed-tower-prefix").count(),
        1,
    );
    assert_eq!(saved_history["rows"][0]["results"][1]["kind"], "failed");
    assert_eq!(saved_history["rows"][0]["results"][1]["done"], 1);
}

#[tokio::test]
async fn tower_public_mixed_success_keeps_two_free_one_first20_and_runs_later_sibling() {
    let mut h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let (service, http, expected_http) = service(&mut h, None).await;
    let result = service
        .run_admitted_tasks(keys(), GENERATION, 7, "ns_300".into(), h.admission.clone())
        .await;
    let saved_history = history(&h);
    let states = h.sweep_states();
    let locked = h.lock_exists();
    let db = h.db();
    let debit: (i64, i64) = db.query_row(
        "SELECT COUNT(*),COALESCE(SUM(spent),0) FROM entries WHERE category='tower'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    drop(db);
    let finished = service.operation.lock().unwrap().is_none();
    let policy = http.completed();
    service.disconnect().await;
    let trace = h.finish().await;

    let batch = result.unwrap();
    assert_sibling_and_history(&batch, &saved_history);
    assert_eq!(batch.results.len(), 2);
    assert_eq!(batch.results[1].task, "tower");
    assert_eq!(batch.results[1].kind, Kind::Completed);
    assert_eq!(batch.results[1].done, 3);
    assert_eq!(batch.results[1].remaining_rewards, 0);
    assert!(batch.resources.is_some());
    assert!(batch.remaining.is_empty() && batch.stop_reason.is_none());
    assert_eq!(states, vec!["confirmed", "confirmed", "confirmed"]);
    assert_eq!(debit, (1, 20));
    assert!(!locked && finished);
    assert_eq!(trace.mutations, vec![11324, 11324, 11321, 11324]);
    assert_eq!(policy, (0, expected_http));
}
