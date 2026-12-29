use super::*;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    codec::{self, Field},
    economic_callers::ExecutionAdmission,
    login::{
        gateway::Role, service::stonedun_read_admission::fixture::{self as selected, Authority},
        Channel,
    },
    settings::Store,
    stonedun::StonedunCommand,
};
use std::{fs, path::PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: u32 = 1793621877;
const WAIT: Duration = Duration::from_secs(12);

thread_local! {
    static FINAL_ADMISSION: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn final_admission_boundary() {
    let hook = FINAL_ADMISSION.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook { hook(); }
}

struct FinalBoundary;
impl Drop for FinalBoundary {
    fn drop(&mut self) { FINAL_ADMISSION.with(|slot| { slot.borrow_mut().take(); }); }
}
fn final_boundary(hook: impl FnOnce() + 'static) -> FinalBoundary {
    FINAL_ADMISSION.with(|slot| {
        assert!(slot.borrow_mut().replace(Box::new(hook)).is_none());
    });
    FinalBoundary
}

fn defaults(fields: &[Field]) -> Value {
    fields.iter().map(|field| {
        (field.name.clone(), match field.kind.as_str() {
            "string" => json!(""),
            "array" => json!([]),
            _ => json!(0),
        })
    }).collect()
}

fn frame(command: u16, patch: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let mut value = defaults(fields);
    value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    codec::frame(command, &codec::encode_fields(fields, &value, 0).unwrap()).unwrap()
}

fn role(vip: u32, maximum: u32) -> Vec<u8> {
    frame(10301, json!({
        "rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,
        "vip_lev":vip,"power":1,"max_power":maximum
    }))
}

fn wallet(gold: u32) -> Vec<u8> {
    frame(10302, json!({"lev":80,"gold":gold,"red_gold":0,"coin":5000,"activity":1}))
}

fn dungeon(sweep: bool) -> Value {
    json!({
        "list":(1..=6).map(|kind| json!({"type":kind,"day_num":0})).collect::<Vec<_>>(),
        "pass_list":if sweep { vec![json!({"id":101})] } else { vec![] }
    })
}

fn options() -> Value {
    json!({
        "star_full":false,"clear_free":true,"sweep":true,"do_challenge":true,
        "max_sweep":1,"dun_id":1,"dry_run":false,"wait_seconds":60,"types":[1],
        "future":{"kept":[1,2,3]}
    })
}

async fn request(peer: &mut TcpStream) -> (u16, Vec<u8>) {
    loop {
        let size = tokio::time::timeout(WAIT, peer.read_u32()).await.unwrap().unwrap() as usize;
        assert!((2..=65536).contains(&size));
        let command = peer.read_u16().await.unwrap();
        let mut body = vec![0; size - 2];
        peer.read_exact(&mut body).await.unwrap();
        if command == 1197 {
            let codec = Codec::bundled().unwrap();
            let mut used = 0;
            codec::decode_fields(
                &codec.schema.send["1197"], &body, &mut used, 0,
            ).unwrap();
            assert_eq!(used, body.len());
            continue;
        }
        assert!(matches!(command, 1199 | 10300 | 13030 | 20030));
        assert!(body.is_empty(), "the fixed read must encode an empty native body");
        return (command, body);
    }
}

#[derive(Clone, Copy)]
enum Fault {
    None,
    MissingKind,
    MalformedPower,
    LatestRolePower,
    ForeignRole,
    ChangedState,
    PartialFinal,
    EofInitial,
    MissingNewWallet,
    WalletUpdates,
    InvalidWalletUpdate,
    ClockRollback,
    ClockOtherDay,
    ClockDrainPair,
    BusyAfterIdle,
    InvalidCombatAfterIdle,
    EditSource { at: usize, account: bool },
    ExpireDeadline,
}

async fn serve(
    peer: &mut TcpStream, sweep: bool, fault: Fault, source: PathBuf, accounts: PathBuf,
    native_started: Instant,
) -> Vec<u16> {
    let order: &[u16] = if sweep { &[1199,10300,13030,1199] } else { &[1199,10300,13030,20030,1199] };
    let mut seen = Vec::new();
    for (index, command) in order.iter().enumerate() {
        assert_eq!(request(peer).await.0, *command);
        seen.push(*command);
        if let Fault::EditSource { at, account } = fault {
            if at == index {
                let path = if account { accounts.clone() } else { source.join("task_params.json") };
                let mut bytes = fs::read(&path).unwrap();
                bytes.push(b' ');
                fs::write(path, bytes).unwrap();
            }
        }
        if matches!(fault, Fault::ExpireDeadline) && index == 0 {
            tokio::time::sleep(Duration::from_millis(1100)).await;
            return seen;
        }
        let mut bytes = match *command {
            1199 => frame(1199, json!({"time":NOW + native_started.elapsed().as_secs() as u32})),
            10300 => {
                let mut bytes = role(13, 1_000_000);
                if !matches!(fault, Fault::EofInitial | Fault::MissingNewWallet) {
                    bytes.extend(wallet(10_000));
                }
                bytes
            }
            13030 => {
                let mut state = dungeon(sweep);
                if matches!(fault, Fault::MissingKind) {
                    state["list"].as_array_mut().unwrap().retain(|row| row["type"] != 6);
                }
                frame(13030, state)
            }
            20030 => frame(20030, json!({"is_in_combat":0})),
            _ => unreachable!(),
        };
        if *command == 10300 && matches!(fault, Fault::MalformedPower) {
            // Native10306 requires two uint32 fields; this newest frame is incomplete.
            bytes.extend(codec::frame(10306, &[0,0,0,1]).unwrap());
        }
        if *command == 10300 && matches!(fault, Fault::ClockDrainPair) {
            bytes.extend(frame(1199, json!({"time":NOW + 100})));
            bytes.extend(frame(1199, json!({"time":NOW})));
        }
        if *command == 13030 && matches!(fault, Fault::WalletUpdates) {
            bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":9970}]})));
            bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":10020}]})));
        }
        if *command == 13030 && matches!(fault, Fault::InvalidWalletUpdate) {
            bytes.extend(frame(10305, json!({"assets":[
                {"label":3,"val":9999},{"label":3,"val":10000}
            ]})));
        }
        if *command == 20030 && matches!(fault, Fault::BusyAfterIdle) {
            bytes.extend(frame(20030, json!({"is_in_combat":1})));
        }
        if *command == 20030 && matches!(fault, Fault::InvalidCombatAfterIdle) {
            bytes.extend(frame(20030, json!({"is_in_combat":2})));
        }
        if index + 1 == order.len() {
            match fault {
                Fault::LatestRolePower => {
                    bytes.extend(role(9, 1_000_000));
                    bytes.extend(frame(10306, json!({"power":500,"max_power":500})));
                }
                Fault::ForeignRole => bytes.extend(frame(10301, json!({
                    "rid":8,"srv_id":"ns_300","name":"Fixture","lev":80,
                    "vip_lev":13,"power":1,"max_power":1_000_000
                }))),
                Fault::ChangedState => {
                    let mut state = dungeon(sweep);
                    state["list"][0]["day_num"] = json!(1);
                    bytes.extend(frame(13030, state));
                }
                Fault::PartialFinal => bytes.extend([0,0]),
                Fault::ClockRollback => bytes = frame(1199, json!({"time":NOW - 1})),
                Fault::ClockOtherDay => bytes = frame(1199, json!({"time":NOW + 86400})),
                _ => {}
            }
        }
        peer.write_all(&bytes).await.unwrap();
        if *command == 10300 && matches!(fault, Fault::EofInitial | Fault::MissingNewWallet) {
            peer.shutdown().await.unwrap();
            return seen;
        }
        if let Fault::EditSource { at, .. } = fault {
            if at == index { return seen; }
        }
        if *command == 10300 && matches!(fault, Fault::MalformedPower | Fault::ClockDrainPair)
            || *command == 13030 && matches!(fault, Fault::MissingKind)
            || *command == 20030 && matches!(fault, Fault::InvalidCombatAfterIdle)
        {
            return seen;
        }
    }
    seen
}

struct Fixture {
    session: Session,
    actor: Actor,
    peer: TcpStream,
    authority: Authority,
    source: PathBuf,
    account_path: PathBuf,
    constraints: Constraints,
    _store: Store,
    native_started: Instant,
    root: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self { Self::with_options(options()).await }

    async fn with_options(options: Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),
            serde_json::to_vec(&json!({"stonedun":options})).unwrap()).unwrap();
        fs::write(source.join("unattended_settings.json"),
            serde_json::to_vec(&crate::care::defaults()).unwrap()).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        let execution = ExecutionAdmission::load(
            &store, saved.revision.as_deref(), &root.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let account_path = root.path().join("accounts.json");
        let accounts = AccountStore::new(account_path.clone());
        let mut account = NewAccount::temporary("read05".into(), "temporary-secret".into(), Channel::Gjx);
        account.binding = Some(Binding { rid:7,server_id:"ns_300".into(),name:"Fixture".into() });
        let saved_accounts = accounts.add(None, account).unwrap();
        let id = saved_accounts.accounts[0].id.clone();
        let guard = accounts.select_batch(saved_accounts.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap().guard_for(&id).unwrap().unwrap();
        let (session, mut actor, mut peer, scope, _) =
            super::super::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(600);
        peer.write_all(&role(13, 1_000_000)).await.unwrap();
        tokio::time::timeout(WAIT, actor.stream.readable()).await.unwrap().unwrap();
        actor.drain_scope_input().unwrap();
        let role = Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 };
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let constraints = Constraints::role_day();
        let authority = selected::selected(
            &root.path().join("leases"), execution, guard, "read05", &role,
            selected::SelectedContext { session: &session, scope: &scope, clock: &clock, constraints: &constraints },
        );
        Self {
            session, actor, peer, authority, source, account_path, constraints,
            _store:store, native_started, root,
        }
    }

    async fn run(&mut self, sweep: bool, fault: Fault) -> (Result<BeforeRead, Error>, Vec<u16>) {
        let (reply, receive) = oneshot::channel();
        let message = ReadMessage {
            admission:self.authority.admission.clone(), cancel:self.authority.cancel.clone(), reply,
        };
        let work = self.actor.stonedun_before_message(message);
        let server = serve(
            &mut self.peer, sweep, fault, self.source.clone(), self.account_path.clone(),
            self.native_started,
        );
        let (_, seen) = tokio::join!(work, server);
        let result = receive.await.unwrap();
        self.no_business_files();
        (result, seen)
    }

    fn no_business_files(&self) {
        for name in ["diamond_spending.sqlite3","free-rewards-v1.sqlite3"] {
            assert!(!self.root.path().join(name).exists());
            assert!(!self.source.join(name).exists());
        }
        if let Some(window) = &self.actor.stonedun_reads.window {
            assert!(window.sends.iter().all(|sent| matches!(sent.command, 1199 | 10300 | 13030 | 20030)));
        }
    }

    async fn push_one(&mut self, bytes: Vec<u8>) {
        let input = self.actor.stonedun_reads.input_counter();
        let read = read_observed_packet(
            &mut self.actor.stream, &mut self.actor.buffer, &self.actor.codec,
            &mut self.actor.sequence, &input,
        );
        let (sent, packet) = tokio::join!(self.peer.write_all(&bytes), read);
        sent.unwrap();
        self.actor.remember(packet.unwrap()).unwrap();
    }
}

#[tokio::test]
async fn read05_actual_actor_fixed_order_new_full_wallet_stats_and_challenge_idle() {
    let mut fixture = Fixture::new().await;
    let (observed, seen) = fixture.run(false, Fault::None).await;
    let observed = observed.unwrap();
    observed.check_current(&fixture.session).unwrap();
    assert_eq!(seen, vec![1199,10300,13030,20030,1199]);
    assert_eq!(observed.stats().level(), 80);
    assert_eq!(observed.stats().vip(), 13);
    assert_eq!(observed.stats().max_power(), 1_000_000);
    assert_eq!((observed.wallet().gold(), observed.wallet().red_gold(), observed.wallet().coin()),
        (10000,0,5000));
    assert_eq!(observed.state().used(6), Some(0));
    let Some(StonedunNext::Proposal(proposal)) = observed.proposal(1) else { panic!("challenge missing") };
    assert_eq!(proposal.command(), StonedunCommand::Challenge);
    assert_eq!(proposal.stage().id(), 101);
    assert_eq!(observed.native_timestamp(),
        observed.0.final_clock_packet.data.as_ref().unwrap()["time"].as_i64().unwrap());
    assert_eq!(observed.0.admission.options().saved_values()["future"], json!({"kept":[1,2,3]}));
    assert!(observed.same_owner(&observed.clone()));
    assert!(observed.0.frames.first().unwrap().packet.sequence < observed.wallet().baseline_sequence());
    assert_eq!(observed.0.frames.last().unwrap().packet.sequence, observed.cursor());
    for query in &observed.0.queries {
        assert!(query.outbound.body.is_empty());
        assert!(query.outbound.wire.ends_with(&codec::frame(query.outbound.command, &[]).unwrap()));
        for response in &query.responses {
            fixture.actor.stonedun_reads.require_original(response).unwrap();
        }
    }
    assert_eq!(observed.evidence()["grantsNativeAction"], false);
    assert_eq!(observed.evidence()["finalResourcesEstablished"], false);
}

#[tokio::test]
async fn read05_sweep_and_nonconsuming_observations_do_not_send_combat_or_actions() {
    let mut fixture = Fixture::new().await;
    let (observed, seen) = fixture.run(true, Fault::None).await;
    let observed = observed.unwrap();
    assert_eq!(seen, vec![1199,10300,13030,1199]);
    let Some(StonedunNext::Proposal(proposal)) = observed.proposal(1) else { panic!("sweep missing") };
    assert_eq!(proposal.command(), StonedunCommand::Sweep);
    let mut nonconsuming = options();
    nonconsuming["dry_run"] = json!(true);
    let mut fixture = Fixture::with_options(nonconsuming).await;
    let (observed, seen) = fixture.run(true, Fault::None).await;
    let observed = observed.unwrap();
    assert_eq!(seen, vec![1199,10300,13030,1199]);
    assert!(matches!(observed.proposal(1), Some(StonedunNext::Idle(_))));
}

#[tokio::test]
async fn read05_foreign_actor_same_nonce_and_packet_arc_splices_cannot_be_current() {
    let mut first = Fixture::new().await;
    let observed = first.run(false, Fault::None).await.0.unwrap();
    let mut second = Fixture::new().await;
    assert!(observed.check_current(&second.session).is_err());
    // Equal private numeric nonce still does not equal the original Actor/diagnostic Arc.
    second.session.session_nonce = first.session.session_nonce;
    assert!(observed.check_current(&second.session).is_err());
    let packet = &observed.0.queries[1].responses[0];
    let mut copied = packet.clone();
    copied.body = copied.body.to_vec().into();
    copied.tail = copied.tail.to_vec().into();
    assert_eq!(copied.data, packet.data);
    assert!(first.actor.stonedun_reads.require_original(&copied).is_err());
    assert!(second.actor.stonedun_reads.require_original(packet).is_err());
    let mut queries = observed.0.queries.clone();
    queries[1].owner = queries[0].owner.clone();
    assert!(first.actor.stonedun_reads.check_queries(
        &first.authority.admission, &queries, true,
    ).is_err());
}

#[tokio::test]
async fn read05_replayed_before_fails_after_a_new_original_queued_read() {
    let mut fixture = Fixture::new().await;
    let first = fixture.run(false, Fault::None).await.0.unwrap();
    let second = fixture.run(false, Fault::None).await.0.unwrap();
    assert!(!first.same_owner(&second));
    assert!(first.check_current(&fixture.session).is_err());
    second.check_current(&fixture.session).unwrap();
}

#[tokio::test]
async fn read05_queued_cancel_closed_reply_and_original_generation_change_send_nothing() {
    for mode in 0..4 {
        let mut fixture = Fixture::new().await;
        let (reply, receive) = oneshot::channel();
        fixture.session.messages.send(Message::StonedunBefore(Box::new(ReadMessage {
            admission:fixture.authority.admission.clone(),
            cancel:fixture.authority.cancel.clone(), reply,
        }))).await.unwrap();
        match mode {
            0 => fixture.authority.cancel.cancel(),
            1 => fixture.authority.active.store(false, Ordering::SeqCst),
            2 => { fixture.authority.generation.fetch_add(1, Ordering::SeqCst); }
            _ => drop(receive),
        }
        let Some(Message::StonedunBefore(message)) = fixture.actor.receiver.recv().await else {
            panic!("queued original read missing")
        };
        let serial = fixture.actor.stonedun_reads.serial;
        assert!(!fixture.actor.stonedun_before_message(*message).await);
        assert_eq!(fixture.actor.stonedun_reads.serial, serial);
        assert!(tokio::time::timeout(Duration::from_millis(30), fixture.peer.read_u32()).await.is_err());
        fixture.no_business_files();
    }
}

#[tokio::test]
async fn read05_original_settings_and_account_edits_at_each_response_await_stop_the_read() {
    for account in [false, true] {
        for at in 0..5 {
            let mut fixture = Fixture::new().await;
            let (observed, seen) = fixture.run(false, Fault::EditSource { at, account }).await;
            assert!(observed.is_err());
            assert_eq!(seen.len(), at + 1);
            assert!(tokio::time::timeout(Duration::from_millis(30), fixture.peer.read_u32()).await.is_err());
        }
    }
}

#[tokio::test]
async fn read05_latest_role_vip_and_power_are_used_after_the_final_ready_drain() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::LatestRolePower).await.0.unwrap();
    assert_eq!(observed.stats().vip(), 9);
    assert_eq!(observed.stats().max_power(), 500);
    assert!(matches!(observed.proposal(1),
        Some(StonedunNext::Blocked(StonedunBlock::NoEligibleStage))));
    observed.check_current(&fixture.session).unwrap();
    let mut fixture = Fixture::new().await;
    assert!(fixture.run(false, Fault::ForeignRole).await.0.is_err());
}

#[tokio::test]
async fn read05_malformed_newest_power_never_falls_back_to_valid_full_role_or_old_push() {
    let mut fixture = Fixture::new().await;
    fixture.push_one(frame(10306, json!({"power":1,"max_power":2_000_000}))).await;
    let (observed, seen) = fixture.run(false, Fault::MalformedPower).await;
    assert!(observed.is_err());
    assert_eq!(seen, vec![1199,10300]);
    assert_eq!(fixture.actor.stonedun_reads.latest_power.as_ref().unwrap().body.len(), 4);
}

#[tokio::test]
async fn read05_missing_unlocked_kind_and_changed_state_refuse_full_before_publication() {
    for fault in [Fault::MissingKind, Fault::ChangedState] {
        let mut fixture = Fixture::new().await;
        assert!(fixture.run(false, fault).await.0.is_err());
    }
}

#[tokio::test]
async fn read05_unsolicited_old_wallet_cannot_replace_a_new_10300_wallet_response() {
    let mut fixture = Fixture::new().await;
    fixture.push_one(wallet(999_999)).await;
    assert_eq!(fixture.actor.wallet.snapshot().values().unwrap().gold().value(), 999999);
    let (observed, seen) = fixture.run(false, Fault::MissingNewWallet).await;
    assert!(observed.is_err());
    assert_eq!(seen, vec![1199,10300]);
    assert!(fixture.actor.stonedun_reads.window.as_ref().unwrap().baseline.is_none());
}

#[tokio::test]
async fn read05_wallet_updates_are_retained_individually_without_a_gross_cost_claim() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::WalletUpdates).await.0.unwrap();
    assert_eq!(observed.wallet().gold(), 10020);
    let values: Vec<_> = observed.0.frames.iter()
        .filter(|row| row.packet.command == 10305)
        .map(|row| row.packet.data.as_ref().unwrap()["assets"][0]["val"].as_u64().unwrap())
        .collect();
    assert_eq!(values, vec![9970,10020]);
    assert_eq!(observed.evidence()["finalResourcesEstablished"], false);
    let mut fixture = Fixture::new().await;
    assert!(fixture.run(false, Fault::InvalidWalletUpdate).await.0.is_err());
}

#[tokio::test]
async fn read05_partial_buffer_and_eof_never_publish_a_current_before() {
    for fault in [Fault::PartialFinal, Fault::EofInitial] {
        let mut fixture = Fixture::new().await;
        assert!(fixture.run(false, fault).await.0.is_err());
    }
}

#[tokio::test]
async fn read05_every_native_clock_in_an_earlier_drain_retains_rollback_lineage() {
    let mut fixture = Fixture::new().await;
    assert!(fixture.run(false, Fault::ClockDrainPair).await.0.is_err());
    let mut fixture = Fixture::new().await;
    let mut pair = frame(1199, json!({"time":NOW + 100}));
    pair.extend(frame(1199, json!({"time":NOW})));
    fixture.peer.write_all(&pair).await.unwrap();
    tokio::time::timeout(WAIT, fixture.actor.stream.readable()).await.unwrap().unwrap();
    let serial = fixture.actor.stonedun_reads.serial;
    let (reply, receive) = oneshot::channel();
    assert!(!fixture.actor.stonedun_before_message(ReadMessage {
        admission:fixture.authority.admission.clone(),
        cancel:fixture.authority.cancel.clone(), reply,
    }).await);
    assert!(receive.await.unwrap().is_err());
    assert_eq!(fixture.actor.stonedun_reads.serial, serial);
    assert_eq!(fixture.actor.stonedun_reads.failure, Some(Cause::ScopeChanged));
}

#[tokio::test]
async fn read05_later_busy_or_invalid_combat_cannot_reuse_an_older_idle_challenge() {
    for fault in [Fault::BusyAfterIdle, Fault::InvalidCombatAfterIdle] {
        let mut fixture = Fixture::new().await;
        assert!(fixture.run(false, fault).await.0.is_err());
    }
}

#[tokio::test]
async fn read05_original_clock_day_and_deadline_are_not_renewed_by_later_calls() {
    for fault in [Fault::ClockRollback, Fault::ClockOtherDay] {
        let mut fixture = Fixture::new().await;
        assert!(fixture.run(false, fault).await.0.is_err());
    }
    let mut original = options();
    original["wait_seconds"] = json!(1);
    let mut fixture = Fixture::with_options(original).await;
    assert!(fixture.run(false, Fault::ExpireDeadline).await.0.is_err());
}

#[tokio::test]
async fn read05_observation_freshness_expires_at_ten_seconds_without_mutation_permission() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::None).await.0.unwrap();
    tokio::time::pause();
    let sampled_at = observed.0.clock.sampled_at_for_test();
    let nine = sampled_at + Duration::from_secs(9);
    assert!(Instant::now() < nine);
    tokio::time::advance(nine.duration_since(Instant::now())).await;
    observed.check_current(&fixture.session).unwrap();
    let ten = sampled_at + Duration::from_secs(10);
    tokio::time::advance(ten.duration_since(Instant::now())).await;
    assert!(observed.check_current(&fixture.session).is_err());
    assert_eq!(observed.evidence()["grantsNativeAction"], false);
}

#[tokio::test]
async fn read05_contiguous_frame_and_byte_overflow_are_latched_without_eviction() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::None).await.0.unwrap();
    let first = fixture.actor.stonedun_reads.window.as_ref().unwrap().frames[0].packet.clone();
    for _ in 0..HISTORY_FRAMES {
        fixture.push_one(codec::frame(65000, &[]).unwrap()).await;
    }
    let window = fixture.actor.stonedun_reads.window.as_ref().unwrap();
    assert_eq!(window.frames.len(), HISTORY_FRAMES);
    assert!(state::original(&window.frames[0].packet, &first));
    assert!(fixture.actor.stonedun_reads.check().is_err());
    assert!(observed.check_current(&fixture.session).is_err());

    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::None).await.0.unwrap();
    let large = codec::frame(65000, &vec![0; MAX_BODY]).unwrap();
    fixture.push_one(large.clone()).await;
    fixture.push_one(large).await;
    let window = fixture.actor.stonedun_reads.window.as_ref().unwrap();
    assert!(window.bytes <= HISTORY_BYTES);
    assert_eq!(window.frames.iter().filter(|row| row.packet.command == 65000).count(), 1);
    assert!(fixture.actor.stonedun_reads.check().is_err());
    assert!(observed.check_current(&fixture.session).is_err());
}

#[tokio::test]
async fn read05_simulated_cursor_gap_on_actual_loopback_is_not_healed_by_newer_packets() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::None).await.0.unwrap();
    fixture.actor.sequence += 1;
    fixture.push_one(codec::frame(65000, &[]).unwrap()).await;
    assert_eq!(fixture.actor.stonedun_reads.failure, Some(Cause::ScopeChanged));
    assert!(observed.check_current(&fixture.session).is_err());
}

#[tokio::test]
async fn read05_any_later_send_receive_partial_input_or_close_invalidates_currentness() {
    for mode in 0..4 {
        let mut fixture = Fixture::new().await;
        let observed = fixture.run(false, Fault::None).await.0.unwrap();
        match mode {
            0 => fixture.push_one(codec::frame(65000, &[]).unwrap()).await,
            1 => {
                fixture.actor.send(10300, &[]).await.unwrap();
                assert_eq!(request(&mut fixture.peer).await.0, 10300);
            }
            2 => {
                fixture.peer.write_all(&[0,0]).await.unwrap();
                let input = fixture.actor.stonedun_reads.input_counter();
                let result = tokio::time::timeout(Duration::from_millis(30), read_observed_packet(
                    &mut fixture.actor.stream, &mut fixture.actor.buffer,
                    &fixture.actor.codec, &mut fixture.actor.sequence, &input,
                )).await;
                assert!(result.is_err());
                assert_eq!(fixture.actor.buffer.len(), 2);
            }
            _ => fixture.actor.stonedun_reads.close(),
        }
        assert!(observed.check_current(&fixture.session).is_err());
        fixture.no_business_files();
    }
}

#[tokio::test]
async fn read05_real_queued_session_facade_returns_only_the_original_current_observation() {
    let mut fixture = Fixture::new().await;
    let actor = fixture.actor;
    let task = tokio::spawn(actor.run());
    let (release, released) = oneshot::channel();
    let server = async {
        let seen = serve(&mut fixture.peer, false, Fault::None,
            fixture.source.clone(), fixture.account_path.clone(), fixture.native_started).await;
        let _ = released.await;
        seen
    };
    let capture = async {
        let observed = fixture.session.capture_stonedun_before(
            fixture.authority.admission.clone(), &fixture.authority.cancel,
        ).await.unwrap();
        observed.check_current(&fixture.session).unwrap();
        release.send(()).unwrap();
        fixture.session.disconnect();
        task.await.unwrap();
        assert!(observed.check_current(&fixture.session).is_err());
    };
    let (_, seen) = tokio::join!(capture, server);
    assert_eq!(seen, vec![1199,10300,13030,20030,1199]);
    assert!(!fixture.root.path().join("diamond_spending.sqlite3").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read05_terminal_source_check_cannot_hide_new_original_partial_peer_input() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::None).await.0.unwrap();
    let diagnostic = fixture.session.diagnostic.clone();
    let mut peer = fixture.peer;
    let actor = fixture.actor;
    let task = tokio::spawn(actor.run());
    let (trigger, triggered) = oneshot::channel();
    let (ready, wait_ready) = std::sync::mpsc::channel();
    let peer_task = tokio::spawn(async move {
        triggered.await.unwrap();
        peer.write_all(&[0,0]).await.unwrap();
        ready.send(()).unwrap();
        // Keep the actual peer alive while the boundary waits for original input custody.
        let _ = peer.read_u8().await;
    });
    let origin = observed.0.current.origin.clone();
    let previous = observed.0.current.input_version;
    let boundary = final_boundary(move || {
        trigger.send(()).unwrap();
        wait_ready.recv_timeout(WAIT).unwrap();
        let deadline = std::time::Instant::now() + WAIT;
        while origin.input_version.load(Ordering::SeqCst) == previous {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    });
    assert!(observed.check_current(&fixture.session).is_err());
    drop(boundary);
    assert!(diagnostic.get().is_none());
    fixture.session.disconnect();
    task.await.unwrap();
    peer_task.await.unwrap();
}

#[tokio::test]
async fn read05_terminal_source_check_rechecks_the_original_deadline_without_renewal() {
    let mut fixture = Fixture::new().await;
    let observed = fixture.run(false, Fault::None).await.0.unwrap();
    observed.check_current(&fixture.session).unwrap();
    let tightened = Instant::now() + Duration::from_secs(5);
    fixture.constraints.bound_deadline(tightened);
    let deadline = fixture.authority.admission.deadline().unwrap();
    assert_eq!(deadline, tightened);
    let sequence = observed.0.final_clock_packet.sequence;
    let reached = Arc::new(AtomicBool::new(false));
    let at_boundary = reached.clone();
    let boundary = final_boundary(move || {
        at_boundary.store(true, Ordering::SeqCst);
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining + Duration::from_millis(20));
    });
    assert!(observed.check_current(&fixture.session).is_err());
    drop(boundary);
    assert!(reached.load(Ordering::SeqCst));
    observed.0.clock.server_time(&fixture.session).unwrap();
    assert_eq!(fixture.authority.admission.deadline().unwrap(), tightened);
    assert_eq!(fixture.session.native_clock_sequence(), sequence);
    fixture.no_business_files();
}
