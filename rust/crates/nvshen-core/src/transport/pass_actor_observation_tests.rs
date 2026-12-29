use super::super::battlepass_state::PassDeadline;
use super::*;
use std::time::Instant as ReceiptInstant;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Notify,
    task::JoinHandle,
};

const NOW: i64 = 1_793_621_877;
const WAIT: Duration = Duration::from_secs(32);

fn frame(command: u16, values: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    codec::frame(command, &codec::encode_fields(fields, &values, 0).unwrap()).unwrap()
}

fn tailed_frame(command: u16, values: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let mut body = codec::encode_fields(fields, &values, 0).unwrap();
    body.push(1);
    codec::frame(command, &body).unwrap()
}

fn assets(gold: u32) -> Value {
    json!({"lev":80,"activity":120,"gold":gold,"red_gold":200,"coin":90000})
}

fn holiday(value: u32) -> Value {
    json!({"holiday_assets":[{"id":991001,"val":value}]})
}

fn state(query: u16) -> Value {
    match query {
        24952 => json!({"period":0,"cur_day":3,"end_time":NOW + 86400,"lev":0,
            "rmb_status":0,"win_count":11,"list":[]}),
        29331 => json!({"group_id":44,"end_time":9000,"activity":120,
            "junior_status":1,"senior_status":1,"reward_list":[]}),
        29620 => json!({"end_time":8000,"activity":180,
            "junior_status":1,"senior_status":1,"reward_list":[]}),
        25219 => json!({"recruit_list":[{"group_id":1,"free_times":2,"reset_time":9000,
            "baodi_count":7,"lucky_holy_eqm":[{"pos":2,"lucky_holy_eqm":1234}],
            "all_award_count":80,"do_awards":[],"day_count":8,"is_open":1}]}),
        _ => panic!("unknown read fixture state {query}"),
    }
}

fn bag(command: u16) -> Value {
    let rows = match command {
        10500 => vec![json!({"id":10,"base_id":10004,"quantity":2})],
        10501 => vec![json!({"id":10,"base_id":20000,"quantity":1})],
        _ => vec![],
    };
    json!({"volume":100,"open_times":0,"item_list":rows})
}

fn supplement(command: u16, ordinal: u32) -> Vec<u8> {
    let (extra, bid) = match command {
        10500 => (10504, 10004),
        10501 => (10505, 20000),
        _ => panic!("page has no native supplement"),
    };
    frame(
        extra,
        json!({"item_list":[
            {"id":10 + ordinal,"base_id":bid,"quantity":ordinal + 2}
        ]}),
    )
}

async fn request(peer: &mut TcpStream) -> Option<(u16, Value)> {
    let size = match peer.read_u32().await {
        Ok(size) => size as usize,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
            ) =>
        {
            return None
        }
        Err(error) => panic!("fixture request read: {error}"),
    };
    assert!((2..=super::super::MAX_BODY + 2).contains(&size));
    let command = peer.read_u16().await.unwrap();
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await.unwrap();
    let codec = Codec::bundled().unwrap();
    let mut consumed = 0;
    let value = codec::decode_fields(
        &codec.schema.send[&command.to_string()],
        &body,
        &mut consumed,
        0,
    )
    .unwrap();
    assert_eq!(consumed, body.len());
    Some((command, value))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    UnchangedPartial,
    ChangedPartial,
    FullAssets,
    Holiday,
    SelectedState,
    Role,
    Activity,
    Inventory,
    LocalInventory,
    LocalActivity,
    WrongPage,
    DuplicateBase,
    BeforeBase,
    PartialBag,
    MalformedActivity,
    MalformedAssets,
    Cancel,
    Stop,
    Eof,
    ServerClose,
    StateTimeout,
    BagTimeout,
    FinalState,
    FinalAssets,
    FinalBag,
}

#[derive(Clone, Copy)]
struct Plan {
    fault: Fault,
    multipart: bool,
    delayed: bool,
    flood: usize,
    signature_offset: usize,
}

impl Plan {
    fn new(fault: Fault) -> Self {
        Self {
            fault,
            multipart: false,
            delayed: false,
            flood: 0,
            signature_offset: 0,
        }
    }
}

#[derive(Default)]
struct PeerTrace {
    commands: Vec<u16>,
    signatures: usize,
    first_bag_at: Option<ReceiptInstant>,
    last_supplement_at: Option<ReceiptInstant>,
}

struct Driver {
    stop: CancellationToken,
    page_started: Arc<Notify>,
    handle: JoinHandle<(PeerTrace, TcpStream)>,
}

impl Driver {
    async fn finish(self) -> (PeerTrace, TcpStream) {
        self.stop.cancel();
        tokio::time::timeout(WAIT, self.handle)
            .await
            .unwrap()
            .unwrap()
    }
}

fn driver(
    mut peer: TcpStream,
    plan: Plan,
    cancel: CancellationToken,
    actor_stop: CancellationToken,
    inventory: Arc<AtomicU64>,
    activity: Arc<AtomicU64>,
) -> Driver {
    let stop = CancellationToken::new();
    let done = stop.clone();
    let page_started = Arc::new(Notify::new());
    let started = page_started.clone();
    let handle = tokio::spawn(async move {
        let mut trace = PeerTrace::default();
        let mut flooded = false;
        let native_started = ReceiptInstant::now();
        loop {
            let incoming = tokio::select! {
                biased;
                _ = done.cancelled() => break,
                result = tokio::time::timeout(WAIT,request(&mut peer)) => result.unwrap(),
            };
            let Some((command, values)) = incoming else {
                break;
            };
            if command == 1197 {
                trace.signatures += 1;
                assert_eq!(
                    values["idx"],
                    (plan.signature_offset + trace.signatures) as u64
                );
                assert_eq!(values["sign"].as_str().unwrap().len(), 32);
                continue;
            }
            assert!(
                [1199, 10300, 24952, 29331, 29620, 25219, 10500, 10501, 10502, 10503]
                    .contains(&command),
                "mutation or unsupported command emitted: {command}"
            );
            assert_eq!(values, json!({}), "nonempty read payload for {command}");
            trace.commands.push(command);
            if !flooded && plan.flood > 0 {
                let mut flood = Vec::new();
                for _ in 0..plan.flood {
                    flood.extend(frame(12741, json!({"msg":"read fixture traffic"})));
                }
                flood.extend(frame(10351, holiday(17)));
                peer.write_all(&flood).await.unwrap();
                flooded = true;
            }
            if command == 1199 {
                peer.write_all(&frame(
                    1199,
                    json!({
                        "time":NOW + native_started.elapsed().as_secs() as i64,
                    }),
                ))
                .await
                .unwrap();
                continue;
            }
            if ALL_QUERIES.contains(&command) {
                if plan.fault == Fault::StateTimeout {
                    continue;
                }
                peer.write_all(&frame(command, state(command)))
                    .await
                    .unwrap();
                continue;
            }
            if command == 10300 {
                let response = if plan.fault == Fault::MalformedAssets {
                    codec::frame(10302, &[1]).unwrap()
                } else {
                    frame(10302, assets(5000))
                };
                if peer.write_all(&response).await.is_err() {
                    break;
                }
                continue;
            }
            trace.first_bag_at.get_or_insert_with(ReceiptInstant::now);
            if command == 10500 {
                started.notify_one();
                if plan.fault == Fault::BagTimeout {
                    continue;
                }
                if plan.fault == Fault::Eof {
                    peer.shutdown().await.unwrap();
                    break;
                }
            }
            let mut response = frame(command, bag(command));
            if command == 10501 {
                match plan.fault {
                    Fault::UnchangedPartial => {
                        response.extend(frame(10305, json!({"assets":[{"label":3,"val":5000}]})))
                    }
                    Fault::ChangedPartial => {
                        response.extend(frame(10305, json!({"assets":[{"label":3,"val":4999}]})))
                    }
                    Fault::FullAssets => response.extend(frame(10302, assets(5000))),
                    Fault::Holiday => response.extend(frame(10351, holiday(20))),
                    Fault::SelectedState => response.extend(frame(29620, state(29620))),
                    Fault::Role => response.extend(frame(
                        10301,
                        json!({
                            "rid":8,"srv_id":"ns_300","name":"Other","lev":80,
                        }),
                    )),
                    Fault::Activity => response.extend(frame(16607, json!({"type":0}))),
                    Fault::Inventory => response.extend(frame(10510, json!({}))),
                    Fault::LocalInventory => {
                        inventory.fetch_add(1, Ordering::SeqCst);
                    }
                    Fault::LocalActivity => {
                        activity.fetch_add(1, Ordering::SeqCst);
                    }
                    Fault::WrongPage => response.extend(supplement(10500, 1)),
                    Fault::DuplicateBase => response.extend(frame(command, bag(command))),
                    Fault::BeforeBase => {
                        let mut first = supplement(command, 1);
                        first.extend(response);
                        response = first;
                    }
                    Fault::PartialBag => response.extend([0, 0, 0]),
                    Fault::MalformedActivity => response.extend(codec::frame(16607, &[]).unwrap()),
                    Fault::Cancel => cancel.cancel(),
                    Fault::Stop => actor_stop.cancel(),
                    Fault::ServerClose => {
                        response.extend(frame(10310, json!({"is_show":0,"msg":"fixture closed"})))
                    }
                    _ => (),
                }
            }
            if command == 10503 {
                match plan.fault {
                    Fault::FinalState => response.extend(frame(29620, state(29620))),
                    Fault::FinalAssets => response.extend(frame(10302, assets(5000))),
                    Fault::FinalBag => response.extend(supplement(10501, 1)),
                    _ => (),
                }
            }
            if peer.write_all(&response).await.is_err() {
                break;
            }
            if plan.multipart && command <= 10501 {
                if plan.delayed {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
                if peer.write_all(&supplement(command, 1)).await.is_err() {
                    break;
                }
                trace.last_supplement_at = Some(ReceiptInstant::now());
                if plan.delayed {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if peer.write_all(&supplement(command, 2)).await.is_err() {
                        break;
                    }
                    trace.last_supplement_at = Some(ReceiptInstant::now());
                }
            }
        }
        (trace, peer)
    });
    Driver {
        stop,
        page_started,
        handle,
    }
}

struct Fixture {
    session: Session,
    actor: Actor,
    peer: TcpStream,
    scope: RunScope,
    cancel: CancellationToken,
}

async fn push(actor: &mut Actor, peer: &mut TcpStream, bytes: &[u8]) -> Result<(), Failure> {
    peer.write_all(bytes).await.unwrap();
    tokio::time::timeout(WAIT, actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    actor.drain_scope_input()
}

async fn fixture(initial: &[u8]) -> Fixture {
    let (session, mut actor, mut peer, scope, _) =
        super::super::close_diagnostic_tests::seeded_actor().await;
    if !initial.is_empty() {
        push(&mut actor, &mut peer, initial).await.unwrap();
    }
    Fixture {
        session,
        actor,
        peer,
        scope,
        cancel: CancellationToken::new(),
    }
}

async fn unsolicited_during_ordinary_bag(f: Fixture, unsolicited: Vec<u8>) -> Fixture {
    let Fixture {
        session,
        mut actor,
        mut peer,
        scope,
        cancel,
    } = f;
    let signature_offset = actor.index as usize;
    let server = tokio::spawn(async move {
        let mut trace = PeerTrace::default();
        loop {
            let (command, values) = tokio::time::timeout(WAIT, request(&mut peer))
                .await
                .unwrap()
                .expect("ordinary bag caller disconnected");
            if command == 1197 {
                trace.signatures += 1;
                assert_eq!(values["idx"], (signature_offset + trace.signatures) as u64);
                assert_eq!(values["sign"].as_str().unwrap().len(), 32);
                continue;
            }
            assert_eq!(
                command, 10500,
                "ordinary caller emitted an unexpected command"
            );
            assert_eq!(values, json!({}));
            trace.commands.push(command);
            let mut response = unsolicited.clone();
            response.extend(frame(10500, bag(10500)));
            peer.write_all(&response).await.unwrap();
            return (trace, peer);
        }
    });
    let packets = tokio::time::timeout(WAIT, actor.collect_bag(10500))
        .await
        .unwrap()
        .unwrap();
    let (trace, peer) = server.await.unwrap();
    assert_eq!(trace.commands, [10500]);
    assert_eq!(trace.signatures, 1);
    assert_eq!(packets.len(), 1);
    assert_eq!(packets[0].command, 10500);
    assert!(session.is_connected());
    Fixture {
        session,
        actor,
        peer,
        scope,
        cancel,
    }
}

struct ReadRun {
    session: Session,
    actor: Actor,
    peer: TcpStream,
    _scope: RunScope,
    cancel: CancellationToken,
    trace: PeerTrace,
    result: Result<PassObservation, Error>,
}

async fn run_from(f: Fixture, mut plan: Plan, selection: ReadSelection) -> ReadRun {
    let Fixture {
        session,
        mut actor,
        peer,
        scope,
        cancel,
    } = f;
    plan.signature_offset = actor.index as usize;
    let server = driver(
        peer,
        plan,
        cancel.clone(),
        actor.stop.clone(),
        actor.inventory_epoch.clone(),
        actor.activity_epoch.clone(),
    );
    let result = tokio::time::timeout(WAIT, actor.observe_battlepass(&scope, selection, &cancel))
        .await
        .unwrap();
    let (trace, peer) = server.finish().await;
    ReadRun {
        session,
        actor,
        peer,
        _scope: scope,
        cancel,
        trace,
        result,
    }
}

async fn run(plan: Plan, selection: ReadSelection) -> ReadRun {
    run_from(fixture(&frame(10350, holiday(10))).await, plan, selection).await
}

fn expected(selection: ReadSelection) -> Vec<u16> {
    let mut commands = selection.queries().to_vec();
    commands.extend([10300, 10500, 10501, 10502, 10503]);
    commands
}

fn assert_refused(run: &ReadRun, cause: Cause) {
    assert_eq!(run.result.as_ref().unwrap_err().cause, cause);
    assert!(run.actor.pass_read.check().is_err());
    assert!(run.trace.commands.iter().all(|command| [
        1199, 10300, 24952, 29331, 29620, 25219, 10500, 10501, 10502, 10503
    ]
    .contains(command)));
}

#[tokio::test]
async fn all_selected_states_and_four_pages_are_read_by_the_real_sole_actor() {
    let mut run = run(Plan::new(Fault::None), ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    assert_eq!(run.trace.commands, expected(ReadSelection::All));
    assert_eq!(run.trace.signatures, 8);
    assert!(observation.server_time() >= NOW);
    assert_eq!(
        observation.service_day(),
        crate::spending::server_day(NOW).unwrap()
    );
    assert!(observation.clock().server_time(&run.session).unwrap() >= NOW);
    assert_eq!(
        observation
            .native()
            .resources()
            .assets()
            .total_diamonds()
            .unwrap(),
        5200
    );
    assert_eq!(
        observation.native().resources().holiday_balances()[&991001],
        10
    );
    assert_eq!(
        observation
            .native()
            .resources()
            .pages()
            .iter()
            .map(|page| page.command())
            .collect::<Vec<_>>(),
        [10500, 10501, 10502, 10503]
    );
    for &query in ALL_QUERIES {
        let observed = observation.state(query).unwrap();
        assert_eq!(observed.packet().command, query);
        assert_eq!(observed.state().query(), query);
        assert_eq!(observed.packet().data.as_ref().unwrap(), &state(query));
    }
    run.actor
        .pass_check_observation(observation, &run.cancel)
        .unwrap();
}

#[tokio::test]
async fn explicit_meme_only_profile_does_not_fabricate_other_state_families() {
    let run = run(Plan::new(Fault::None), ReadSelection::MemeOnly).await;
    let observation = run.result.as_ref().unwrap();
    assert_eq!(run.trace.commands, expected(ReadSelection::MemeOnly));
    assert_eq!(observation.state(29620).unwrap().state().query(), 29620);
    for query in [24952, 29331, 25219] {
        assert_eq!(observation.state(query).unwrap_err(), Cause::ScopeChanged);
        assert!(observation.native().state(query).is_err());
    }
}

#[tokio::test]
async fn native_holiday_baseline_survives_eviction_by_more_than_128_tcp_packets() {
    let mut plan = Plan::new(Fault::None);
    plan.flood = 180;
    let run = run(plan, ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    assert!(run.actor.sequence > 180);
    assert_eq!(run.actor.cache.len(), 128);
    assert!(!run.actor.cache.iter().any(|packet| packet.command == 10350));
    assert_eq!(
        observation.native().resources().holiday_balances()[&991001],
        17
    );
    assert_eq!(run.trace.commands, expected(ReadSelection::All));
}

#[tokio::test]
async fn four_owned_native_pages_merge_actual_supplements_and_page_scoped_ids() {
    let mut plan = Plan::new(Fault::None);
    plan.multipart = true;
    let run = run(plan, ReadSelection::All).await;
    let resources = run.result.as_ref().unwrap().native().resources();
    assert_eq!(resources.bag_totals()[&10004], 5);
    assert_eq!(resources.bag_totals()[&20000], 4);
    assert_eq!(
        resources
            .pages()
            .iter()
            .map(|page| page.packet_count())
            .collect::<Vec<_>>(),
        [2, 2, 1, 1]
    );
    assert!(resources.pages()[0].instances().contains_key(&10));
    assert!(resources.pages()[1].instances().contains_key(&10));
}

#[tokio::test]
async fn delayed_supplements_restart_the_genuine_native_quiet_window() {
    let mut plan = Plan::new(Fault::None);
    plan.multipart = true;
    plan.delayed = true;
    let run = run(plan, ReadSelection::All).await;
    let resources = run.result.as_ref().unwrap().native().resources();
    assert_eq!(
        resources
            .pages()
            .iter()
            .map(|page| page.packet_count())
            .collect::<Vec<_>>(),
        [3, 3, 1, 1]
    );
    assert_eq!(resources.bag_totals()[&10004], 9);
    assert_eq!(resources.bag_totals()[&20000], 8);
    assert!(run.trace.first_bag_at.unwrap().elapsed() >= Duration::from_millis(1400));
    assert!(run.trace.last_supplement_at.unwrap().elapsed() >= Duration::from_millis(750));
}

#[tokio::test]
async fn absolute_and_remaining_deadlines_keep_their_original_state_receive_times() {
    let run = run(Plan::new(Fault::None), ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    assert_eq!(
        observation.state(24952).unwrap().deadline(),
        PassDeadline::Absolute((NOW + 86400) as u32)
    );
    assert_eq!(
        observation.state(25219).unwrap().deadline(),
        PassDeadline::NotApplicable
    );
    for (query, seconds) in [(29331, 9000), (29620, 8000)] {
        let observed = observation.state(query).unwrap();
        assert_eq!(
            observed.deadline(),
            PassDeadline::Remaining {
                seconds,
                observed_at: observed.observed_at(),
            }
        );
        assert!(observed.observed_at() <= run.trace.first_bag_at.unwrap());
        assert!(observed.observed_at().elapsed() >= Duration::from_millis(1000));
    }
    let instants = ALL_QUERIES
        .iter()
        .map(|query| observation.state(*query).unwrap().observed_at())
        .collect::<Vec<_>>();
    assert!(instants.windows(2).all(|pair| pair[0] <= pair[1]));
}

#[tokio::test]
async fn dirty_partial_wallet_before_read_is_replaced_only_by_a_real_full_reply() {
    let mut initial = frame(10350, holiday(10));
    initial.extend(frame(10302, assets(4000)));
    initial.extend(frame(10305, json!({"assets":[{"label":3,"val":4500}]})));
    let run = run_from(
        fixture(&initial).await,
        Plan::new(Fault::None),
        ReadSelection::All,
    )
    .await;
    let resources = run.result.as_ref().unwrap().native().resources();
    let full = run
        .actor
        .cache
        .iter()
        .find(|packet| packet.sequence == resources.assets_cursor())
        .unwrap();
    assert_eq!(full.command, 10302);
    assert_eq!(full.data.as_ref().unwrap()["gold"], 5000);
    assert_eq!(resources.assets().total_diamonds().unwrap(), 5200);
}

#[tokio::test]
async fn malformed_unsolicited_states_during_ordinary_bag_recover_only_from_fresh_native_queries() {
    for &query in ALL_QUERIES {
        let mut initial = frame(10350, holiday(10));
        initial.extend(frame(query, state(query)));
        let f = fixture(&initial).await;
        let previous = f.actor.sequence;
        let mut f = unsolicited_during_ordinary_bag(f, codec::frame(query, &[1]).unwrap()).await;
        let malformed = f
            .actor
            .cache
            .iter()
            .find(|packet| packet.command == query && packet.sequence > previous)
            .unwrap()
            .sequence;
        assert!(f
            .actor
            .cache
            .iter()
            .find(|packet| packet.sequence == malformed)
            .unwrap()
            .data
            .is_none());
        assert!(f.actor.pass_read.check().is_ok(), "{query}");
        let stamp = f.actor.pass_stamp();
        assert!(f
            .actor
            .pass_read
            .tracker()
            .unwrap()
            .state(stamp, query)
            .is_err());
        let mut run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        let observation = run.result.as_ref().unwrap();
        let repaired = observation.state(query).unwrap();
        assert!(repaired.sequence() > malformed, "{query}");
        assert_eq!(repaired.packet().data.as_ref().unwrap(), &state(query));
        assert_eq!(run.trace.commands, expected(ReadSelection::All));
        run.actor
            .pass_check_observation(observation, &run.cancel)
            .unwrap();
    }
}

#[tokio::test]
async fn decoded_but_invalid_unsolicited_state_does_not_permanently_disable_a_fresh_query() {
    let mut initial = frame(10350, holiday(10));
    initial.extend(frame(29620, state(29620)));
    let f = fixture(&initial).await;
    let previous = f.actor.sequence;
    let mut invalid = state(29620);
    invalid["junior_status"] = json!(2);
    let mut f = unsolicited_during_ordinary_bag(f, frame(29620, invalid.clone())).await;
    let malformed = f
        .actor
        .cache
        .iter()
        .find(|packet| packet.command == 29620 && packet.sequence > previous)
        .unwrap();
    assert_eq!(malformed.data.as_ref(), Some(&invalid));
    let malformed_sequence = malformed.sequence;
    assert!(f.actor.pass_read.check().is_ok());
    let stamp = f.actor.pass_stamp();
    assert!(f
        .actor
        .pass_read
        .tracker()
        .unwrap()
        .state(stamp, 29620)
        .is_err());
    let run = run_from(f, Plan::new(Fault::None), ReadSelection::MemeOnly).await;
    let repaired = run.result.as_ref().unwrap().state(29620).unwrap();
    assert!(repaired.sequence() > malformed_sequence);
    assert_eq!(repaired.packet().data.as_ref().unwrap(), &state(29620));
    assert_eq!(run.trace.commands, expected(ReadSelection::MemeOnly));
}

#[tokio::test]
async fn malformed_unsolicited_full_wallet_during_ordinary_bag_recovers_from_real_10300_reply() {
    for bad in [
        codec::frame(10302, &[1]).unwrap(),
        tailed_frame(10302, assets(4000)),
    ] {
        let mut initial = frame(10350, holiday(10));
        initial.extend(frame(10302, assets(4000)));
        let f = fixture(&initial).await;
        let previous = f.actor.sequence;
        let mut f = unsolicited_during_ordinary_bag(f, bad).await;
        let malformed = f
            .actor
            .cache
            .iter()
            .find(|packet| packet.command == 10302 && packet.sequence > previous)
            .unwrap()
            .sequence;
        assert!(f.actor.pass_read.check().is_ok());
        let stamp = f.actor.pass_stamp();
        assert_eq!(
            f.actor
                .pass_read
                .tracker()
                .unwrap()
                .begin_resources(stamp)
                .unwrap_err(),
            ObservationError::Assets
        );
        let mut run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        let observation = run.result.as_ref().unwrap();
        let resources = observation.native().resources();
        assert!(resources.assets_cursor() > malformed);
        let retained = run
            .actor
            .cache
            .iter()
            .find(|packet| packet.sequence == resources.assets_cursor())
            .unwrap();
        assert_eq!(retained.command, 10302);
        assert_eq!(retained.data.as_ref().unwrap()["gold"], 5000);
        assert!(retained.tail.is_empty());
        assert_eq!(resources.assets().total_diamonds().unwrap(), 5200);
        assert_eq!(run.trace.commands, expected(ReadSelection::All));
        run.actor
            .pass_check_observation(observation, &run.cancel)
            .unwrap();
    }
}

#[tokio::test]
async fn invalid_unsolicited_partial_wallet_during_ordinary_bag_requires_a_fresh_full_packet() {
    let known = json!({"assets":[{"label":3,"val":4000}]});
    for bad in [
        codec::frame(10305, &[1]).unwrap(),
        tailed_frame(10305, known),
        frame(10305, json!({"assets":[{"label":255,"val":1}]})),
        frame(
            10305,
            json!({"assets":[{"label":3,"val":4000},{"label":3,"val":4000}]}),
        ),
        frame(10305, json!({"assets":[{"label":3,"val":3999}]})),
    ] {
        let mut initial = frame(10350, holiday(10));
        initial.extend(frame(10302, assets(4000)));
        let f = fixture(&initial).await;
        let previous = f.actor.sequence;
        let mut f = unsolicited_during_ordinary_bag(f, bad).await;
        let malformed = f
            .actor
            .cache
            .iter()
            .find(|packet| packet.command == 10305 && packet.sequence > previous)
            .unwrap()
            .sequence;
        assert!(f.actor.pass_read.check().is_ok());
        let stamp = f.actor.pass_stamp();
        assert_eq!(
            f.actor
                .pass_read
                .tracker()
                .unwrap()
                .begin_resources(stamp)
                .unwrap_err(),
            ObservationError::Assets
        );
        let run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        let resources = run.result.as_ref().unwrap().native().resources();
        assert!(resources.assets_cursor() > malformed);
        let retained = run
            .actor
            .cache
            .iter()
            .find(|packet| packet.sequence == resources.assets_cursor())
            .unwrap();
        assert_eq!(retained.command, 10302);
        assert_eq!(retained.data.as_ref().unwrap()["gold"], 5000);
        assert_eq!(resources.assets().total_diamonds().unwrap(), 5200);
        assert_eq!(run.trace.commands, expected(ReadSelection::All));
    }
}

#[tokio::test]
async fn malformed_unsolicited_activity_and_holiday_history_remain_poisoned_after_valid_native_replies(
) {
    for bad in [
        codec::frame(16607, &[]).unwrap(),
        codec::frame(10351, &[1]).unwrap(),
        frame(
            10351,
            json!({"holiday_assets":[{"id":991001,"val":1},{"id":991001,"val":2}]}),
        ),
    ] {
        let mut initial = frame(10350, holiday(10));
        initial.extend(frame(10302, assets(4000)));
        let f = fixture(&initial).await;
        let mut f = unsolicited_during_ordinary_bag(f, bad).await;
        assert_eq!(f.actor.pass_read.check(), Err(Cause::InvalidPacket));
        let mut valid = frame(10350, holiday(10));
        valid.extend(frame(16607, json!({"type":1})));
        valid.extend(frame(10302, assets(5000)));
        for &query in ALL_QUERIES {
            valid.extend(frame(query, state(query)));
        }
        push(&mut f.actor, &mut f.peer, &valid).await.unwrap();
        assert_eq!(f.actor.pass_read.check(), Err(Cause::InvalidPacket));
        let run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        assert_refused(&run, Cause::InvalidPacket);
        assert!(run.trace.commands.is_empty());
        assert!(run.session.is_connected());
    }
}

#[tokio::test]
async fn malformed_unsolicited_state_or_wallet_invalidates_old_publication_but_fresh_reads_recover()
{
    let mut bad_state = state(29620);
    bad_state["junior_status"] = json!(2);
    let cases = [
        frame(29620, bad_state),
        tailed_frame(10302, assets(4000)),
        tailed_frame(10305, json!({"assets":[{"label":3,"val":5000}]})),
    ];
    for bad in cases {
        let previous = run(Plan::new(Fault::None), ReadSelection::All).await;
        let old = previous.result.unwrap();
        let f = Fixture {
            session: previous.session,
            actor: previous.actor,
            peer: previous.peer,
            scope: previous._scope,
            cancel: previous.cancel,
        };
        let mut f = unsolicited_during_ordinary_bag(f, bad).await;
        assert_eq!(
            f.actor.pass_check_observation(&old, &f.cancel),
            Err(Cause::ScopeChanged)
        );
        assert!(f.actor.pass_read.check().is_ok());
        let mut new = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        let fresh = new.result.as_ref().unwrap();
        assert_eq!(new.trace.commands, expected(ReadSelection::All));
        assert_eq!(fresh.state(29620).unwrap().state().query(), 29620);
        assert_eq!(
            fresh
                .native()
                .resources()
                .assets()
                .total_diamonds()
                .unwrap(),
            5200
        );
        assert_eq!(
            new.actor.pass_check_observation(&old, &new.cancel),
            Err(Cause::ScopeChanged)
        );
        new.actor
            .pass_check_observation(fresh, &new.cancel)
            .unwrap();
    }
}

#[tokio::test]
async fn receive_history_gap_or_reordering_through_the_real_drain_cannot_be_repaired_by_later_replies(
) {
    for missing in [true, false] {
        let mut f = fixture(&frame(10350, holiday(10))).await;
        // Corrupt only the transport cursor before its next actual TCP receive.
        if missing {
            f.actor.sequence += 1;
        } else {
            f.actor.sequence = f.actor.sequence.saturating_sub(1);
        }
        let bytes = frame(12741, json!({"msg":"history continuity control"}));
        let _ = push(&mut f.actor, &mut f.peer, &bytes).await;
        assert_eq!(f.actor.pass_read.check(), Err(Cause::ScopeChanged));
        let run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        assert_refused(&run, Cause::ScopeChanged);
        assert!(run.trace.commands.is_empty());
    }
}

#[tokio::test]
async fn identical_known_absolute_wallet_push_during_owned_read_is_harmless() {
    let mut run = run(Plan::new(Fault::UnchangedPartial), ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    assert_eq!(
        observation
            .native()
            .resources()
            .assets()
            .total_diamonds()
            .unwrap(),
        5200
    );
    run.actor
        .pass_check_observation(observation, &run.cancel)
        .unwrap();
}

#[tokio::test]
async fn changed_partial_wallet_cannot_be_relabelled_as_an_unchanged_full_observation() {
    let run = run(Plan::new(Fault::ChangedPartial), ReadSelection::All).await;
    assert_refused(&run, Cause::ScopeChanged);
    assert!(!run.trace.commands.contains(&10502));
}

#[tokio::test]
async fn missing_holiday_prefix_refuses_without_inventing_a_query_or_empty_baseline() {
    let run = run_from(
        fixture(&[]).await,
        Plan::new(Fault::None),
        ReadSelection::All,
    )
    .await;
    assert_refused(&run, Cause::ScopeChanged);
    assert_eq!(run.trace.commands, [24952, 29331, 29620, 25219, 10300]);
}

#[tokio::test]
async fn update_before_baseline_poison_does_not_break_ordinary_transport_receives() {
    let mut initial = frame(10351, holiday(17));
    initial.extend(frame(10350, holiday(10)));
    let f = fixture(&initial).await;
    assert!(f.actor.pass_read.check().is_err());
    assert!(f.session.is_connected());
    let run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
    assert_refused(&run, Cause::ScopeChanged);
    assert!(run.trace.commands.is_empty());
}

#[tokio::test]
async fn original_unowned_bag_caller_keeps_its_signature_result_and_multipart_behavior() {
    let Fixture {
        session: _session,
        mut actor,
        peer,
        scope: _,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    let mut plan = Plan::new(Fault::None);
    plan.multipart = true;
    let server = driver(
        peer,
        plan,
        cancel,
        actor.stop.clone(),
        actor.inventory_epoch.clone(),
        actor.activity_epoch.clone(),
    );
    let packets = tokio::time::timeout(WAIT, actor.collect_bag(10500))
        .await
        .unwrap()
        .unwrap();
    let (trace, _peer) = server.finish().await;
    assert_eq!(trace.commands, [10500]);
    assert_eq!(
        packets
            .iter()
            .map(|packet| packet.command)
            .collect::<Vec<_>>(),
        [10500, 10504]
    );
    assert_eq!(
        packets[0].data.as_ref().unwrap()["item_list"][0]["quantity"],
        2
    );
    assert_eq!(
        packets[1].data.as_ref().unwrap()["item_list"][0]["quantity"],
        3
    );
    assert!(actor.pass_read.check().is_ok());
}

#[tokio::test]
async fn optional_pass_refusal_does_not_make_the_original_bag_caller_fail() {
    let Fixture {
        session: _session,
        mut actor,
        peer,
        scope: _,
        cancel,
    } = fixture(&frame(10351, holiday(10))).await;
    assert!(actor.pass_read.check().is_err());
    let server = driver(
        peer,
        Plan::new(Fault::None),
        cancel,
        actor.stop.clone(),
        actor.inventory_epoch.clone(),
        actor.activity_epoch.clone(),
    );
    let packets = actor.collect_bag(10500).await.unwrap();
    let (trace, _peer) = server.finish().await;
    assert_eq!(trace.commands, [10500]);
    assert_eq!(packets.len(), 1);
    assert!(actor.pass_read.check().is_err());
}

#[tokio::test]
async fn bad_bundled_rule_bytes_disable_only_optional_pass_reads() {
    let Fixture {
        session: _session,
        mut actor,
        peer,
        scope,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    actor.pass_read = PassReadState::from_rule_bytes(actor.session_nonce, b"{}");
    assert_eq!(actor.pass_read.check(), Err(Cause::InvalidPacket));
    let server = driver(
        peer,
        Plan::new(Fault::None),
        cancel.clone(),
        actor.stop.clone(),
        actor.inventory_epoch.clone(),
        actor.activity_epoch.clone(),
    );
    assert_eq!(actor.collect_bag(10500).await.unwrap().len(), 1);
    assert_eq!(
        actor
            .observe_battlepass(&scope, ReadSelection::All, &cancel)
            .await
            .unwrap_err()
            .cause,
        Cause::InvalidPacket
    );
    let (trace, _peer) = server.finish().await;
    assert_eq!(trace.commands, [10500]);
}

#[tokio::test]
async fn coalesced_replacement_state_full_assets_and_holiday_update_refuse_open_collection() {
    for fault in [Fault::SelectedState, Fault::FullAssets, Fault::Holiday] {
        let run = run(Plan::new(fault), ReadSelection::All).await;
        assert_refused(&run, Cause::ScopeChanged);
        assert_eq!(run.trace.commands.last(), Some(&10501), "{fault:?}");
    }
}

#[tokio::test]
async fn wrong_page_traffic_cannot_be_silently_filtered_out_of_owned_collection() {
    let run = run(Plan::new(Fault::WrongPage), ReadSelection::All).await;
    assert_refused(&run, Cause::ScopeChanged);
    assert_eq!(run.trace.commands.last(), Some(&10501));
}

#[tokio::test]
async fn duplicate_base_and_supplement_before_base_keep_original_bag_protocol_failures() {
    for fault in [Fault::DuplicateBase, Fault::BeforeBase] {
        let run = run(Plan::new(fault), ReadSelection::All).await;
        assert_refused(&run, Cause::InvalidPacket);
        assert_eq!(run.trace.commands.last(), Some(&10501), "{fault:?}");
    }
}

#[tokio::test]
async fn partial_tcp_frame_at_real_quiet_deadline_never_publishes_a_page() {
    let run = run(Plan::new(Fault::PartialBag), ReadSelection::All).await;
    assert_refused(&run, Cause::InvalidPacket);
    assert_eq!(run.actor.buffer.len(), 3);
    assert_eq!(run.trace.commands.last(), Some(&10501));
}

#[tokio::test]
async fn actual_role_activity_and_inventory_receive_epochs_invalidate_the_owned_read() {
    for fault in [Fault::Role, Fault::Activity, Fault::Inventory] {
        let run = run(Plan::new(fault), ReadSelection::All).await;
        assert_refused(&run, Cause::ScopeChanged);
        assert_eq!(run.trace.commands.last(), Some(&10501), "{fault:?}");
        if fault == Fault::Activity {
            assert_eq!(run.actor.activity_epoch.load(Ordering::SeqCst), 1);
        }
        if fault == Fault::Inventory {
            assert_eq!(run.actor.inventory_epoch.load(Ordering::SeqCst), 1);
        }
    }
}

#[tokio::test]
async fn local_epoch_changes_without_wire_notifications_are_sampled_at_owned_boundaries() {
    for fault in [Fault::LocalInventory, Fault::LocalActivity] {
        let run = run(Plan::new(fault), ReadSelection::All).await;
        assert_refused(&run, Cause::ScopeChanged);
        assert_eq!(run.trace.commands.last(), Some(&10501), "{fault:?}");
    }
}

#[tokio::test]
async fn malformed_native_activity_notice_cannot_leave_earlier_pass_state_usable() {
    let run = run(Plan::new(Fault::MalformedActivity), ReadSelection::All).await;
    assert_refused(&run, Cause::InvalidPacket);
    assert_eq!(run.actor.activity_epoch.load(Ordering::SeqCst), 0);
    assert_eq!(run.trace.commands.last(), Some(&10501));
}

#[tokio::test]
async fn malformed_full_asset_reply_uses_original_invalid_packet_close_semantics() {
    let run = run(Plan::new(Fault::MalformedAssets), ReadSelection::All).await;
    assert_refused(&run, Cause::InvalidPacket);
    assert!(!run.trace.commands.contains(&10500));
}

#[tokio::test]
async fn request_cancellation_and_actor_stop_abort_an_open_native_collection() {
    for fault in [Fault::Cancel, Fault::Stop] {
        let run = run(Plan::new(fault), ReadSelection::All).await;
        assert_refused(&run, Cause::Cancelled);
        assert_eq!(run.trace.commands.last(), Some(&10501), "{fault:?}");
    }
}

#[tokio::test]
async fn eof_after_an_actual_owned_send_never_becomes_a_complete_resource_snapshot() {
    let run = run(Plan::new(Fault::Eof), ReadSelection::All).await;
    assert_refused(&run, Cause::Disconnected);
    assert_eq!(run.trace.commands.last(), Some(&10500));
}

#[tokio::test]
async fn native_server_close_keeps_original_early_close_and_invalidates_pass_tracker() {
    let run = run(Plan::new(Fault::ServerClose), ReadSelection::All).await;
    assert_refused(&run, Cause::Disconnected);
    assert_eq!(run.trace.commands.last(), Some(&10501));
    assert_eq!(
        run.session.close_diagnostic().unwrap().reason,
        CloseReason::ServerClosed
    );
}

#[tokio::test]
async fn real_fixed_read_timeout_has_no_retry_no_owner_and_no_mutation() {
    let started = ReceiptInstant::now();
    let run = run(Plan::new(Fault::StateTimeout), ReadSelection::All).await;
    assert_refused(&run, Cause::Timeout);
    assert!(started.elapsed() >= Duration::from_secs(6));
    assert_eq!(run.trace.commands, [24952]);
}

#[tokio::test]
async fn real_twenty_second_bag_timeout_aborts_ownership_without_fabricating_a_page() {
    let started = ReceiptInstant::now();
    let run = run(Plan::new(Fault::BagTimeout), ReadSelection::All).await;
    assert_refused(&run, Cause::Timeout);
    assert!(started.elapsed() >= Duration::from_secs(20));
    assert_eq!(run.trace.commands.last(), Some(&10500));
    assert_eq!(
        run.trace
            .commands
            .iter()
            .filter(|command| **command == 10500)
            .count(),
        1
    );
}

#[tokio::test]
async fn abandoning_the_actual_read_future_invalidates_and_aborts_its_unique_owner() {
    let Fixture {
        session: _session,
        mut actor,
        peer,
        scope,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    let server = driver(
        peer,
        Plan::new(Fault::None),
        cancel.clone(),
        actor.stop.clone(),
        actor.inventory_epoch.clone(),
        actor.activity_epoch.clone(),
    );
    {
        let pending = actor.observe_battlepass(&scope, ReadSelection::All, &cancel);
        tokio::pin!(pending);
        tokio::select! {
            result = &mut pending => panic!("read unexpectedly completed: {result:?}"),
            _ = server.page_started.notified() => (),
            _ = tokio::time::sleep(WAIT) => panic!("owned page was never sent"),
        }
    }
    assert!(actor.pass_read.check().is_err());
    assert_eq!(
        actor
            .observe_battlepass(&scope, ReadSelection::All, &cancel)
            .await
            .unwrap_err()
            .cause,
        Cause::ScopeChanged
    );
    let (trace, _peer) = server.finish().await;
    assert_eq!(trace.commands.last(), Some(&10500));
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|command| **command == 10500)
            .count(),
        1
    );
}

#[tokio::test]
async fn coalesced_late_changes_on_the_fourth_page_cannot_slip_into_publication() {
    for fault in [Fault::FinalState, Fault::FinalAssets, Fault::FinalBag] {
        let run = run(Plan::new(fault), ReadSelection::All).await;
        assert_refused(&run, Cause::ScopeChanged);
        assert_eq!(
            run.trace.commands,
            expected(ReadSelection::All),
            "{fault:?}"
        );
    }
}

#[tokio::test]
async fn final_currentness_check_drains_ready_late_state_assets_and_bag_from_the_socket() {
    for bytes in [
        frame(29620, state(29620)),
        frame(10302, assets(5000)),
        supplement(10501, 1),
    ] {
        let mut run = run(Plan::new(Fault::None), ReadSelection::All).await;
        let observation = run.result.as_ref().unwrap();
        let before = run.actor.sequence;
        run.peer.write_all(&bytes).await.unwrap();
        tokio::time::timeout(WAIT, run.actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            run.actor.pass_check_observation(observation, &run.cancel),
            Err(Cause::ScopeChanged)
        );
        assert!(run.actor.sequence > before);
        assert_eq!(run.trace.commands, expected(ReadSelection::All));
    }
}

#[tokio::test]
async fn final_currentness_drain_rejects_partial_tcp_input_instead_of_reusing_empty_buffer_flag() {
    let mut run = run(Plan::new(Fault::None), ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    assert!(run.actor.buffer.is_empty());
    run.peer.write_all(&[0, 0, 0]).await.unwrap();
    tokio::time::timeout(WAIT, run.actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        run.actor.pass_check_observation(observation, &run.cancel),
        Err(Cause::ScopeChanged)
    );
    assert_eq!(run.actor.buffer.len(), 3);
}

#[tokio::test]
async fn unrelated_native_traffic_and_identical_partial_assets_do_not_retimestamp_a_snapshot() {
    let mut run = run(Plan::new(Fault::None), ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    let old_cursor = observation.native().actor_cursor();
    let received = observation.state(29620).unwrap().observed_at();
    let mut bytes = frame(12741, json!({"msg":"unrelated fixture notice"}));
    bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":5000}]})));
    push(&mut run.actor, &mut run.peer, &bytes).await.unwrap();
    run.actor
        .pass_check_observation(observation, &run.cancel)
        .unwrap();
    assert!(run.actor.sequence > old_cursor);
    assert_eq!(observation.native().actor_cursor(), old_cursor);
    assert_eq!(observation.state(29620).unwrap().observed_at(), received);
}

#[tokio::test]
async fn observation_from_another_real_actor_is_rejected_before_any_followup_send() {
    let first = run(Plan::new(Fault::None), ReadSelection::All).await;
    let observation = first.result.as_ref().unwrap();
    let mut second = fixture(&frame(10350, holiday(10))).await;
    assert_eq!(
        second
            .actor
            .pass_check_observation(observation, &second.cancel),
        Err(Cause::ScopeChanged)
    );
    let mut byte = [0];
    assert!(
        tokio::time::timeout(Duration::from_millis(30), second.peer.read(&mut byte))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn cancelled_foreign_scope_and_aged_initial_clock_refuse_before_any_native_query() {
    for fault in ["cancel", "scope", "clock"] {
        let mut f = fixture(&frame(10350, holiday(10))).await;
        if fault == "cancel" {
            f.cancel.cancel();
        }
        if fault == "scope" {
            let other = crate::login::gateway::Role {
                rid: 8,
                server_id: "ns_300".into(),
                name: "Other".into(),
                level: 80,
            };
            f.scope = RunScope::new(&f.session, &other, NOW).unwrap();
        }
        if fault == "clock" {
            f.actor
                .native_clock
                .as_mut()
                .unwrap()
                .age_for_test(Duration::from_secs(11));
        }
        let run = run_from(f, Plan::new(Fault::None), ReadSelection::All).await;
        assert_eq!(
            run.result.as_ref().unwrap_err().cause,
            if fault == "cancel" {
                Cause::Cancelled
            } else {
                Cause::ScopeChanged
            }
        );
        assert!(run.trace.commands.is_empty(), "{fault}");
    }
}

#[tokio::test]
async fn observed_server_day_change_is_rejected_by_actual_final_scope_checks() {
    let mut run = run(Plan::new(Fault::None), ReadSelection::All).await;
    let observation = run.result.as_ref().unwrap();
    push(
        &mut run.actor,
        &mut run.peer,
        &frame(1199, json!({"time":NOW + 86400})),
    )
    .await
    .unwrap();
    assert_eq!(
        run.actor.pass_check_observation(observation, &run.cancel),
        Err(Cause::ScopeChanged)
    );
    assert_eq!(run.trace.commands, expected(ReadSelection::All));
}

#[tokio::test]
async fn preexisting_cached_state_cannot_satisfy_a_new_owned_read_when_no_reply_arrives() {
    let mut initial = frame(10350, holiday(10));
    initial.extend(frame(29620, state(29620)));
    let f = fixture(&initial).await;
    assert!(f.actor.cache.iter().any(|packet| packet.command == 29620));
    let run = run_from(f, Plan::new(Fault::StateTimeout), ReadSelection::MemeOnly).await;
    assert_refused(&run, Cause::Timeout);
    assert_eq!(run.trace.commands, [29620]);
    assert!(!run.trace.commands.contains(&10300));
}

async fn unpublished_native_pages(
    actor: &mut Actor,
    scope: &RunScope,
    cancel: &CancellationToken,
) -> (ReadContext, CollectionOwner) {
    let mut context = actor.pass_context(scope, cancel).unwrap();
    let state = actor
        .pass_fixed_read(&context, 29620, cancel)
        .await
        .unwrap();
    context.selected_states.push((29620, state.sequence));
    actor
        .pass_fixed_read(&context, 10300, cancel)
        .await
        .unwrap();
    actor.pass_checkpoint(&context, cancel).await.unwrap();
    let stamp = actor.pass_stamp();
    let owner = actor
        .pass_read
        .tracker()
        .unwrap()
        .begin_resources(stamp)
        .unwrap();
    for command in 10500..=10503 {
        actor
            .pass_owned_bag(&context, &owner, command, cancel)
            .await
            .unwrap();
    }
    (context, owner)
}

#[tokio::test]
async fn ready_input_after_four_actual_page_returns_is_drained_before_resource_publication() {
    // Reach the real prepublication boundary without adding a production test hook.
    for bytes in [
        frame(29620, state(29620)),
        frame(10302, assets(5000)),
        supplement(10501, 1),
        vec![0, 0, 0],
    ] {
        let Fixture {
            session: _session,
            mut actor,
            peer,
            scope,
            cancel,
        } = fixture(&frame(10350, holiday(10))).await;
        let server = driver(
            peer,
            Plan::new(Fault::None),
            cancel.clone(),
            actor.stop.clone(),
            actor.inventory_epoch.clone(),
            actor.activity_epoch.clone(),
        );
        let (context, owner) = unpublished_native_pages(&mut actor, &scope, &cancel).await;
        let (trace, mut peer) = server.finish().await;
        assert_eq!(trace.commands, expected(ReadSelection::MemeOnly));
        let before = actor.sequence;
        {
            let read = OwnedRead {
                actor: &mut actor,
                owner: Some(owner),
            };
            peer.write_all(&bytes).await.unwrap();
            tokio::time::timeout(WAIT, read.actor.stream.readable())
                .await
                .unwrap()
                .unwrap();
            let publication = match read.actor.pass_checkpoint(&context, &cancel).await {
                Err(error) => Err(error.cause),
                Ok(_) => {
                    let stamp = read.actor.pass_stamp();
                    let codec = read.actor.codec.clone();
                    read.actor
                        .pass_read
                        .tracker()
                        .unwrap()
                        .finish_resources(&codec, read.owner.as_ref().unwrap(), stamp)
                        .map_err(|error| observation_cause(&error))
                }
            };
            assert_eq!(publication.unwrap_err(), Cause::ScopeChanged);
            if bytes.len() > 3 {
                assert!(read.actor.sequence > before);
            } else {
                assert_eq!(read.actor.buffer.len(), 3);
            }
        }
        assert!(actor.pass_read.check().is_err());
    }
}

#[tokio::test]
async fn final_currentness_uses_fresh_local_epochs_and_cancellation_without_any_send() {
    for fault in ["inventory", "activity", "cancel"] {
        let mut run = run(Plan::new(Fault::None), ReadSelection::All).await;
        let observation = run.result.as_ref().unwrap();
        match fault {
            "inventory" => {
                run.actor.inventory_epoch.fetch_add(1, Ordering::SeqCst);
            }
            "activity" => {
                run.actor.activity_epoch.fetch_add(1, Ordering::SeqCst);
            }
            "cancel" => run.cancel.cancel(),
            _ => unreachable!(),
        }
        assert_eq!(
            run.actor.pass_check_observation(observation, &run.cancel),
            Err(if fault == "cancel" {
                Cause::Cancelled
            } else {
                Cause::ScopeChanged
            })
        );
        assert_eq!(run.trace.commands, expected(ReadSelection::All), "{fault}");
    }
}

#[tokio::test]
async fn an_admitted_read_refreshes_an_aged_clock_through_the_real_fixed_clock_path() {
    let Fixture {
        session: _session,
        mut actor,
        peer,
        scope,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    let context = actor.pass_context(&scope, &cancel).unwrap();
    let old_clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap()
        .sequence();
    actor
        .native_clock
        .as_mut()
        .unwrap()
        .age_for_test(Duration::from_secs(11));
    let server = driver(
        peer,
        Plan::new(Fault::None),
        cancel.clone(),
        actor.stop.clone(),
        actor.inventory_epoch.clone(),
        actor.activity_epoch.clone(),
    );
    let guard = actor.pass_checkpoint(&context, &cancel).await.unwrap();
    assert_eq!(
        guard.service_day(),
        crate::spending::server_day(NOW).unwrap()
    );
    assert!(
        actor
            .native_clock
            .as_ref()
            .unwrap()
            .observation(actor.session_nonce)
            .unwrap()
            .sequence()
            > old_clock
    );
    let observation = actor
        .observe_battlepass(&scope, ReadSelection::MemeOnly, &cancel)
        .await
        .unwrap();
    assert_eq!(
        observation.clock().sequence(),
        actor.clock_sequence.load(Ordering::SeqCst)
    );
    let (trace, _peer) = server.finish().await;
    let mut commands = vec![1199];
    commands.extend(expected(ReadSelection::MemeOnly));
    assert_eq!(trace.commands, commands);
}

#[path = "pass_actor_receipt_tests.rs"]
pub(crate) mod receipts;
