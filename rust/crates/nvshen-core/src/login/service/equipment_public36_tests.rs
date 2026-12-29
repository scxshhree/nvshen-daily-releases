use super::{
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
    transport::equipment_daily_selected::tests::{check, Fault, Harness, Run, Spec},
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
use zeroize::Zeroizing;

const GENERATION: u64 = 7;

struct PublicService {
    service: Arc<LoginService>,
    original: ExecutionAdmission,
    http: scripted::Transport,
    urls: Vec<String>,
    legacy_before: Vec<u8>,
    protected_before: Vec<u8>,
}

struct Finished {
    run: Run,
    history: Option<Value>,
    policy: (usize, Vec<String>),
    expected_policy: Vec<String>,
    operation_finished: bool,
    legacy_unchanged: bool,
    protected_unchanged: bool,
}

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn keys() -> Vec<String> {
    ["mainquest", "equipmake", "resources"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

async fn service(h: &Harness) -> PublicService {
    let store = h.public_store();
    let revision = store.snapshot().unwrap().revision;
    store
        .save_task(revision.as_deref(), "mainquest", json!({"dry_run":true}))
        .unwrap();
    let original = h.public_execution();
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
            body: json!({
                "enabled":true,"allow":[[7,"ns_300"]],"deny":[],
                "expire":"","unknown_policy":"reject","deny_policy":"reject"
            })
            .to_string(),
        },
    ]);
    let lease_root = h.public_destination().join("equipment-public-leases");
    let mut service = LoginService::with_lease_root(lease_root.clone()).unwrap();
    service.client = AuthClient::with_scripted(http.clone()).unwrap();
    let account = Lease::account(&lease_root, "fixture", Channel::Gjx).unwrap();
    let selected_role = Lease::role(&lease_root, 7, "ns_300").unwrap();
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
        session: Some(h.session_for_equipment_public_tests()),
        selected: Some(role()),
        assets: None,
        activities: None,
        activity_details: Default::default(),
        generation: GENERATION,
        _account_lease: account,
        role_lease: Some(selected_role),
        recovery: Recovery::default(),
    });
    PublicService {
        service: Arc::new(service),
        original,
        http,
        urls,
        legacy_before: std::fs::read(h.public_source().join("task_params.json")).unwrap(),
        protected_before: std::fs::read(h.public_destination().join("settings.protected")).unwrap(),
    }
}

async fn execute(p: &PublicService, selected: Vec<String>) -> Result<Batch, String> {
    p.service
        .run_admitted_tasks(selected, GENERATION, 7, "ns_300".into(), p.original.clone())
        .await
}

async fn finish(h: Harness, p: PublicService) -> Finished {
    let path = h.public_destination().join("run-history-v1.sqlite3");
    let history = path.exists().then(|| {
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
    let policy = p.http.completed();
    let operation_finished = p.service.operation.lock().unwrap().is_none();
    let legacy_unchanged =
        std::fs::read(h.public_source().join("task_params.json")).unwrap() == p.legacy_before;
    let protected_unchanged = std::fs::read(h.public_destination().join("settings.protected"))
        .unwrap()
        == p.protected_before;
    p.service.disconnect().await;
    let run = h.finish(Ok(json!({"actualPublicBatch":true}))).await;
    check(&run);
    Finished {
        run,
        history,
        policy,
        expected_policy: p.urls,
        operation_finished,
        legacy_unchanged,
        protected_unchanged,
    }
}

fn mutations(done: &Finished) -> Vec<Value> {
    done.run
        .peer
        .requests
        .iter()
        .filter_map(|(command, value)| (*command == 11080).then_some(value.clone()))
        .collect()
}

fn assert_sibling(batch: &Batch, done: &Finished) {
    assert!(done.operation_finished);
    assert_eq!(batch.role.rid, 7);
    assert_eq!(batch.role.server_id, "ns_300");
    assert_eq!(batch.generation, GENERATION);
    assert_eq!(batch.results[0].task, "mainquest");
    assert_eq!(batch.results[0].kind, Kind::Queried);
    assert_eq!(batch.results[0].done, 0);
    assert!(batch.history_error.is_none());
    assert!(batch.history_id.is_some());
    assert_eq!(done.policy, (0, done.expected_policy.clone()));
    assert!(done.legacy_unchanged && done.protected_unchanged);
}

#[tokio::test]
async fn public_equipment_real_mixed_batch_confirms_one_lowest_recipe_and_original_history() {
    let h = Harness::start_unleased(json!({"dry_run":false}), Spec::default()).await;
    let p = service(&h).await;
    let result = execute(&p, keys()).await;
    let done = finish(h, p).await;
    let batch = result.unwrap();
    assert_sibling(&batch, &done);
    assert_eq!(batch.results.len(), 2);
    assert_eq!(batch.results[1].task, "equipmake");
    assert_eq!(batch.results[1].kind, Kind::Completed);
    assert_eq!(batch.results[1].done, 1);
    let proof = &batch.results[1].evidence[0];
    assert_eq!(proof["confirmedCoinDebit"], 1056);
    assert_eq!(proof["root"], 40102);
    assert_eq!(proof["confirmedItems"], 1);
    assert_eq!(proof["materialDebit"], 3);
    assert_eq!(proof["productIncrement"], 1);
    assert_eq!(proof["materialInstanceAllocationConfirmed"], false);
    assert_eq!(proof["outputItemIncrementConfirmed"], true);
    assert_eq!(proof["anotherAttemptAuthorized"], false);
    assert_eq!(mutations(&done), vec![json!({"base_id":40102,"num":1})]);
    assert_eq!(done.run.states, vec!["confirmed"]);
    assert!(batch.resources.is_some() && batch.remaining.is_empty() && batch.stop_reason.is_none());
    let history = done.history.unwrap();
    assert_eq!(history["total"], 1);
    assert_eq!(history["rows"][0]["results"][1]["task"], "equipmake");
    assert_eq!(history["rows"][0]["results"][1]["done"], 1);
}

#[tokio::test]
async fn public_equipment_default_dry_and_explicit_zero_keep_original_rows_without_a_ledger() {
    for row in [
        json!({}),
        json!({"dry_run":true,"one_key":false,"daily_only":true}),
        json!({"num":0,"base_id":99999,"dry_run":false}),
        json!({"times":0,"dry_run":false}),
    ] {
        let disabled = row["num"] == 0 || row["times"] == 0;
        let h = Harness::start_unleased(row, Spec::default()).await;
        let p = service(&h).await;
        let result = execute(&p, keys()).await;
        let done = finish(h, p).await;
        let batch = result.unwrap();
        assert_sibling(&batch, &done);
        assert_eq!(batch.results[1].done, 0);
        assert_eq!(
            batch.results[1].kind,
            if disabled { Kind::Skipped } else { Kind::Ready }
        );
        assert!(mutations(&done).is_empty());
        assert!(!done.run.ledger_exists);
        assert!(batch.resources.is_some() && batch.remaining.is_empty());
    }
}

#[tokio::test]
async fn public_equipment_already_done_no_capacity_and_insufficient_coin_do_not_mutate() {
    for (spec, expected) in [
        (
            Spec {
                before_daily: json!({"quest_list":[{
                    "id":90024,"finish":1,"accept_time":crate::transport::equipment_daily_selected::tests::NOW,
                    "progress":[{"id":-7,"finish":1,"target":0,"target_val":1,"value":1,"ext_data":[]}]
                }]}),
                ..Spec::default()
            },
            Kind::Skipped,
        ),
        (
            Spec {
                ready: None,
                ..Spec::default()
            },
            Kind::Skipped,
        ),
        (
            Spec {
                capacity: 0,
                batch_coin: 0,
                ..Spec::default()
            },
            Kind::Skipped,
        ),
        (
            Spec {
                coin: 0,
                ..Spec::default()
            },
            Kind::Skipped,
        ),
    ] {
        let h = Harness::start_unleased(json!({"dry_run":false}), spec).await;
        let p = service(&h).await;
        let result = execute(&p, keys()).await;
        let done = finish(h, p).await;
        let batch = result.unwrap();
        assert_sibling(&batch, &done);
        assert_eq!(batch.results[1].done, 0);
        assert!(mutations(&done).is_empty());
        assert!(done.run.states.is_empty());
        assert_eq!(batch.results[1].kind, expected);
        assert!(batch.resources.is_some() && batch.remaining.is_empty());
    }
}

#[tokio::test]
async fn public_equipment_original_selected_root_is_not_replaced_by_an_automatic_or_bulk_choice() {
    let row = json!({
        "base_id":40302,"num":1,"times":1,"dry_run":false,"daily_only":true,"one_key":false
    });
    let h = Harness::start_unleased(
        row,
        Spec {
            ready: Some(40302),
            ..Spec::default()
        },
    )
    .await;
    let p = service(&h).await;
    let result = execute(&p, keys()).await;
    let done = finish(h, p).await;
    let batch = result.unwrap();
    assert_sibling(&batch, &done);
    assert_eq!(batch.results[1].done, 1);
    assert_eq!(mutations(&done), vec![json!({"base_id":40302,"num":1})]);
    let previews: Vec<_> = done
        .run
        .peer
        .requests
        .iter()
        .filter_map(|(command, value)| (*command == 11079).then_some(value["base_id"].clone()))
        .collect();
    assert!(!previews.is_empty() && previews.iter().all(|value| value == &json!(40302)));
    let proof = &batch.results[1].evidence[0];
    assert_eq!(proof["confirmedCoinDebit"], 1056);
    assert_eq!(proof["materialBid"], 40301);
    assert_eq!(proof["productBid"], 40302);
}

#[tokio::test]
async fn public_equipment_invalid_saved_modes_and_foreign_source_stop_the_whole_batch_before_io() {
    for change in ["daily-only", "bulk", "source", "revision"] {
        let h = Harness::start_unleased(json!({"dry_run":false}), Spec::default()).await;
        let mut p = service(&h).await;
        match change {
            "daily-only" | "bulk" => {
                let revision = h.public_store().snapshot().unwrap().revision;
                let row = if change == "daily-only" {
                    json!({"daily_only":false})
                } else {
                    json!({"num":2})
                };
                std::fs::write(
                    h.public_source().join("task_params.json"),
                    serde_json::to_vec(&json!({"equipmake":row})).unwrap(),
                )
                .unwrap();
                h.public_store()
                    .import_folder(revision.as_deref(), h.public_source())
                    .unwrap();
                p.original = h.public_execution();
            }
            "source" => {
                std::fs::write(h.public_source().join("task_params.json"), b"{}").unwrap();
            }
            _ => {
                let revision = h.public_store().snapshot().unwrap().revision;
                h.public_store()
                    .save_task(revision.as_deref(), "equipmake", json!({"dry_run":true}))
                    .unwrap();
            }
        }
        let result = execute(&p, keys()).await;
        let done = finish(h, p).await;
        assert!(result.is_err(), "{change}");
        assert!(done.operation_finished);
        assert_eq!(done.policy, (2, vec![]));
        assert!(done.run.peer.requests.is_empty() && mutations(&done).is_empty());
        assert!(!done.run.ledger_exists && done.history.is_none());
    }
}

#[tokio::test]
async fn public_equipment_unknown_native_result_keeps_prefix_remaining_and_original_attempt() {
    let h = Harness::start_unleased(
        json!({"dry_run":false}),
        Spec {
            fault: Fault::NoDaily,
            ..Spec::default()
        },
    )
    .await;
    let p = service(&h).await;
    let result = execute(&p, keys()).await;
    let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
    let reopened = crate::economic::Journal::new(&h.path(), &identity).unwrap();
    let replay_blocked = reopened.check_selected_equipment_admission().is_err();
    drop(reopened);
    let done = finish(h, p).await;
    let batch = result.unwrap();
    assert_sibling(&batch, &done);
    assert_eq!(batch.results[1].kind, Kind::Failed);
    assert_eq!(batch.results[1].done, 0);
    assert_eq!(batch.remaining, vec!["resources"]);
    assert!(batch.stop_reason.is_some() && batch.resources.is_none());
    assert!(replay_blocked);
    assert_eq!(mutations(&done).len(), 1);
    assert_eq!(done.run.states, vec!["attempted"]);
    let history = done.history.unwrap();
    assert_eq!(history["total"], 1);
    assert_eq!(history["rows"][0]["verification"][0]["task"], "equipmake");
    assert_eq!(
        history["rows"][0]["verification"][0]["writeResultUnknown"],
        true
    );
}

#[tokio::test]
async fn public_equipment_real_cancellation_retains_the_confirmed_sibling_and_stops_remaining_work()
{
    let h = Harness::start_unleased(
        json!({"dry_run":false}),
        Spec {
            fault: Fault::Cancel,
            hook: 11079,
            ..Spec::default()
        },
    )
    .await;
    let p = service(&h).await;
    let signal = h.cancel.clone();
    let (result, signal_seen) = {
        let execution = execute(&p, keys());
        tokio::pin!(execution);
        tokio::select! {
            biased;
            _=signal.cancelled()=>{
                p.service.cancel();
                (execution.await,true)
            }
            result=&mut execution=>(result,false),
        }
    };
    let done = finish(h, p).await;
    let batch = result.unwrap();
    assert!(signal_seen);
    assert_sibling(&batch, &done);
    assert!(batch.stop_reason.is_some());
    assert_eq!(batch.remaining, vec!["resources"]);
    assert!(batch.resources.is_none());
    assert!(mutations(&done).len() <= 1);
    let equipment = &batch.results[1];
    if equipment.kind == Kind::Completed {
        assert_eq!(equipment.done, 1);
        assert_eq!(done.run.states, vec!["confirmed"]);
        assert_eq!(mutations(&done).len(), 1);
    } else {
        assert_eq!(equipment.kind, Kind::Failed);
        assert_eq!(equipment.done, 0);
        assert!(!done.run.states.iter().any(|state| state == "confirmed"));
    }
}

#[tokio::test]
async fn public_equipment_unsealed_and_unsupported_mixed_entries_never_reach_native_or_policy() {
    let h = Harness::start_unleased(json!({"dry_run":false}), Spec::default()).await;
    let p = service(&h).await;
    let raw = p.original.reward_admission().clone();
    let forged = p
        .service
        .run_tasks(
            vec!["equipmake".into()],
            GENERATION,
            7,
            "ns_300".into(),
            raw,
        )
        .await;
    let mut rejected = vec![];
    for key in ["fx_equip", "fx_guilddonate", "fx_tower", "unknown-task"] {
        rejected.push(execute(&p, vec!["equipmake".into(), key.into()]).await);
    }
    let done = finish(h, p).await;
    assert!(
        crate::plan(&["equipmake".into(), "dailytask".into()])
            .unwrap()
            .runnable
    );
    assert!(forged.is_err());
    assert!(rejected.iter().all(Result::is_err));
    assert_eq!(done.policy, (2, vec![]));
    assert!(done.operation_finished && done.run.peer.requests.is_empty());
    assert!(!done.run.ledger_exists && done.history.is_none());
    assert!(done.legacy_unchanged && done.protected_unchanged);
}
