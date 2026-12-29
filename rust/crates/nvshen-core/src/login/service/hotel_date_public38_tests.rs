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
    free_rewards::Kind,
    tasks::{Batch, ExecutionAdmission},
    transport::hotel_date::public38_fixture::{Finished, Harness, Scenario},
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
use zeroize::Zeroizing;

const GENERATION: u64 = 7;
struct Public {
    service: Arc<LoginService>,
    original: ExecutionAdmission,
    http: scripted::Transport,
    urls: Vec<String>,
}
fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}
fn mixed() -> Vec<String> {
    ["mainquest", "date", "resources"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}
async fn public(harness: &Harness) -> Public {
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
    let urls = vec![policy.to_owned(), license.to_string()];
    let http = scripted::Transport::new(vec![
        scripted::Response {
            url: urls[0].clone(),
            status: 200,
            body: include_str!("../../../../../data/published-update-policy.json").into(),
        },
        scripted::Response {
            url: urls[1].clone(),
            status: 200,
            body: json!({"enabled":true,"allow":[[7,"ns_300"]],"deny":[],
                "expire":"","unknown_policy":"reject","deny_policy":"reject"})
            .to_string(),
        },
    ]);
    let root = harness.destination.path().join("date-public-leases");
    let mut service = LoginService::with_lease_root(root.clone()).unwrap();
    service.client = AuthClient::with_scripted(http.clone()).unwrap();
    let account = Lease::account(&root, "fixture", Channel::Gjx).unwrap();
    let selected = Lease::role(&root, 7, "ns_300").unwrap();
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
        discovery: Discovery::scripted_role(role()),
        session: Some(harness.session()),
        selected: Some(role()),
        assets: None,
        activities: None,
        activity_details: Default::default(),
        generation: GENERATION,
        _account_lease: account,
        role_lease: Some(selected),
        recovery: Recovery::default(),
    });
    Public {
        service: Arc::new(service),
        original: harness.execution(),
        http,
        urls,
    }
}
async fn execute(public: &Public, keys: Vec<String>) -> Result<Batch, String> {
    public
        .service
        .run_admitted_tasks(
            keys,
            GENERATION,
            7,
            "ns_300".into(),
            public.original.clone(),
        )
        .await
}
async fn finish(harness: Harness, public: &Public) -> (Finished, Option<Value>) {
    let path = harness.destination.path().join("run-history-v1.sqlite3");
    let history = path.is_file().then(|| {
        serde_json::to_value(
            crate::history::Store::new(&path)
                .list(&crate::history::Query {
                    limit: 20,
                    ..Default::default()
                })
                .unwrap(),
        )
        .unwrap()
    });
    assert!(public.service.operation.lock().unwrap().is_none());
    public.service.disconnect().await;
    let finished = harness.finish().await;
    assert!(finished.joined && finished.clean);
    assert!(finished.errors.is_empty(), "{:?}", finished.errors);
    assert!(finished
        .commands
        .iter()
        .all(|(command, _)| [1199, 10400, 11025, 11027, 11023, 11024].contains(command)));
    assert!(!finished
        .destination
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
    (finished, history)
}
fn writes(finished: &Finished, command: u16) -> Vec<Value> {
    finished
        .commands
        .iter()
        .filter_map(|(actual, value)| (*actual == command).then_some(value.clone()))
        .collect()
}
fn nodes(batch: &Batch) -> u64 {
    batch
        .results
        .iter()
        .find(|row| row.task == "date")
        .unwrap()
        .evidence
        .iter()
        .filter_map(|value| value["knownNodeActions"].as_u64())
        .sum()
}
fn date(batch: &Batch) -> &crate::free_rewards::ResultSummary {
    batch.results.iter().find(|row| row.task == "date").unwrap()
}
fn actual_policy(public: &Public) {
    assert_eq!(public.http.completed(), (0, public.urls.clone()));
}

#[tokio::test]
async fn public_date38_real_mixed_batch_runs_complete_original_engine_and_canonical_history() {
    let harness = Harness::start(
        json!({"times":1,"dry_run":false,"skip":false}),
        Scenario::Normal,
        5,
    )
    .await;
    let public = public(&harness).await;
    let result = execute(&public, mixed()).await;
    let (finished, history) = finish(harness, &public).await;
    let batch = result.unwrap();
    actual_policy(&public);
    assert_eq!(batch.results[0].task, "mainquest");
    assert_eq!(batch.results[0].kind, Kind::Queried);
    assert_eq!(
        date(&batch).kind,
        Kind::Completed,
        "{}",
        date(&batch).detail
    );
    assert_eq!(date(&batch).done, 1);
    assert_eq!(nodes(&batch), 4);
    assert_eq!(
        writes(&finished, 11023),
        vec![json!({"partner_bid":10512,"plot_id":103,"skip":0})]
    );
    assert_eq!(
        writes(&finished, 11024)
            .iter()
            .map(|value| value["progress"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [13, 21, 27, 40]
    );
    assert!(batch.resources.is_some() && batch.remaining.is_empty() && batch.stop_reason.is_none());
    assert!(batch.history_error.is_none() && batch.history_id.is_some());
    let history = history.unwrap();
    assert_eq!(history["rows"][0]["results"][1]["task"], "date");
    assert_eq!(history["rows"][0]["results"][1]["done"], 1);
    assert!(
        history["rows"][0]["results"][1]["observations"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("natively confirmed node actions: 4")
    );
    let prefix: Value = serde_json::from_str(
        history["rows"][0]["results"][1]["observations"][2]["detail"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(prefix["request"]["progress"], 13);
    assert_eq!(prefix["nodeActionConfirmed"], true);
    assert_eq!(prefix["actualIncomeProven"], false);
    let journal =
        rusqlite::Connection::open(finished.destination.path().join("free-rewards-v1.sqlite3"))
            .unwrap();
    assert_eq!(
        journal
            .query_row("SELECT state FROM hotel_date_runs", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "confirmed"
    );
}

#[tokio::test]
async fn public_date38_saved_zero_empty_disabled_dry_skip_and_native_quota_keep_their_meaning() {
    for row in [
        json!({"times":0,"dry_run":false}),
        json!({"tiers":[]}),
        json!({"tiers":[{"plot":103,"times":5,"enabled":false}]}),
    ] {
        let harness = Harness::start(row, Scenario::Normal, 5).await;
        let public = public(&harness).await;
        let result = execute(&public, vec!["date".into()]).await;
        let (finished, _) = finish(harness, &public).await;
        let batch = result.unwrap();
        assert_eq!(date(&batch).kind, Kind::Skipped);
        assert!(finished.commands.is_empty());
        assert!(!finished
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
    }
    for (row, quota, expected, done, node_count) in [
        (json!({"times":1,"dry_run":true}), 3, Kind::Queried, 0, 0),
        (json!({"times":1,"skip":true}), 5, Kind::Completed, 1, 0),
        (json!({"times":1,"skip":false}), 0, Kind::Ready, 0, 0),
    ] {
        let harness = Harness::start(row, Scenario::Normal, quota).await;
        let public = public(&harness).await;
        let result = execute(&public, vec!["date".into()]).await;
        let (finished, _) = finish(harness, &public).await;
        let batch = result.unwrap();
        assert_eq!(date(&batch).kind, expected, "{}", date(&batch).detail);
        assert_eq!(date(&batch).done, done);
        assert_eq!(writes(&finished, 11024).len(), node_count);
        assert_eq!(writes(&finished, 11023).len(), done);
        assert!(finished
            .commands
            .iter()
            .all(|(command, _)| ![11028, 11029].contains(command)));
    }
}

#[tokio::test]
async fn public_date38_ordered_tiers_partial_owned_roster_and_delayed_quota_use_original_targets() {
    for scenario in [
        Scenario::Normal,
        Scenario::SplitRoster,
        Scenario::DelayedQuota,
    ] {
        let harness = Harness::start(
            json!({"partner":10503,"tiers":[
                {"id":"first","plot":104,"times":1,"dia":200},
                {"id":"second","plot":103,"times":2,"dia":200},
            ]}),
            scenario,
            2,
        )
        .await;
        let public = public(&harness).await;
        let result = execute(&public, vec!["date".into()]).await;
        let (finished, _) = finish(harness, &public).await;
        let batch = result.unwrap();
        assert_eq!(
            date(&batch).done,
            2,
            "{scenario:?}: {}",
            date(&batch).detail
        );
        assert_eq!(
            writes(&finished, 11023)
                .iter()
                .map(|value| value["plot_id"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [104, 103]
        );
        assert!(writes(&finished, 11023)
            .iter()
            .all(|value| value["partner_bid"] == 10512));
    }
    for (scenario, kind) in [
        (Scenario::NoPositive, Kind::Queried),
        (Scenario::Duplicate, Kind::Failed),
    ] {
        let harness = Harness::start(json!({"times":1}), scenario, 5).await;
        let public = public(&harness).await;
        let result = execute(&public, vec!["date".into()]).await;
        let (finished, _) = finish(harness, &public).await;
        assert_eq!(date(&result.unwrap()).kind, kind);
        assert!(writes(&finished, 11023).is_empty());
    }
}

#[tokio::test]
async fn public_date38_every_original_sql_and_native_queue_guard_still_stops_before_start() {
    for scenario in [
        Scenario::Source,
        Scenario::Settings,
        Scenario::WrongBid,
        Scenario::QuotaTooHigh,
        Scenario::Role,
        Scenario::Day,
        Scenario::Rollback,
        Scenario::SqlRunReserve,
        Scenario::SqlReserve,
        Scenario::SqlPrepare,
        Scenario::QueueQuota,
        Scenario::QueueRoster,
    ] {
        let harness = Harness::start(json!({"times":1}), scenario, 5).await;
        let public = public(&harness).await;
        let result = execute(&public, mixed()).await;
        let (finished, _) = finish(harness, &public).await;
        let batch = result.unwrap();
        assert_eq!(date(&batch).kind, Kind::Failed, "{scenario:?}");
        assert_eq!(date(&batch).done, 0);
        assert!(writes(&finished, 11023).is_empty(), "{scenario:?}");
        assert_eq!(batch.remaining, vec!["resources"]);
        assert!(batch.resources.is_none());
        if matches!(
            scenario,
            Scenario::SqlRunReserve | Scenario::SqlReserve | Scenario::SqlPrepare
        ) {
            assert!(finished.sql_hold);
            let waited = date(&batch)
                .evidence
                .iter()
                .filter_map(|value| value["receiptWaits"].as_array())
                .flatten()
                .filter_map(|value| value["elapsedMillis"].as_u64())
                .max()
                .unwrap_or(0);
            assert!(waited >= 100);
        }
    }
}

#[tokio::test]
async fn public_date38_malformed_source_revision_and_original_blocked_rows_stop_before_policy_or_socket(
) {
    for row in [
        Value::Null,
        json!({"times":true}),
        json!({"times":11}),
        json!({"skip":null}),
        json!({"partner":42}),
        json!({"tiers":[{"plot":103,"times":1,"path":[1]}]}),
    ] {
        let harness = Harness::start(row, Scenario::Normal, 5).await;
        let public = public(&harness).await;
        let result = execute(&public, mixed()).await;
        let (finished, history) = finish(harness, &public).await;
        assert!(result.is_err());
        assert_eq!(public.http.completed(), (2, vec![]));
        assert!(finished.commands.is_empty() && history.is_none());
        assert!(!finished
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
    }
    for change in ["source", "revision", "blocked"] {
        let harness = Harness::start(json!({"times":1}), Scenario::Normal, 5).await;
        let public = public(&harness).await;
        if change == "source" {
            std::fs::write(harness.source.path().join("task_params.json"), b"{}").unwrap();
        } else if change == "revision" {
            harness
                .store
                .save_task(
                    public.original.settings_revision(),
                    "date",
                    json!({"times":0}),
                )
                .unwrap();
        } else {
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            std::fs::write(
                harness.source.path().join("unattended.json"),
                serde_json::to_vec(&json!({
                    "schema":1,"enabled":false,"roles":{(&identity):{
                        "daily_state":"done","daily_blocked":{"date":"original unresolved"},
                    }},
                }))
                .unwrap(),
            )
            .unwrap();
        }
        let result = execute(&public, mixed()).await;
        let (finished, history) = finish(harness, &public).await;
        assert!(result.is_err(), "{change}");
        assert_eq!(public.http.completed(), (2, vec![]));
        assert!(finished.commands.is_empty() && history.is_none());
    }
}

#[tokio::test]
async fn public_date38_unsealed_unsupported_and_stale_role_requests_stop_before_any_policy_or_peer()
{
    let harness = Harness::start(json!({"times":1}), Scenario::Normal, 5).await;
    let public = public(&harness).await;
    let raw = public.original.reward_admission().clone();
    assert!(public
        .service
        .run_tasks(vec!["date".into()], GENERATION, 7, "ns_300".into(), raw)
        .await
        .is_err());
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["date", "fx_guilddonate", "fx_equip", "unknown-task"] {
        assert!(execute(&public, vec!["date".into(), key.into()])
            .await
            .is_err());
    }
    for (generation, rid, server) in [
        (GENERATION + 1, 7, "ns_300"),
        (GENERATION, 8, "ns_300"),
        (GENERATION, 7, "ns_301"),
    ] {
        assert!(public
            .service
            .run_admitted_tasks(
                vec!["date".into()],
                generation,
                rid,
                server.into(),
                public.original.clone(),
            )
            .await
            .is_err());
    }
    let (finished, history) = finish(harness, &public).await;
    assert_eq!(public.http.completed(), (2, vec![]));
    assert!(finished.commands.is_empty() && history.is_none());
}

#[tokio::test]
async fn public_date38_unknown_restart_keeps_confirmed_node_prefix_and_blocks_replay_before_io() {
    let harness = Harness::start(json!({"times":1}), Scenario::NodeEof, 5).await;
    let public = public(&harness).await;
    let result = execute(&public, mixed()).await;
    let reopened = ExecutionAdmission::load(
        &harness.store,
        public.original.settings_revision(),
        &harness.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let blocked = reopened
        .hotel_date_public_preflight("fixture", "gjx", 7, "ns_300")
        .is_err();
    let (finished, history) = finish(harness, &public).await;
    let batch = result.unwrap();
    assert!(blocked);
    assert_eq!(date(&batch).kind, Kind::Failed);
    assert_eq!(date(&batch).done, 0);
    assert_eq!(nodes(&batch), 1);
    assert_eq!(writes(&finished, 11023).len(), 1);
    assert_eq!(writes(&finished, 11024).len(), 2);
    assert_eq!(batch.remaining, vec!["resources"]);
    let history = history.unwrap();
    let saved = &history["rows"][0]["results"][1]["observations"][0]["detail"];
    assert!(saved
        .as_str()
        .unwrap()
        .contains("natively confirmed node actions: 1"));
    let prefix: Value = serde_json::from_str(
        history["rows"][0]["results"][1]["observations"][2]["detail"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(prefix["request"]["progress"], 13);
    assert_eq!(prefix["nodeActionConfirmed"], true);
}

#[tokio::test]
async fn public_date38_real_cancellation_keeps_known_nodes_and_stops_the_original_remaining_batch()
{
    let harness = Harness::start(json!({"times":1}), Scenario::NodeCancel, 5).await;
    let public = public(&harness).await;
    let cancel = harness.cancel.clone();
    let (result, seen) = {
        let execution = execute(&public, mixed());
        tokio::pin!(execution);
        tokio::select! {
            biased;
            _=cancel.cancelled()=>{public.service.cancel();(execution.await,true)},
            result=&mut execution=>(result,false),
        }
    };
    let (finished, history) = finish(harness, &public).await;
    let batch = result.unwrap();
    assert!(seen);
    assert_eq!(date(&batch).kind, Kind::Failed);
    assert_eq!(nodes(&batch), 1);
    assert_eq!(writes(&finished, 11023).len(), 1);
    assert_eq!(writes(&finished, 11024).len(), 2);
    assert_eq!(batch.results[0].kind, Kind::Queried);
    assert_eq!(batch.remaining, vec!["resources"]);
    assert!(batch.stop_reason.is_some() && history.is_some());
}

#[tokio::test]
async fn public_date38_native_node_and_settled_run_counts_survive_original_receipt_failures() {
    for (scenario, done, known) in [
        (Scenario::NodeReceiptFailure, 0, 2),
        (Scenario::RunReceiptFailure, 1, 4),
        (Scenario::FinalError, 1, 4),
        (Scenario::SecondStartFailure, 1, 4),
    ] {
        let harness = Harness::start(
            json!({"times":if matches!(scenario,Scenario::SecondStartFailure){2}else{1}}),
            scenario,
            5,
        )
        .await;
        let public = public(&harness).await;
        let result = execute(&public, mixed()).await;
        let (_finished, history) = finish(harness, &public).await;
        let batch = result.unwrap();
        assert_eq!(date(&batch).kind, Kind::Failed, "{scenario:?}");
        assert_eq!(date(&batch).done, done, "{scenario:?}");
        assert_eq!(nodes(&batch), known, "{scenario:?}");
        assert_eq!(batch.remaining, vec!["resources"]);
        let record = history.unwrap();
        assert_eq!(record["rows"][0]["results"][1]["done"], done);
        assert!(record["rows"][0]["results"][1]["observations"][0]["detail"]
            .as_str()
            .unwrap()
            .contains(&format!("natively confirmed node actions: {known}")));
    }
}

#[tokio::test]
async fn public_date38_history_failure_never_erases_the_original_settled_run_or_receipts() {
    let harness = Harness::start(json!({"times":1}), Scenario::Normal, 5).await;
    std::fs::create_dir(harness.destination.path().join("run-history-v1.sqlite3")).unwrap();
    let public = public(&harness).await;
    let result = execute(&public, mixed()).await;
    let (finished, history) = finish(harness, &public).await;
    let batch = result.unwrap();
    assert_eq!(date(&batch).kind, Kind::Completed);
    assert_eq!(date(&batch).done, 1);
    assert_eq!(nodes(&batch), 4);
    assert!(batch.history_error.is_some() && batch.history_id.is_none() && history.is_none());
    assert_eq!(writes(&finished, 11023).len(), 1);
    let journal =
        rusqlite::Connection::open(finished.destination.path().join("free-rewards-v1.sqlite3"))
            .unwrap();
    assert_eq!(
        journal
            .query_row("SELECT state FROM hotel_date_runs", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "confirmed"
    );
    assert!(date(&batch).observations[0]
        .detail
        .contains("Independently settled runs: 1"));
}
