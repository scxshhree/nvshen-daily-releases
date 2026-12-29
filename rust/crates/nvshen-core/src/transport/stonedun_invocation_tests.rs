//! Child of the unchanged Executor11 native fixture, using one real peer for a full run.
use super::*;
use super::super::looping::{InvocationEnd, InvocationReport};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoopFault {
    None,
    AckLoss,
    SecondAckLoss,
    EditSourceAfterKnown,
    CancelAfterKnown,
    ChangeBeforeSecond,
    InCombat,
}

struct LoopPeer {
    used: BTreeMap<u8, u8>,
    passed: BTreeSet<u32>,
    money: u32,
    actions: Vec<(u8, u32, u8, u8)>,
    commands: Vec<u16>,
    pending: Vec<Row>,
}

impl LoopPeer {
    fn new(scenario: &Scenario) -> Self {
        let mut used = (1..=6).map(|kind| (kind, 0)).collect::<BTreeMap<_, _>>();
        used.insert(scenario.kind, scenario.used);
        used.extend(scenario.other_used.iter().copied());
        Self {
            used, passed:scenario.passed.iter().copied().collect(), money:10_000,
            actions:Vec::new(), commands:Vec::new(), pending:Vec::new(),
        }
    }
    fn state(&self) -> Value {
        json!({
            "list":self.used.iter().map(|(kind,used)|json!({"type":kind,"day_num":used}))
                .collect::<Vec<_>>(),
            "pass_list":self.passed.iter().map(|id|json!({"id":id})).collect::<Vec<_>>(),
        })
    }

    fn wallet(&self, level: u16) -> Value {
        json!({"lev": level, "gold": self.money, "red_gold": 0, "coin": 5000, "activity": 1,
            "energy": 7_500, "energy_max": 10_000})
    }
}

fn stage_kind(id: u32) -> u8 {
    match id / 100 { 1=>1,2=>4,3=>2,4=>3,5=>5,6=>6,_=>panic!("foreign stage") }
}

async fn serve_loop(
    peer: &mut TcpStream, scenario: &Scenario, fault: LoopFault, context: PeerContext,
    finished: &mut oneshot::Receiver<()>,
) -> LoopPeer {
    serve_loop_until(peer, scenario, fault, context, finished, None).await
}

async fn serve_loop_until(
    peer: &mut TcpStream, scenario: &Scenario, fault: LoopFault, context: PeerContext,
    finished: &mut oneshot::Receiver<()>, handoff_after: Option<usize>,
) -> LoopPeer {
    let mut state = LoopPeer::new(scenario);
    let mut signatures = 0;
    let mut before_index = 0;
    let mut before_combat = false;
    let mut written = false;
    let mut post = false;
    let mut post_clocks = 0;
    let mut endpoint = false;
    let mut controls = 0;
    let mut current_command = 0;
    let mut current_stage = 0;
    loop {
        let next = tokio::select! {
            biased;
            _ = &mut *finished => break,
            next = request(peer, &mut signatures) => next,
        };
        let Some(outgoing) = next else { break };
        state.commands.push(outgoing.command);
        if !written {
            if before_index >= 5 && outgoing.command == 1199 {
                before_index = 0;
                before_combat = false;
            }
            // After the initial role and wallet have been received, a later
            // BEFORE can use the session pair instead of another network read.
            if before_index==1 && outgoing.command==13030 && !state.actions.is_empty() {
                assert_eq!(read_rows(&context.journal).last().unwrap().state,"complete");
                before_index=2;
            }
            let expected = match before_index {
                0 => 1199,
                1 => 10300,
                2 => 13030,
                3 if outgoing.command == 20030 => { before_combat = true; 20030 },
                3 | 4 => 1199,
                _ => 0,
            };
            if expected != 0 {
                assert_eq!(outgoing.command, expected, "full original BEFORE ordering");
                assert!(outgoing.body.is_empty());
                let bytes = match expected {
                    1199 => context.clock(),
                    10300 => {
                        let mut bytes = role_at_level(scenario.vip, 7, scenario.level);
                        bytes.extend(frame(10302, state.wallet(scenario.level)));
                        bytes
                    }
                    13030 => {
                        if fault == LoopFault::ChangeBeforeSecond && !state.actions.is_empty() {
                            *state.used.get_mut(&6).unwrap() += 1;
                        }
                        frame(13030, state.state())
                    }
                    20030 => frame(20030, json!({
                        "is_in_combat":u8::from(fault==LoopFault::InCombat),
                    })),
                    _ => unreachable!(),
                };
                before_index += 1;
                if expected == 1199 && before_index >= if before_combat { 5 } else { 4 } {
                    before_index = 5;
                }
                peer.write_all(&bytes).await.unwrap();
                continue;
            }
        }
        match outgoing.command {
            13031 | 13032 => {
                assert!(!written);
                let id = outgoing.values["id"].as_u64().unwrap() as u32;
                let kind = stage_kind(id);
                let before_used = state.used[&kind];
                let rows = read_rows(&context.journal);
                let pending = rows.last().unwrap().clone();
                assert_eq!(rows.iter().filter(|row|row.terminal.is_none()).count(), 1);
                assert!(rows.iter().take(rows.len()-1).all(|row|row.state == "complete"));
                assert_eq!(pending.state, "handed");
                assert_eq!(pending.kind, kind);
                assert_eq!(pending.attempt, before_used + 1);
                assert_eq!(pending.before["request_body"], json!(outgoing.body));
                let round = pending.before["proposal"]["round"].as_u64().unwrap() as u8;
                state.actions.push((kind,id,before_used+1,round));
                state.pending.push(pending);
                if fault == LoopFault::AckLoss || fault == LoopFault::SecondAckLoss && state.actions.len() == 2 {
                    peer.shutdown().await.unwrap();
                    break;
                }
                current_stage = id;
                current_command = outgoing.command;
                written = true;
                *state.used.get_mut(&kind).unwrap() += 1;
                let paid = if kind == 6 && before_used >= 2 {100} else {0};
                state.money -= paid;
                let mut bytes = if paid != 0 { gold(state.money) } else { Vec::new() };
                let ack = if outgoing.command == 13032 {
                    assert!(state.passed.contains(&id));
                    json!({"code":1,"msg":"","id":id})
                } else { json!({"code":1,"msg":""}) };
                bytes.extend(frame(outgoing.command,ack));
                if outgoing.command == 13031 { bytes.extend(initialization()); }
                peer.write_all(&bytes).await.unwrap();
            }
            20001 => {
                assert_eq!((current_command,controls),(13031,0));
                controls = 1;
                let mut bytes = frame(20001,json!({"code":1,"msg":""}));
                bytes.extend(frame(20002,json!({"combat_type":14,"action_count":1})));
                peer.write_all(&bytes).await.unwrap();
            }
            20019 => {
                assert_eq!((current_command,controls),(13031,1));
                controls = 2;
                peer.write_all(&frame(20004,json!({"combat_type":14,"action_count":1}))).await.unwrap();
            }
            20005 => {
                assert_eq!((current_command,controls),(13031,2));
                controls = 3;
                if scenario.result == 1 { state.passed.insert(current_stage); }
                peer.write_all(&frame(20006,json!({"combat_type":14,"result":scenario.result})))
                    .await.unwrap();
            }
            13030 => {
                assert!(written && !post);
                if current_command == 13031 { assert_eq!(controls,3); }
                post = true;
                peer.write_all(&frame(13030,state.state())).await.unwrap();
            }
            1199 if post => {
                post_clocks += 1;
                if post_clocks == 2 {
                    if fault == LoopFault::EditSourceAfterKnown { context.edit(false); }
                    if fault == LoopFault::CancelAfterKnown { context.cancel.cancel(); }
                }
                // The wallet may be read from the session and the known clock
                // reused. The final clock must follow a durable resource row.
                let recorded=post_clocks>=2 && read_rows(&context.journal).last().unwrap().cost.is_some();
                if endpoint {assert!(recorded);}
                peer.write_all(&context.clock()).await.unwrap();
                if recorded {
                    assert!(matches!(post_clocks,2|3));
                    if handoff_after == Some(state.actions.len()) {
                        break;
                    }
                    written = false;
                    post = false;
                    post_clocks = 0;
                    endpoint = false;
                    controls = 0;
                    before_combat = false;
                    before_index = 0;
                }
            }
            1199 if written => {
                assert!(!post);
                peer.write_all(&context.clock()).await.unwrap();
            }
            10300 if post => {
                assert!(!endpoint && matches!(post_clocks,1|2));
                endpoint = true;
                peer.write_all(&frame(10302, state.wallet(scenario.level))).await.unwrap();
            }
            command => panic!("unplanned loop peer command {command}"),
        }
    }
    state
}

async fn run_loop(
    fixture: &mut Fixture, fault: LoopFault,
) -> (InvocationReport, LoopPeer, Invocation) {
    let invocation = fixture.invocation();
    let context = fixture.peer_context();
    let (mut reply,_receive) = oneshot::channel();
    let (done,mut finished) = oneshot::channel();
    let original = invocation.clone();
    let work = async {
        let result = fixture.actor.stonedun_invocation_in_actor(
            original, &fixture.authority.cancel, &mut reply,
        ).await;
        let _ = done.send(());
        result.unwrap()
    };
    let server = serve_loop(&mut fixture.peer,&fixture.scenario,fault,context,&mut finished);
    let (report,peer) = tokio::join!(work,server);
    (report,peer,invocation)
}

async fn serve_service_loop(
    peer: &mut TcpStream, scenario: &Scenario, fault: LoopFault,
    context: PeerContext, finished: &mut oneshot::Receiver<()>,
) -> LoopPeer {
    serve_service_loop_until(peer, scenario, fault, context, finished, None).await
}

async fn serve_service_loop_until(
    peer: &mut TcpStream, scenario: &Scenario, fault: LoopFault,
    context: PeerContext, finished: &mut oneshot::Receiver<()>, handoff_after: Option<usize>,
) -> LoopPeer {
    let mut signatures=0;
    let initial=tokio::select! {
        biased;
        _ = &mut *finished => return LoopPeer::new(scenario),
        first = request(peer,&mut signatures) => first.unwrap(),
    };
    assert_eq!(initial.command,1199,"service binds the original clock once before invocation");
    assert!(initial.body.is_empty());
    peer.write_all(&context.clock()).await.unwrap();
    serve_loop_until(peer, scenario, fault, context, finished, handoff_after).await
}

fn full_sweep(types: Value, rounds: u8, star: bool) -> Scenario {
    let mut scenario = Scenario::free_sweep();
    scenario.passed = vec![101,201,301,401,501,601];
    scenario.options["types"] = types;
    scenario.options["max_sweep"] = json!(rounds);
    scenario.options["star_full"] = json!(star);
    scenario
}

fn local_star_sweeps() -> Scenario {
    let mut scenario = full_sweep(Value::Null, 6, true);
    scenario.kind = 6;
    scenario.other_used = (1..6).map(|kind| (kind, 2)).collect();
    scenario
}

fn local_paid_star_sweeps(care: Option<Value>) -> Scenario {
    let mut scenario = local_star_sweeps();
    scenario.used = 2;
    scenario.options["allow_local_paid"] = json!(true);
    scenario.care = care;
    scenario
}

#[tokio::test]
async fn stonedun_local_workspace_paid_needs_saved_budget_and_respects_role_override() {
    let mut role_profile = explicit_care();
    role_profile["spending"]["categories"]["stargod"] = json!(0);
    for (care, role) in [(None, None), (Some(explicit_care()), Some(role_profile))] {
        let mut fixture = Box::pin(Fixture::with_role_budget(local_paid_star_sweeps(care), true, role)).await;
        let (report, served, _) = run_loop(&mut fixture, LoopFault::None).await;
        assert!(report.halts_batch_tail());
        assert!(served.actions.is_empty());
        assert!(entries(&fixture.journal).is_empty());
    }
}

#[tokio::test]
async fn stonedun_local_workspace_paid_uses_exact_explicit_budget_and_original_journal() {
    let mut fixture = Fixture::with_source(local_paid_star_sweeps(Some(explicit_care())), true).await;
    let settings_before = fs::read(&fixture.protected_path).unwrap();
    let (report, served, _) = run_loop(&mut fixture, LoopFault::None).await;
    assert_eq!(report.confirmed_count(),1);
    assert_eq!(report.end(),InvocationEnd::ReservationBlocked);
    assert_eq!(served.actions,[(6, 601, 3, 0)]);
    assert_eq!(served.money,9_900);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].state,"complete");
    assert!(rows[0].before["origin"]["imported"].is_null());
    assert_eq!(rows[0].before["origin"]["saved_policy"]["categories"]["stargod"],100);
    assert_eq!(entries(&fixture.journal),[("stargod".into(),100,Some(100),0,"confirmed".into())]);
    assert!(!fixture.source.join("unattended_settings.json").exists());
    assert_eq!(fs::read(&fixture.protected_path).unwrap(), settings_before);
}

#[tokio::test]
async fn stonedun_local_workspace_paid_ack_loss_remains_pending_for_saved_role_alias() {
    let mut fixture = Fixture::with_source(local_paid_star_sweeps(Some(explicit_care())), true).await;
    let (report, served, _) = run_loop(&mut fixture, LoopFault::AckLoss).await;
    assert_eq!(report.end(),InvocationEnd::Pending);
    assert_eq!(served.actions,[(6, 601, 3, 0)]);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].state,"handed");
    assert_eq!(entries(&fixture.journal),[("stargod".into(),100,None,0,"pending".into())]);

    let store = Store::new(fixture.protected_path.clone());
    let saved = store.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        &store, saved.revision.as_deref(), &fixture.root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap().for_daily_dungeon_lobby();
    let accounts = AccountStore::new(fixture.account_path.clone());
    let saved = accounts.snapshot().unwrap();
    let alias = saved.accounts.iter().find(|row| row.account == "executor11-local-alias").unwrap();
    let guard = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(&alias.id)).unwrap()
        .guard_for(&alias.id).unwrap().unwrap();
    let role = Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 };
    assert_eq!(execution.stonedun_public_preflight(&guard, &alias.account, "gjx", &role).unwrap_err(),
        crate::economic::Error::Pending.to_string());
    assert_eq!(entries(&fixture.journal),[("stargod".into(),100,None,0,"pending".into())]);
}

#[tokio::test]
async fn stonedun_local_workspace_lobby_spends_only_the_two_free_star_sweeps() {
    let mut fixture = Fixture::with_source(local_star_sweeps(), true).await;
    assert!(fixture.actor.native_clock.take().is_some());
    let settings_bytes = fs::read(&fixture.protected_path).unwrap();
    let context = fixture.peer_context();
    let (execution, _, guard) = fixture.authority.admission.original_selection().unwrap();
    let Fixture { session, actor, mut peer, authority, scenario, journal, root, source, protected_path, _store, .. } = fixture;
    let Authority { _account:account_lease, _role:role_lease, .. } = authority;
    let actor_task = tokio::spawn(actor.run());
    let (done, mut finished) = oneshot::channel();
    let work = async {
        let result = crate::login::service::LoginService::stonedun_public_context_fixture(
            session, execution.for_daily_dungeon_lobby(), guard, &root.path().join("leases"),
            account_lease, role_lease, true, vec!["stonedun".into()],
        ).await;
        let _ = done.send(());
        result
    };
    let server = serve_service_loop(&mut peer, &scenario, LoopFault::None, context, &mut finished);
    let ((session, batch), served) = tokio::join!(work, server);
    session.disconnect();
    actor_task.await.unwrap();
    let batch = batch.unwrap();
    assert_eq!(batch.results[0].kind, crate::free_rewards::Kind::Completed);
    assert_eq!(batch.results[0].done, 2);
    assert_eq!(served.actions, [(6, 601, 1, 0), (6, 601, 2, 1)]);
    assert_eq!(served.money, 10_000);
    let rows = read_rows(&journal);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.state == "complete" && row.debit.is_none()
        && row.before["schema"] == 1 && row.before["origin"]["imported"].is_null()
        && row.before["origin"]["saved_options"]["star_full"] == false));
    assert!(entries(&journal).is_empty());
    assert!(!source.join("task_params.json").exists());
    assert_eq!(_store.snapshot().unwrap().params["stonedun"]["star_full"], true);
    assert_eq!(fs::read(protected_path).unwrap(), settings_bytes);
}

#[tokio::test]
async fn dungeon_lobby_run_all_local_workspace_retains_ordered_tail_after_unknown_sweep() {
    use crate::free_rewards::Kind;
    use crate::login::service::recruit_read_admission::{fixture::Authority as TaskAuthority, Purpose};

    let keys = [
        "stonedun", "endless2", "interstellar", "primus", "gemrealm", "element", "heaven",
        "bossrealm", "heavenruins", "festival", "orderact", "battlepass", "labyrinth", "trial",
        "guildsecret", "yanfu", "arena", "crossarena", "arenateam", "arenamany", "elitematch",
        "crossladder", "guildboss", "hangji", "mail", "sign", "goldtouch", "friendenergy",
    ].map(str::to_owned).to_vec();
    let fixture = Box::pin(Fixture::with_source(local_star_sweeps(), true)).await;
    let context = fixture.peer_context();
    let (execution, _, guard) = fixture.authority.admission.original_selection().unwrap();
    let Fixture {
        session, mut actor, mut peer, authority, scenario, journal, root, source,
        protected_path, account_path, constraints, ..
    } = fixture;
    drop(authority);
    let settings_bytes = fs::read(&protected_path).unwrap();
    let account_bytes = fs::read(&account_path).unwrap();
    let owner_lock = fs::read(source.join("unattended.lock")).unwrap();
    let role = Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
    let scope = crate::run_scope::RunScope::new(&session, &role, i64::from(NOW)).unwrap();
    let clock = actor.native_clock.take().unwrap().observation(session.scope_nonce()).unwrap();
    let authority = TaskAuthority::selected_account274(
        &root.path().join("leases"), session, scope, clock, constraints,
        execution.for_daily_dungeon_lobby(), guard, Purpose::Manual, role, ACCOUNT,
    ).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);

    let actor_task = tokio::spawn(actor.run());
    let (done, mut finished) = oneshot::channel();
    let work = async {
        let batch = service.run_prepared_tasks(keys.clone(), 7, 7, "ns_300".into(), execution).await;
        let _ = done.send(());
        batch
    };
    let server = serve_service_loop(&mut peer, &scenario, LoopFault::SecondAckLoss, context, &mut finished);
    let (batch, served) = tokio::join!(Box::pin(work), Box::pin(server));
    service.disconnect().await;
    actor_task.await.unwrap();
    let batch = batch.expect("the complete lobby selection should pass local source admission");
    assert_eq!(http.completed().0, 0);
    assert_eq!(batch.results.len(), 1, "{:?}", batch.remaining);
    assert_eq!(batch.results[0].task, "stonedun");
    assert_eq!(batch.results[0].kind, Kind::Pending, "{}", batch.results[0].detail);
    assert_eq!(batch.results[0].done, 1);
    assert_eq!(batch.remaining, keys);
    assert!(batch.history_error.is_none());
    assert_eq!(served.actions, [(6, 601, 1, 0), (6, 601, 2, 1)]);
    let receipts = read_rows(&journal);
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0].state, "complete");
    assert_eq!(receipts[1].state, "handed");
    assert!(receipts[1].terminal.is_none());
    assert!(entries(&journal).is_empty());

    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"))
        .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
    assert_eq!(history.rows.len(), 1);
    assert_eq!(Some(&history.rows[0].id), batch.history_id.as_ref());
    assert_eq!(history.rows[0].remaining, keys);
    assert_eq!(history.rows[0].results[0].kind, Kind::Pending);
    assert_eq!(fs::read(protected_path).unwrap(), settings_bytes);
    assert_eq!(fs::read(account_path).unwrap(), account_bytes);
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), owner_lock);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn dungeon_lobby_local_workspace_runs_twenty_eight_tasks_in_order() {
    use crate::free_rewards::Kind;
    use crate::login::service::account_origin30_tests::{lobby_resource_options, lobby_resource_tail_peer};
    use crate::login::service::recruit_read_admission::{fixture::Authority as TaskAuthority, Purpose};
    use crate::transport::recruit_native_read::action::tests::{
        arena235_tests::{self as arena, endless2_native_tests as endless,
            heaven_native_tests as heaven, interstellar_native_tests as interstellar, festivalclaim_native_tests::{
                arena_team_current as teams, crossarena_current as crossarena, crossladder_current as ladder,
                elitematch_current as elite, gemrealm_current as gem, lobby_middle as middle,
                practise_primus_current as primus,
            },
        },
        guildboss_native_tests as guildboss,
    };

    let keys = ["stonedun", "endless2", "interstellar", "primus", "gemrealm",
        "element", "heaven", "bossrealm", "heavenruins", "festival", "orderact", "battlepass",
        "labyrinth", "trial", "guildsecret", "yanfu", "arena", "crossarena", "arenateam", "arenamany",
        "elitematch", "crossladder", "guildboss", "hangji", "mail", "sign", "goldtouch", "friendenergy"];
    let mut scenario = local_star_sweeps();
    scenario.level = 120;
    let fixture = Box::pin(Fixture::with_source(scenario, true)).await;
    let context = fixture.peer_context();
    let (_, _, guard) = fixture.authority.admission.original_selection().unwrap();
    let Fixture {
        session, mut actor, mut peer, authority, scenario, journal, root, source,
        protected_path, account_path, constraints, _store, ..
    } = fixture;
    drop(authority);
    let saved = _store.snapshot().unwrap();
    let saved = _store.save_task(saved.revision.as_deref(), "interstellar", interstellar::options()).unwrap();
    let saved = _store.save_task(saved.revision.as_deref(), "primus",
        json!({"fight":true,"dry_run":false,"target_pos":1,"allow_replace":false})).unwrap();
    let saved = _store.save_task(saved.revision.as_deref(), "gemrealm",
        json!({"dry_run":false,"do_occupy":true,"max_act":1})).unwrap();
    let saved = _store.save_task(saved.revision.as_deref(), "element", heaven::lobby_element_options()).unwrap();
    let saved = _store.save_task(saved.revision.as_deref(), "heaven", heaven::lobby_heaven_options()).unwrap();
    let mut saved = _store.save_task(saved.revision.as_deref(), "heavenruins", heaven::lobby_ruins_options()).unwrap();
    for (key, options) in middle::options().into_iter()
        .chain([("arena", arena::lobby_arena_options()), ("crossarena", crossarena::lobby_crossarena_options())])
        .chain(teams::lobby_arena_team_pair_options())
        .chain([("elitematch", elite::lobby_elitematch_options()), ("crossladder", ladder::lobby_crossladder_options()),
                guildboss::lobby_guildboss_options()])
        .chain(lobby_resource_options())
    {
        saved = _store.save_task(saved.revision.as_deref(), key, options)
            .unwrap_or_else(|error| panic!("cannot save lobby options for {key}: {error}"));
    }
    let execution = ExecutionAdmission::load(
        &_store, saved.revision.as_deref(), &root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap().for_daily_dungeon_lobby();
    let settings_bytes = fs::read(&protected_path).unwrap();
    let account_bytes = fs::read(&account_path).unwrap();
    let lock_bytes = fs::read(source.join("unattended.lock")).unwrap();
    peer.write_all(&frame(10350, json!({"holiday_assets":[]}))).await.unwrap();
    let input = actor.stonedun_reads.input_counter();
    let holiday = super::super::read_observed_packet(
        &mut actor.stream, &mut actor.buffer, &actor.codec, &mut actor.sequence, &input,
    ).await.unwrap();
    assert_eq!(holiday.command, 10350);
    actor.remember(holiday).unwrap();
    let role = Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: scenario.level };
    let scope = crate::run_scope::RunScope::new(&session, &role, i64::from(NOW)).unwrap();
    let clock = actor.native_clock.take().unwrap().observation(session.scope_nonce()).unwrap();
    let authority = TaskAuthority::selected_account274(
        &root.path().join("leases"), session, scope, clock, constraints,
        execution, guard, Purpose::Manual, role, ACCOUNT,
    ).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);

    let actor_task = tokio::spawn(actor.run());
    let (done, mut finished) = oneshot::channel();
    let work = async {
        let batch = service.run_prepared_tasks(keys.map(str::to_owned).to_vec(), 7, 7, "ns_300".into(), execution).await;
        if let Ok(batch) = &batch {
            if let Some(stopped) = batch.results.last().filter(|row| matches!(row.kind, Kind::Pending | Kind::Failed)) {
                eprintln!("lobby stopped at {}: {}", stopped.task, stopped.detail);
            }
        }
        let _ = done.send(());
        service.disconnect().await;
        batch
    };
    let started = context.native_started;
    let server = async {
        let served = serve_service_loop_until(
            &mut peer, &scenario, LoopFault::None, context, &mut finished, Some(2),
        ).await;
        assert_eq!(served.actions, [(6, 601, 1, 0), (6, 601, 2, 1)]);
        assert_eq!(served.money, 10_000);
        let wallet = endless::lobby_daily_peer(&mut peer, 7, NOW, started, served.wallet(scenario.level)).await;
        let wallet = interstellar::lobby_interstellar_peer(&mut peer, started, &source, 7, NOW, wallet).await;
        let wallet = primus::lobby_primus_peer(&mut peer, started, &source, 7, NOW, wallet).await;
        let wallet = gem::lobby_gemrealm_peer(&mut peer, started, &source, 7, NOW, wallet).await;
        assert_eq!(wallet["gold"], 10_005);
        assert_eq!(wallet["coin"], 79_260);
        let wallet = heaven::lobby_element_heaven_boss_ruins_peer(&mut peer, started, &source, 7, NOW, wallet, false).await;
        let (wallet, bag) = Box::pin(middle::serve_with_bag(&mut peer, started, &source, 7, NOW, wallet)).await;
        let (wallet, bag) = Box::pin(arena::lobby_arena_peer(&mut peer, started, &source, 7, NOW, wallet, bag)).await;
        let (wallet, bag) = Box::pin(crossarena::lobby_crossarena_peer(&mut peer, started, &source, 7, NOW, wallet, bag)).await;
        let (wallet, bag) = Box::pin(teams::lobby_arena_team_pair_peer(&mut peer, started, &source, 7, NOW, wallet, bag)).await;
        let wallet = Box::pin(elite::lobby_elitematch_peer(&mut peer, started, &source, 7, NOW, wallet, &bag)).await;
        let wallet = Box::pin(ladder::lobby_crossladder_peer(&mut peer, started, &source, 7, NOW, wallet, &bag)).await;
        let wallet = Box::pin(guildboss::lobby_guildboss_peer(&mut peer, started, &source, 7, wallet)).await;
        assert_eq!(wallet["gold"], 10_005 + 500 + 150);
        lobby_resource_tail_peer(&mut peer, NOW, || NOW + started.elapsed().as_secs() as u32, wallet).await;
    };
    let (batch, ()) = tokio::join!(Box::pin(work), Box::pin(server));
    actor_task.await.unwrap();

    let batch = batch.unwrap();
    assert_eq!(http.completed().0, 0);
    let outcomes = batch.results.iter().map(|row| (row.task, &row.kind, row.done, &row.detail)).collect::<Vec<_>>();
    assert!(batch.remaining.is_empty(), "{outcomes:?}");
    assert!(batch.stop_reason.is_none());
    assert_eq!(batch.results.iter().map(|result| result.task).collect::<Vec<_>>(), keys);
    for result in &batch.results {
        if result.task == "festival" {
            assert_eq!(result.kind, Kind::Skipped);
            assert_eq!(result.evidence[0]["closed"], true);
            assert!(result.evidence.iter().any(|row| row["command"] == 16601 && row["confirmed"] == true));
        } else {
            assert_eq!(result.kind, Kind::Completed, "{}: {}", result.task, result.detail);
        }
    }
    assert_eq!(batch.results.iter().map(|result| result.done).collect::<Vec<_>>(),
        [2, 1, 1, 1, 1, 1, 1, 2, 1, 0, 2, 1, 1, 1, 2, 1, 2, 2, 3, 2, 1, 1, 1, 1, 1, 1, 1, 1]);
    let sweep = read_rows(&journal);
    assert_eq!(sweep.len(), 2);
    assert!(sweep.iter().all(|row| row.state == "complete" && row.debit.is_none()));
    let endless = endless::endless2_rows(&journal);
    assert_eq!(endless.len(), 1);
    assert_eq!(endless[0]["state"], "complete");
    assert_eq!(endless[0]["before"]["source"]["origin"], "daily_dungeon_lobby");
    let maps = interstellar::rows(&journal);
    assert!(!maps.is_empty());
    assert!(maps.iter().all(|(_, row)| serde_json::from_str::<Value>(row).unwrap()["state"] == "complete"));
    assert_eq!(primus::lobby_primus_states(&journal), ["complete"]);
    let gem = gem::gem_rows(&journal);
    assert_eq!(gem.len(), 1);
    assert_eq!(gem[0]["state"], "complete");
    heaven::assert_lobby_element_heaven_boss_ruins_receipts(&journal);
    let free_path = root.path().join("free-rewards-v1.sqlite3");
    middle::assert_receipts(&journal, &free_path);
    arena::assert_lobby_arena_receipts(&journal);
    crossarena::assert_lobby_crossarena_receipts(&journal);
    teams::assert_lobby_arena_team_pair_receipts(&journal);
    elite::assert_lobby_elitematch_receipts(&journal);
    ladder::assert_lobby_crossladder_receipt(&journal);
    guildboss::assert_lobby_guildboss_receipts(&journal);
    assert!(entries(&journal).is_empty());
    let free = Connection::open_with_flags(&free_path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let states = free.prepare("SELECT task, state FROM free_reward_receipts ORDER BY rowid").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(states, ["orderact", "orderact"].into_iter()
        .chain(lobby_resource_options().map(|(key, _)| key))
        .map(|key| (key.to_owned(), "confirmed".to_owned())).collect::<Vec<_>>());

    assert!(batch.history_error.is_none());
    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"))
        .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
    assert_eq!(history.rows.len(), 1);
    let record = &history.rows[0];
    assert_eq!(Some(&record.id), batch.history_id.as_ref());
    assert!(record.remaining.is_empty());
    assert_eq!(record.results.iter().map(|result| result.task.as_str()).collect::<Vec<_>>(), keys);
    assert_eq!(record.results.iter().map(|result| (&result.kind, result.done)).collect::<Vec<_>>(),
        batch.results.iter().map(|result| (&result.kind, result.done)).collect::<Vec<_>>());
    assert!(record.verification.is_empty());
    assert_eq!(fs::read(protected_path).unwrap(), settings_bytes);
    assert_eq!(fs::read(account_path).unwrap(), account_bytes);
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), lock_bytes);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn stonedun_local_workspace_transfer_preserves_star_receipts_and_fences_same_role_alias() {
    let mut fixture = Fixture::with_source(local_star_sweeps(), true).await;
    let (report, served, invocation) = run_loop(&mut fixture, LoopFault::SecondAckLoss).await;
    assert_eq!(report.end(), InvocationEnd::Pending);
    assert_eq!(report.confirmed_count(), 1);
    assert_eq!(served.actions, [(6, 601, 1, 0), (6, 601, 2, 1)]);
    let Fixture { session, actor, peer, authority, journal, root, .. } = fixture;
    session.disconnect();
    drop((report, invocation, actor, peer, authority));
    let rows = read_rows(&journal);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].state, "complete");
    assert_eq!(rows[1].state, "handed");
    assert!(rows[1].terminal.is_none());
    let receipt_bytes = fs::read(&journal).unwrap();
    const PASSWORD: &str = "synthetic-stonedun-transfer";
    let mut sealed = Vec::new();
    crate::migration::export(root.path(), PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let active = crate::migration::generation::folder(device.path()).unwrap();
    let store = Store::new(active.join("settings-v1.protected"));
    let received = store.legacy_source().unwrap().unwrap().join("diamond_spending.sqlite3");
    assert_ne!(received, journal);
    assert_eq!(fs::read(&received).unwrap(), receipt_bytes);
    for path in [root.path(), active.as_path()] {
        let store = Store::new(path.join("settings-v1.protected"));
        let saved = store.snapshot().unwrap();
        let execution = ExecutionAdmission::load(
            &store, saved.revision.as_deref(), &path.join("free-rewards-v1.sqlite3"),
        ).unwrap().for_daily_dungeon_lobby();
        let accounts = AccountStore::new(path.join("accounts-v1.json"));
        let saved = accounts.snapshot().unwrap();
        let alias = saved.accounts.iter().find(|row| row.account == "executor11-local-alias").unwrap();
        let ids = std::slice::from_ref(&alias.id);
        let guard = accounts.select_batch(saved.revision.as_deref(), ids).unwrap()
            .guard_for(&alias.id).unwrap().unwrap();
        let role = Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 };
        let bound = execution.stonedun_admission(&guard, "executor11-local-alias", "gjx", &role).unwrap();
        assert_eq!(
            execution.stonedun_public_preflight(&guard, bound.account(), bound.channel(), &role).unwrap_err(),
            crate::economic::Error::Pending.to_string(),
        );
    }
    assert_eq!(fs::read(journal).unwrap(), receipt_bytes);
    assert_eq!(fs::read(received).unwrap(), receipt_bytes);
}

#[tokio::test]
async fn invocation13_complete_original_peer_runs_two_kinds_two_rounds_one_internal_run() {
    let mut fixture = Fixture::new(full_sweep(json!([4,1]),2,false)).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),4);
    assert_eq!(report.end(),InvocationEnd::NativeQuotaUsed);
    assert_eq!(peer.actions.iter().map(|row|(row.0,row.3)).collect::<Vec<_>>(),
        vec![(1,0),(4,0),(1,1),(4,1)]);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(),4);
    assert!(rows.iter().all(|row|row.state=="complete" && row.run==rows[0].run));
    assert_eq!(rows.iter().map(|row|row.id.clone()).collect::<BTreeSet<_>>().len(),4);
    assert!(rows.iter().all(|row|row.before["origin"]["saved_options"]["future"]
        == fixture.scenario.options["future"]));
    let evidence=report.evidence();
    let steps=evidence["steps"].as_array().unwrap();
    assert!(steps.iter().all(|step|
        step["attempt"]["runOwner"]==evidence["runOwner"]
            && step["attempt"]["command"]==13032
            && step["attempt"]["beforeSequence"].as_u64().unwrap()
                < step["attempt"]["afterSequence"].as_u64().unwrap()));
    assert_eq!(steps.iter().map(|step|step["attempt"]["attemptOwner"].as_str().unwrap())
        .collect::<BTreeSet<_>>().len(),4);
}

#[tokio::test]
async fn invocation13_full_six_kind_run_uses_original_order_and_exact_free_quota() {
    let mut fixture = Fixture::new(full_sweep(Value::Null,2,false)).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),12,"{}",report.evidence());
    assert_eq!(peer.actions.iter().map(|row|row.0).collect::<Vec<_>>(),
        vec![1,4,2,3,5,6,1,4,2,3,5,6]);
    assert!(peer.used.values().all(|used|*used==2));
    assert!(entries(&fixture.journal).is_empty());
    assert_eq!(report.evidence()["spentGold"],0);
}

#[tokio::test]
async fn invocation13_original_vip_star_full_exceeds_round_one_with_exact_seven_paid_hundreds() {
    let mut scenario = full_sweep(json!([6]),1,true);
    scenario.kind = 6;
    let mut care = explicit_care();
    care["spending"]["day_limit"] = json!(700);
    care["spending"]["categories"]["stargod"] = json!(700);
    scenario.care = Some(care);
    let mut fixture = Fixture::new(scenario).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),9,"{}",report.evidence());
    assert_eq!(report.end(),InvocationEnd::NativeQuotaUsed);
    assert_eq!(peer.used[&6],9);
    assert_eq!(peer.money,9300);
    assert_eq!(report.evidence()["paid"],7);
    assert_eq!(report.evidence()["spentGold"],700);
    assert_eq!(entries(&fixture.journal).len(),7);
    assert!(entries(&fixture.journal).iter().all(|row|
        row==&("stargod".into(),100,Some(100),0,"confirmed".into())));
    assert_eq!(peer.actions.iter().map(|row|row.3).collect::<Vec<_>>(),
        (0..9).collect::<Vec<_>>());
}

#[tokio::test]
async fn invocation13_full_six_kind_vip_peer_preserves_nineteen_original_attempts_and_one_run() {
    let mut scenario=full_sweep(Value::Null,2,true);
    let mut care=explicit_care();
    care["spending"]["day_limit"]=json!(700);
    care["spending"]["categories"]["stargod"]=json!(700);
    scenario.care=Some(care);
    let mut fixture=Fixture::new(scenario).await;
    crate::economic::stonedun::reset_stonedun_scan_metrics();
    let started = std::time::Instant::now();
    let (report,peer,_)=run_loop(&mut fixture,LoopFault::None).await;
    eprintln!("[stonedun-scan51] elapsed_us={} scans_rows_us_digests={:?}",
        started.elapsed().as_micros(), crate::economic::stonedun::stonedun_scan_metrics());
    assert_eq!(report.confirmed_count(),19,"{}",report.evidence());
    assert_eq!(report.end(),InvocationEnd::NativeQuotaUsed);
    assert_eq!(peer.actions.iter().map(|row|row.0).collect::<Vec<_>>(),
        vec![1,4,2,3,5,6,1,4,2,3,5,6,6,6,6,6,6,6,6]);
    assert_eq!(peer.money,9300);
    let rows=read_rows(&fixture.journal);
    assert_eq!(rows.len(),19);
    assert!(rows.iter().all(|row|row.state=="complete" && row.run==rows[0].run));
    assert_eq!(rows.iter().map(|row|&row.id).collect::<BTreeSet<_>>().len(),19);
    assert_eq!(entries(&fixture.journal).len(),7);
}

#[tokio::test]
async fn invocation13_actual_win_continues_with_new_before_and_sweeps_the_original_won_stage() {
    let mut scenario=Scenario::free_challenge(1);
    scenario.options["max_sweep"]=json!(2);
    let mut fixture=Fixture::new(scenario).await;
    let (report,peer,_)=run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),2);
    assert_eq!(report.end(),InvocationEnd::NativeQuotaUsed);
    assert_eq!(peer.actions,vec![(1,101,1,0),(1,101,2,1)]);
    assert_eq!(peer.commands.iter().copied().filter(|command|
        matches!(command,13031|13032)).collect::<Vec<_>>(),vec![13031,13032]);
    assert_eq!(peer.commands.iter().filter(|command|**command==20030).count(),1);
    let rows=read_rows(&fixture.journal);
    assert_eq!(rows[0].terminal.as_ref().unwrap()["outcome"],"Win");
    assert_eq!(rows[1].terminal.as_ref().unwrap()["outcome"],"Sweep");
    assert_eq!(rows[0].run,rows[1].run);
}

#[tokio::test]
async fn invocation13_finite_saved_round_cap_does_not_reset_to_consume_second_free_attempt() {
    let mut fixture = Fixture::new(full_sweep(json!([1,4]),1,false)).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),2);
    assert_eq!(report.end(),InvocationEnd::ConfiguredLimit);
    assert_eq!(peer.used[&1],1);
    assert_eq!(peer.used[&4],1);
    assert_eq!(peer.commands.iter().filter(|command|**command==13032).count(),2);
}

#[tokio::test]
async fn invocation13_dry_zero_empty_and_disabled_modes_use_one_original_read_without_receipts() {
    for mode in 0..4 {
        let mut scenario = full_sweep(json!([6]),1,true);
        match mode {
            0=>scenario.options["dry_run"]=json!(true),
            1=>scenario.options["max_sweep"]=json!(0),
            2=>scenario.options["types"]=json!([]),
            _=>{
                scenario.options["sweep"]=json!(false);
                scenario.options["do_challenge"]=json!(false);
            }
        }
        let mut fixture = Fixture::new(scenario).await;
        let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
        assert_eq!(report.end(),InvocationEnd::Preview);
        assert_eq!(report.confirmed_count(),0);
        assert!(peer.actions.is_empty());
        assert!(!fixture.journal.exists());
        assert_eq!(peer.commands,vec![1199,10300,13030,1199]);
    }
}

#[tokio::test]
async fn invocation13_real_challenge_zero_and_two_stop_before_next_selected_kind() {
    for result in [0,2] {
        let mut scenario = Scenario::free_challenge(result);
        scenario.options["types"]=json!([1,4]);
        scenario.options["max_sweep"]=json!(2);
        let mut fixture = Fixture::new(scenario).await;
        let (report,peer,invocation) = run_loop(&mut fixture,LoopFault::None).await;
        assert_eq!(report.confirmed_count(),1);
        assert_eq!(report.end(),if result==0 {InvocationEnd::Loss0}else{InvocationEnd::Loss2});
        assert_eq!(peer.actions.len(),1);
        assert!(peer.passed.is_empty());
        assert!(report.halts_batch_tail());
        assert!(invocation.0.progress.lock().unwrap().stopped);
        assert_eq!(read_rows(&fixture.journal)[0].state,"complete");
    }
}

#[tokio::test]
async fn invocation13_absent_paid_policy_keeps_free_prefix_and_stops_before_paid_wire() {
    let mut scenario = full_sweep(json!([6]),1,true);
    scenario.kind=6;
    let mut fixture = Fixture::new(scenario).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),2);
    assert!(report.halts_batch_tail());
    assert_eq!(peer.actions.len(),2);
    assert_eq!(read_rows(&fixture.journal).len(),2);
    assert!(entries(&fixture.journal).is_empty());
}

#[tokio::test]
async fn invocation13_exact_saved_budget_stops_after_one_paid_attempt_without_relogin_or_retry() {
    let mut scenario = full_sweep(json!([6]),1,true);
    scenario.kind=6;
    scenario.care=Some(explicit_care());
    let mut fixture = Fixture::new(scenario).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),3);
    assert_eq!(report.end(),InvocationEnd::ReservationBlocked);
    assert!(report.halts_batch_tail() && !report.unresolved());
    assert_eq!(peer.actions.len(),3);
    assert_eq!(entries(&fixture.journal).len(),1);
    assert_eq!(entries(&fixture.journal)[0].2,Some(100));
    let (summary,halt,incomplete)=crate::login::service::LoginService::stonedun_report_fixture(report);
    assert_eq!(summary.kind,crate::free_rewards::Kind::Deferred);
    assert_eq!(summary.done,3);
    assert!(halt && incomplete);
}

#[tokio::test]
async fn invocation13_native_in_combat_and_no_eligible_stage_are_blocked_not_completed() {
    for busy in [false,true] {
        let mut scenario=Scenario::free_challenge(1);
        if !busy { scenario.options["do_challenge"]=json!(false); }
        let mut fixture=Fixture::new(scenario).await;
        let (report,peer,_)=run_loop(
            &mut fixture,if busy {LoopFault::InCombat}else{LoopFault::None},
        ).await;
        assert_eq!(report.end(),InvocationEnd::Blocked);
        assert!(report.halts_batch_tail() && report.has_remaining());
        assert_eq!(report.confirmed_count(),0);
        assert!(peer.actions.is_empty());
        assert!(!fixture.journal.exists());
        let (summary,halt,incomplete)=crate::login::service::LoginService::stonedun_report_fixture(report);
        assert_eq!(summary.kind,crate::free_rewards::Kind::Deferred);
        assert_eq!(summary.done,0);
        assert!(halt && incomplete);
    }
}

#[tokio::test]
async fn invocation13_original_ack_loss_retains_pending_and_stops_full_loop() {
    let mut fixture = Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let (report,peer,invocation) = run_loop(&mut fixture,LoopFault::AckLoss).await;
    assert_eq!(report.end(),InvocationEnd::Pending);
    assert!(report.unresolved() && report.halts_batch_tail());
    assert_eq!(report.confirmed_count(),0);
    assert_eq!(peer.actions.len(),1);
    let rows=read_rows(&fixture.journal);
    assert_eq!(rows[0].state,"handed");
    assert!(rows[0].terminal.is_none());
    assert!(fixture.session.run_stonedun_invocation(
        invocation,&fixture.authority.cancel,
    ).await.is_err());
}

#[tokio::test]
async fn invocation13_source_edit_after_known_settles_owned_prefix_but_starts_no_new_attempt() {
    let mut fixture = Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::EditSourceAfterKnown).await;
    assert_eq!(report.confirmed_count(),1);
    assert!(report.halts_batch_tail());
    assert_eq!(peer.actions.len(),1);
    assert_eq!(read_rows(&fixture.journal)[0].state,"complete");
}

#[tokio::test]
async fn invocation_final_quota_after_source_edit_retains_confirmed_row_without_publishing_success() {
    let mut scenario = full_sweep(json!([1]), 1, false);
    scenario.used = 1;
    let mut fixture = Fixture::new(scenario).await;
    let (report, peer, _) = run_loop(&mut fixture, LoopFault::EditSourceAfterKnown).await;
    assert_eq!(report.end(), InvocationEnd::Failed);
    assert!(report.halts_batch_tail());
    assert_eq!(report.confirmed_count(), 1);
    assert_eq!(peer.actions.len(), 1);
    let rows = read_rows(&fixture.journal);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "complete");
}

#[tokio::test]
async fn invocation13_cancel_after_known_keeps_held_known_and_pending_without_wallet_io() {
    let mut fixture = Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::CancelAfterKnown).await;
    assert_eq!(report.end(),InvocationEnd::Pending);
    assert_eq!(peer.actions.len(),1);
    let row=&read_rows(&fixture.journal)[0];
    assert!(row.known.is_some() && row.cost.is_none() && row.terminal.is_none());
    assert_eq!(peer.commands.last(),Some(&1199));
}

#[tokio::test]
async fn invocation13_external_post_state_change_between_attempts_refuses_new_action() {
    let mut fixture = Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let (report,peer,_) = run_loop(&mut fixture,LoopFault::ChangeBeforeSecond).await;
    assert_eq!(report.confirmed_count(),1);
    assert!(report.halts_batch_tail());
    assert_eq!(peer.actions.len(),1);
    assert_eq!(read_rows(&fixture.journal).len(),1);
}

#[tokio::test]
async fn invocation13_original_operation_life_loss_refuses_full_loop_without_native_io() {
    let mut fixture=Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let invocation=fixture.invocation();
    fixture.authority.active.store(false,Ordering::SeqCst);
    let (mut reply,_receive)=oneshot::channel();
    let report=fixture.actor.stonedun_invocation_in_actor(
        invocation,&fixture.authority.cancel,&mut reply,
    ).await.unwrap();
    assert_eq!(report.confirmed_count(),0);
    assert!(report.halts_batch_tail());
    assert!(!fixture.journal.exists());
    fixture.no_bytes().await;
}

#[tokio::test]
async fn invocation13_closed_full_reply_refuses_without_native_io_or_receipt() {
    let mut fixture=Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let invocation=fixture.invocation();
    let (mut reply,receive)=oneshot::channel();
    drop(receive);
    let report=fixture.actor.stonedun_invocation_in_actor(
        invocation,&fixture.authority.cancel,&mut reply,
    ).await.unwrap();
    assert_eq!(report.end(),InvocationEnd::Cancelled);
    assert!(report.halts_batch_tail());
    assert!(!fixture.journal.exists());
    fixture.no_bytes().await;
}

#[tokio::test]
async fn invocation13_cold_reopened_original_pending_stays_blocked_with_exact_durable_bytes() {
    let mut fixture=Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    let (report,peer,invocation)=run_loop(&mut fixture,LoopFault::AckLoss).await;
    assert_eq!(report.end(),InvocationEnd::Pending);
    assert_eq!(peer.actions.len(),1);
    drop(invocation);
    let Fixture {
        session,actor,peer,authority,account_path,protected_path,journal,root,..
    }=fixture;
    session.disconnect();
    drop(actor);
    drop(peer);
    drop(authority);
    let original=fs::read(&journal).unwrap();
    let store=Store::new(protected_path);
    let saved=store.snapshot().unwrap();
    let execution=ExecutionAdmission::load(
        &store,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let accounts=AccountStore::new(account_path);
    let saved=accounts.snapshot().unwrap();
    let id=&saved.accounts[0].id;
    let selection=accounts.select_batch(saved.revision.as_deref(),std::slice::from_ref(id)).unwrap();
    let guard=selection.guard_for(id).unwrap().unwrap();
    let role=Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    assert!(execution.stonedun_public_preflight(&guard,ACCOUNT,"gjx",&role).is_err());
    assert_eq!(fs::read(&journal).unwrap(),original);
    assert_eq!(read_rows(&journal)[0].state,"handed");
    assert!(read_rows(&journal)[0].terminal.is_none());
}

#[tokio::test]
async fn invocation13_same_invocation_is_one_use_after_full_loop_even_without_new_consumption() {
    let mut fixture = Fixture::new(full_sweep(json!([1]),1,false)).await;
    let (report,_,invocation) = run_loop(&mut fixture,LoopFault::None).await;
    assert_eq!(report.confirmed_count(),1);
    let (mut reply,_receive)=oneshot::channel();
    assert!(fixture.actor.stonedun_invocation_in_actor(
        invocation.clone(),&fixture.authority.cancel,&mut reply,
    ).await.is_err());
    assert!(fixture.session.run_stonedun_single(
        &invocation,&fixture.authority.cancel,
    ).await.is_err());
    assert_eq!(read_rows(&fixture.journal).len(),1);
}

#[tokio::test]
async fn invocation13_real_queued_facade_runs_complete_loop_in_one_original_actor_turn() {
    let fixture=Fixture::new(full_sweep(json!([4,1]),2,false)).await;
    let invocation=fixture.invocation();
    let context=fixture.peer_context();
    let Fixture { session,actor,mut peer,authority,scenario,journal,root,.. }=fixture;
    let actor_task=tokio::spawn(actor.run());
    let (done,mut finished)=oneshot::channel();
    let work=async {
        let report=session.run_stonedun_invocation(invocation,&authority.cancel).await.unwrap();
        let _=done.send(());
        report
    };
    let server=serve_loop(&mut peer,&scenario,LoopFault::None,context,&mut finished);
    let (report,served)=tokio::join!(work,server);
    assert_eq!(report.confirmed_count(),4);
    assert_eq!(served.actions.len(),4);
    assert_eq!(read_rows(&journal).len(),4);
    assert!(root.path().exists());
    session.disconnect();
    actor_task.await.unwrap();
}

#[tokio::test]
async fn invocation13_real_service_held_context_returns_completed_original_results_and_history() {
    let mut fixture=Fixture::new(full_sweep(json!([1,4]),1,false)).await;
    // This peer explicitly models the service's missing-clock query.
    assert!(fixture.actor.native_clock.take().is_some());
    let context=fixture.peer_context();
    let (execution,_,guard)=fixture.authority.admission.original_selection().unwrap();
    let Fixture { session,actor,mut peer,authority,scenario,journal,root,.. }=fixture;
    let Authority { _account:account_lease,_role:role_lease,.. }=authority;
    let actor_task=tokio::spawn(actor.run());
    let (done,mut finished)=oneshot::channel();
    let work=async {
        let output=crate::login::service::LoginService::stonedun_public_context_fixture(
            session,execution,guard,&root.path().join("leases"),
            account_lease,role_lease,true,vec!["stonedun".into()],
        ).await;
        let _=done.send(());
        output
    };
    let server=serve_service_loop(&mut peer,&scenario,LoopFault::None,context,&mut finished);
    let ((session,result),served)=tokio::join!(work,server);
    let batch=result.unwrap();
    assert_eq!(batch.results.len(),1);
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Completed);
    assert_eq!(batch.results[0].done,2);
    assert!(batch.remaining.is_empty());
    assert!(batch.history_id.is_some() && batch.history_error.is_none());
    assert_eq!(served.actions.len(),2);
    assert_eq!(read_rows(&journal).len(),2);
    assert!(root.path().join("run-history-v1.sqlite3").exists());
    session.disconnect();
    actor_task.await.unwrap();
}

#[tokio::test]
async fn invocation13_real_service_pending_preserves_current_and_unexecuted_resource_tail() {
    let mut fixture=Fixture::new(full_sweep(json!([1,4]),2,false)).await;
    assert!(fixture.actor.native_clock.take().is_some());
    let context=fixture.peer_context();
    let (execution,_,guard)=fixture.authority.admission.original_selection().unwrap();
    let Fixture { session,actor,mut peer,authority,scenario,journal,root,.. }=fixture;
    let Authority { _account:account_lease,_role:role_lease,.. }=authority;
    let actor_task=tokio::spawn(actor.run());
    let (done,mut finished)=oneshot::channel();
    let work=async {
        let output=crate::login::service::LoginService::stonedun_public_context_fixture(
            session,execution,guard,&root.path().join("leases"),
            account_lease,role_lease,true,vec!["stonedun".into(),"resources".into()],
        ).await;
        let _=done.send(());
        output
    };
    let server=serve_service_loop(&mut peer,&scenario,LoopFault::AckLoss,context,&mut finished);
    let ((session,result),served)=tokio::join!(work,server);
    let batch=result.unwrap();
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Pending);
    assert_eq!(batch.results[0].done,0);
    assert_eq!(batch.remaining,vec!["stonedun","resources"]);
    assert!(batch.resources.is_none());
    assert_eq!(served.actions.len(),1);
    assert!(read_rows(&journal)[0].terminal.is_none());
    session.disconnect();
    actor_task.await.unwrap();
}

#[tokio::test]
async fn invocation13_real_service_temporary_context_is_rejected_without_any_native_attempt() {
    let fixture=Fixture::new(full_sweep(json!([1]),1,false)).await;
    let (execution,_,guard)=fixture.authority.admission.original_selection().unwrap();
    let Fixture { session,actor,mut peer,authority,journal,root,.. }=fixture;
    let Authority { _account:account_lease,_role:role_lease,.. }=authority;
    let actor_task=tokio::spawn(actor.run());
    let (session,result)=crate::login::service::LoginService::stonedun_public_context_fixture(
        session,execution,guard,&root.path().join("leases"),
        account_lease,role_lease,false,vec!["stonedun".into()],
    ).await;
    assert!(result.is_err());
    assert!(!journal.exists());
    assert!(tokio::time::timeout(Duration::from_millis(30),peer.read_u8()).await.is_err());
    session.disconnect();
    actor_task.await.unwrap();
}

#[tokio::test]
async fn invocation13_skip_is_not_reported_as_a_green_completed_result() {
    let mut scenario=full_sweep(json!([1]),2,false);
    scenario.used=2;
    let mut fixture=Fixture::new(scenario).await;
    let (report,peer,_)=run_loop(&mut fixture,LoopFault::None).await;
    assert!(report.quota_already_used());
    assert!(!report.daily_quota_satisfied(), "standalone invocation is not a daily check");
    let (summary,halt,_)=crate::login::service::LoginService::stonedun_report_fixture(report);
    assert_eq!(summary.kind,crate::free_rewards::Kind::Skipped);
    assert_eq!(summary.done,0);
    assert!(!halt);
    assert!(summary.observations.iter().any(|row|
        row.state==crate::free_rewards::ObservationState::Pending));
    assert!(peer.actions.is_empty());
}

#[tokio::test]
async fn stonedun36_real_service_reuses_fresh_clock_and_keeps_complete_native_before() {
    let fixture=Fixture::new(full_sweep(json!([1]),1,false)).await;
    assert!(fixture.actor.native_clock.as_ref().unwrap()
        .recent_for(crate::run_scope::NativeClockUse::MutationPreparation));
    let context=fixture.peer_context();
    let (execution,_,guard)=fixture.authority.admission.original_selection().unwrap();
    let Fixture { session,actor,mut peer,authority,scenario,journal,root,.. }=fixture;
    let Authority { _account:account_lease,_role:role_lease,.. }=authority;
    let actor_task=tokio::spawn(actor.run());
    let (done,mut finished)=oneshot::channel();
    let work=async {
        let output=crate::login::service::LoginService::stonedun_public_context_fixture(
            session,execution,guard,&root.path().join("leases"),
            account_lease,role_lease,true,vec!["stonedun".into()],
        ).await;
        let _=done.send(());
        output
    };
    let server=serve_loop(&mut peer,&scenario,LoopFault::None,context,&mut finished);
    let ((session,result),served)=tokio::join!(work,server);
    let batch=result.unwrap();
    assert_eq!(batch.results.len(),1);
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Completed);
    assert_eq!(batch.results[0].done,1);
    assert!(batch.remaining.is_empty());
    assert!(batch.history_id.is_some() && batch.history_error.is_none());
    assert_eq!(&served.commands[..2], &[1199,10300]);
    assert_eq!(served.actions.len(),1);
    assert_eq!(read_rows(&journal).len(),1);
    assert!(root.path().join("run-history-v1.sqlite3").exists());
    session.disconnect();
    actor_task.await.unwrap();
}
