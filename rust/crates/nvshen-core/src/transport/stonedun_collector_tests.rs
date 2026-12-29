use super::*;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    codec::{self, Field},
    login::Channel,
    settings::Store,
    stonedun::{
        StonedunCombatState, StonedunNext, StonedunOptions, StonedunPlanner, StonedunRules,
        StonedunState, StonedunStats,
    },
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: i64 = 1793621877;
const WAIT: Duration = Duration::from_secs(12);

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

fn packet(command: u16, sequence: u64, patch: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let raw = frame(command, patch);
    let body = raw[6..].to_vec();
    let decoded = codec.decode(command, &body).unwrap();
    Packet { command, sequence, body: body.into(), data: Some(decoded.data), tail: decoded.tail.into() }
}

fn options() -> Value {
    json!({
        "star_full":false,"clear_free":true,"sweep":true,"do_challenge":true,
        "max_sweep":1,"dun_id":1,"dry_run":false
    })
}

fn before() -> Value {
    json!({
        "list":(1..=6).map(|kind| json!({"type":kind,"day_num":0})).collect::<Vec<_>>(),
        "pass_list":[]
    })
}

fn init(command: u16, combat: u16, wave: u8) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let object_fields = &fields.iter().find(|field| field.name == "objects").unwrap().fields;
    let mut own = defaults(object_fields);
    own["owner_id"] = json!(7);
    own["owner_srv_id"] = json!("ns_300");
    own["pos"] = json!(1);
    own["group"] = json!(1);
    own["hp"] = json!(18446744073709551600u64);
    own["hp_max"] = json!(18446744073709551615u64);
    own["camp_type"] = json!(-1);
    own["face_id"] = json!(-1);
    let mut values = json!({
        "combat_type":combat,"objects":[own],"current_wave":wave,"total_wave":2
    });
    if command == 20013 {
        values["action_count"] = json!(0);
    }
    frame(command, values)
}

async fn request(peer: &mut TcpStream) -> (u16, Value) {
    let size = tokio::time::timeout(WAIT, peer.read_u32()).await.unwrap().unwrap() as usize;
    assert!((2..=65536).contains(&size));
    let command = peer.read_u16().await.unwrap();
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await.unwrap();
    let codec = Codec::bundled().unwrap();
    let mut consumed = 0;
    let value = codec::decode_fields(
        &codec.schema.send[&command.to_string()], &body, &mut consumed, 0,
    ).unwrap();
    assert_eq!(consumed, body.len());
    (command, value)
}

struct Fixture {
    _source: tempfile::TempDir,
    destination: tempfile::TempDir,
    _accounts: tempfile::TempDir,
    _session: Session,
    actor: Actor,
    peer: TcpStream,
    key: AttemptKey,
    store: Store,
    account_store: AccountStore,
    account_id: String,
}

impl Fixture {
    async fn new() -> Self {
        Self::new_with_options(options()).await
    }

    async fn new_with_options(original_options: Value) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"stonedun":original_options})).unwrap()).unwrap();
        std::fs::write(source.path().join("unattended_settings.json"),
            serde_json::to_vec(&crate::care::defaults()).unwrap()).unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let original = ExecutionAdmission::load(
            &store, saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let accounts = tempfile::tempdir().unwrap();
        let account_store = AccountStore::new(accounts.path().join("accounts.json"));
        let mut account = NewAccount::temporary("battle02".into(), "fixture-secret".into(), Channel::Gjx);
        account.binding = Some(Binding { rid:7,server_id:"ns_300".into(),name:"Fixture".into() });
        let accounts_saved = account_store.add(None, account).unwrap();
        let account_id = accounts_saved.accounts[0].id.clone();
        let selection = account_store.select_batch(
            accounts_saved.revision.as_deref(), std::slice::from_ref(&account_id),
        ).unwrap();
        let account = selection.guard_for(&account_id).unwrap().unwrap();
        let (session, mut actor, mut peer, scope, _) =
            super::super::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(600);
        peer.write_all(&frame(13030, before())).await.unwrap();
        tokio::time::timeout(WAIT, actor.stream.readable()).await.unwrap().unwrap();
        actor.drain_scope_input().unwrap();
        let codec = actor.codec.clone();
        let rules = StonedunRules::bundled().unwrap();
        let state = StonedunState::from_packet(&codec, actor.cache.back().unwrap(), &rules, Some(80)).unwrap();
        let stats = StonedunStats::from_packets(&codec, &packet(10301, 1, json!({
            "rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,
            "vip_lev":0,"max_power":u32::MAX,"power":1
        })), None).unwrap();
        let idle = StonedunCombatState::from_packet(
            &codec, &packet(20030, actor.sequence, json!({"is_in_combat":0})),
        ).unwrap();
        let planner = StonedunPlanner::new(
            rules, StonedunOptions::parse_normalized(&original_options).unwrap(),
        );
        let proposal = match planner.plan_kind(&state, &stats, Some(&idle), 1, 0).unwrap() {
            StonedunNext::Proposal(value) => *value,
            other => panic!("expected challenge, got {other:?}"),
        };
        let role = Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 };
        let key = actor.stonedun_prepare_collector(
            original, account, "battle02", "gjx", &role, &scope, &proposal, &CancellationToken::new(),
        ).unwrap();
        Self {
            _source:source,destination,_accounts:accounts,_session:session,actor,peer,key,store,account_store,account_id,
        }
    }

    async fn initiation(&mut self) {
        let body = self.actor.stonedun_battle.active.as_ref().unwrap().request_body.clone();
        self.actor.send(13031, &body).await.unwrap();
        assert_eq!(request(&mut self.peer).await.0, 1197);
        let (command, body) = request(&mut self.peer).await;
        assert_eq!(command, 13031);
        assert!(body["id"].as_u64().unwrap() > 0);
    }

    async fn push(&mut self, bytes: &[u8]) {
        self.peer.write_all(bytes).await.unwrap();
        let mut remaining = bytes.to_vec();
        // Count complete native frames to drive the real Actor read/remember path.
        let mut count = 0;
        let codec = self.actor.codec.clone();
        let mut sequence = 0;
        while take_buffered_packet(&mut remaining, &codec, &mut sequence).unwrap().is_some() {
            count += 1;
        }
        assert!(remaining.is_empty());
        for _ in 0..count {
            let packet = tokio::time::timeout(WAIT, read_packet(
                &mut self.actor.stream, &mut self.actor.buffer,
                &self.actor.codec, &mut self.actor.sequence,
            )).await.unwrap().unwrap();
            self.actor.remember(packet).unwrap();
        }
    }

    async fn accepted_init(&mut self) {
        self.initiation().await;
        let mut bytes = frame(13031, json!({"code":1,"msg":""}));
        bytes.extend(init(20027, 14, 1));
        self.push(&bytes).await;
    }

    async fn control(&mut self, command: u16) {
        let trigger = self.actor.stonedun_control(&self.key).unwrap().unwrap();
        assert_eq!(trigger.command, command);
        let index = self.actor.index;
        self.actor.stonedun_send_control(trigger).await.unwrap();
        assert_eq!(self.actor.index, index);
        let (seen, body) = request(&mut self.peer).await;
        assert_eq!(seen, command);
        assert_eq!(body, json!({}));
    }

    async fn ready(&mut self) {
        self.accepted_init().await;
        self.control(20001).await;
        // This successful reply is sent only after request() received20001.
        self.push(&frame(20001, json!({"code":1,"msg":""}))).await;
    }

    fn failure(&self) -> Option<Refusal> {
        self.actor.stonedun_battle.active.as_ref().unwrap().failure
    }
}

#[tokio::test]
async fn collector02_real_tcp_coalesced_accepted_init_then_causal_ready_and_actual_win() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    assert!(f.actor.stonedun_take_battle(&f.key).unwrap().is_none());
    f.control(20001).await;
    let mut bytes = frame(20001, json!({"code":1,"msg":""}));
    bytes.extend(frame(20002, json!({"combat_type":14,"action_count":1})));
    f.push(&bytes).await;
    f.control(20019).await;
    f.push(&frame(20004, json!({"combat_type":14,"action_count":1}))).await;
    f.control(20005).await;
    let mut bytes = frame(10305, json!({"assets":[{"label":1,"val":99}]}));
    bytes.extend(frame(20006, json!({"combat_type":14,"result":1})));
    f.push(&bytes).await;
    let battle = f.actor.stonedun_take_battle(&f.key).unwrap().unwrap();
    battle.check_original(&f.actor, &f.key).unwrap();
    assert_eq!(battle.result(), 1);
    assert_eq!(battle.controls.len(), 3);
    assert_eq!(battle.evidence()["receiptCompleted"], false);
    assert!(f.actor.stonedun_take_battle(&f.key).is_err());
}

#[tokio::test]
async fn collector02_ready_success_preceding_actual_send_never_satisfies_later_ready() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    f.push(&frame(20001, json!({"code":1,"msg":""}))).await;
    assert_eq!(f.failure(), Some(Refusal::Ready));
    assert!(f.actor.stonedun_control(&f.key).is_err());
}

#[tokio::test]
async fn collector02_negative_ready_cannot_be_hidden_by_coalesced_win() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    f.control(20001).await;
    let mut bytes = frame(20001, json!({"code":0,"msg":"refused"}));
    bytes.extend(frame(20006, json!({"combat_type":14,"result":1})));
    f.push(&bytes).await;
    assert_eq!(f.failure(), Some(Refusal::Ready));
    assert!(f.actor.stonedun_take_battle(&f.key).is_err());
}

#[tokio::test]
async fn collector02_duplicate_ready_after_valid_reply_poisoned_before_result() {
    let mut f = Fixture::new().await;
    f.ready().await;
    let mut bytes = frame(20001, json!({"code":1,"msg":""}));
    bytes.extend(frame(20006, json!({"combat_type":14,"result":1})));
    f.push(&bytes).await;
    assert_eq!(f.failure(), Some(Refusal::Ready));
}

#[tokio::test]
async fn collector02_empty_round_needs_no_invented_skill_turn() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.push(&frame(20002, json!({"combat_type":14,"action_count":9,"skill_plays":[]}))).await;
    f.control(20019).await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.actor.stonedun_take_battle(&f.key).unwrap().unwrap().result(), 1);
}

#[tokio::test]
async fn collector02_result_zero_and_two_preserve_distinct_non_wins() {
    for result in [0, 2] {
        let mut f = Fixture::new().await;
        f.ready().await;
        f.push(&frame(20006, json!({"combat_type":14,"result":result}))).await;
        assert_eq!(f.actor.stonedun_take_battle(&f.key).unwrap().unwrap().result(), result);
    }
}

#[tokio::test]
async fn collector02_wrong_combat_and_replay_do_not_offer_or_settle() {
    let mut f = Fixture::new().await;
    f.ready().await;
    for combat in [11, 30, 1014] {
        let mut bytes = frame(20002, json!({"combat_type":combat,"action_count":1}));
        bytes.extend(frame(20006, json!({"combat_type":combat,"result":1})));
        f.push(&bytes).await;
        assert!(f.actor.stonedun_control(&f.key).unwrap().is_none());
        assert!(f.actor.stonedun_take_battle(&f.key).unwrap().is_none());
    }
    assert_eq!(f.failure(), None);
}

#[tokio::test]
async fn collector02_ack_only_and_counter_only_are_not_result() {
    let mut f = Fixture::new().await;
    f.initiation().await;
    let mut bytes = frame(13031, json!({"code":1,"msg":""}));
    bytes.extend(frame(13030, json!({
        "list":[{"type":1,"day_num":1}],"pass_list":[{"id":101}]
    })));
    f.push(&bytes).await;
    assert!(f.actor.stonedun_take_battle(&f.key).unwrap().is_none());
}

#[tokio::test]
async fn collector02_ack_loss_cannot_be_replaced_by_playback_or_counters() {
    let mut f = Fixture::new().await;
    f.initiation().await;
    f.push(&init(20027, 14, 1)).await;
    assert_eq!(f.failure(), None);
    assert!(f.actor.stonedun_control(&f.key).unwrap().is_none());
    assert!(f.actor.stonedun_take_battle(&f.key).unwrap().is_none());
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().ack.is_none());
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().controls.is_empty());
    f.actor.stonedun_battle.active.as_mut().unwrap().deadline = Instant::now();
    assert!(f.actor.stonedun_control(&f.key).is_err());
}

#[tokio::test]
async fn collector03_original_init_before_ack_is_retained_without_premature_control() {
    let mut f = Fixture::new().await;
    f.initiation().await;
    f.push(&init(20027, 14, 1)).await;
    let early = f.actor.stonedun_battle.active.as_ref().unwrap().before_ack[0].clone();
    assert_eq!(f.failure(), None);
    assert!(f.actor.stonedun_control(&f.key).unwrap().is_none());
    assert!(f.actor.stonedun_take_battle(&f.key).unwrap().is_none());
    f.push(&frame(13031, json!({"code":1,"msg":""}))).await;
    assert_eq!(f.failure(), None);
    let state = f.actor.stonedun_battle.active.as_ref().unwrap();
    assert!(state.before_ack.is_empty());
    assert!(same_packet(state.initialization.as_ref().unwrap(), &early));
    f.control(20001).await;
    f.push(&frame(20001, json!({"code":1,"msg":""}))).await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.actor.stonedun_take_battle(&f.key).unwrap().unwrap().result(), 1);
}

#[tokio::test]
async fn collector03_advanced_protected_row_is_not_replaced_by_public_projection() {
    let mut original = options();
    original["types"] = json!([1]);
    original["wait_seconds"] = json!(12);
    original["future_diagnostic"] = json!({"retained":true});
    let mut f = Fixture::new_with_options(original).await;
    let saved = &f.actor.stonedun_battle.active.as_ref().unwrap().source.saved;
    assert_eq!(saved.options().selected_kinds(), vec![1]);
    assert_eq!(saved.options().wait_seconds(), 12);
    assert_eq!(saved.options().saved_values()["future_diagnostic"], json!({"retained":true}));
    f.ready().await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.actor.stonedun_take_battle(&f.key).unwrap().unwrap().result(), 1);
}

#[tokio::test]
async fn collector03_original_actor_stop_refuses_even_fixed_refresh_reads() {
    let mut f = Fixture::new().await;
    f.actor.stop.cancel();
    let error = f.actor.send(1199, &[]).await.unwrap_err();
    assert_eq!(error.cause, Cause::Cancelled);
    assert_eq!(f.failure(), Some(Refusal::Cancelled));
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().wire_floor.is_none());
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().controls.is_empty());
}

#[tokio::test]
async fn collector02_orphan_result_after_ack_is_not_current_battle() {
    let mut f = Fixture::new().await;
    f.initiation().await;
    let mut bytes = frame(13031, json!({"code":1,"msg":""}));
    bytes.extend(frame(20006, json!({"combat_type":14,"result":1})));
    f.push(&bytes).await;
    assert_eq!(f.failure(), Some(Refusal::Phase));
}

#[tokio::test]
async fn collector02_duplicate_initiation_ack_and_conflicting_result_refuse() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.push(&frame(13031, json!({"code":1,"msg":""}))).await;
    assert_eq!(f.failure(), Some(Refusal::Initiation));
    let mut f = Fixture::new().await;
    f.ready().await;
    let mut bytes = frame(20006, json!({"combat_type":14,"result":1}));
    bytes.extend(frame(20006, json!({"combat_type":14,"result":2})));
    f.push(&bytes).await;
    assert_eq!(f.failure(), Some(Refusal::Phase));
}

#[tokio::test]
async fn collector02_reconsumed_original_packet_and_gap_poison_history() {
    for gap in [false, true] {
        let mut f = Fixture::new().await;
        f.ready().await;
        let sequence = if gap { f.actor.sequence + 2 } else { f.actor.sequence };
        let packet = packet(20006, sequence, json!({"combat_type":14,"result":1}));
        f.actor.stonedun_remember(&packet);
        assert_eq!(f.failure(), Some(Refusal::Sequence));
    }
}

#[tokio::test]
async fn collector02_duplicate_and_conflicting_same_action_never_reack() {
    for changed in [false, true] {
        let mut f = Fixture::new().await;
        f.ready().await;
        f.push(&frame(20002, json!({"combat_type":14,"action_count":1,"pos":1}))).await;
        f.control(20019).await;
        f.push(&frame(20002, json!({
            "combat_type":14,"action_count":1,"pos":if changed {2} else {1}
        }))).await;
        assert_eq!(f.failure(), Some(Refusal::Duplicate));
        assert!(f.actor.stonedun_control(&f.key).is_err());
    }
}

#[tokio::test]
async fn collector02_causal_next_wave_and_received_reconnect_use_exact_ready_commands() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.push(&init(20020, 14, 2)).await;
    f.control(20001).await;
    f.push(&frame(20001, json!({"code":1,"msg":""}))).await;
    f.push(&init(20013, 14, 2)).await;
    f.control(20028).await;
    f.push(&frame(20028, json!({"code":1,"msg":""}))).await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.actor.stonedun_take_battle(&f.key).unwrap().unwrap().controls.len(), 3);
}

#[tokio::test]
async fn collector02_second_initialization_never_creates_second_ready() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.push(&init(20027, 14, 1)).await;
    assert_eq!(f.failure(), Some(Refusal::Duplicate));
}

#[tokio::test]
async fn collector02_actual_source_revision_change_blocks_control_and_keeps_attempt() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    let saved = f.store.snapshot().unwrap();
    f.store.save_task(saved.revision.as_deref(), "stonedun",
        json!({"do_challenge":false,"max_sweep":0})).unwrap();
    assert!(f.actor.stonedun_control(&f.key).is_err());
    assert!(f.actor.stonedun_battle.active.is_some());
    assert_eq!(f.failure(), Some(Refusal::Source));
    assert!(f.destination.path().join("settings.protected").is_file());
}

#[tokio::test]
async fn collector02_actual_account_source_change_blocks_original_control() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    let saved = f.account_store.snapshot().unwrap();
    f.account_store.remove(saved.revision.as_deref(), &f.account_id).unwrap();
    assert!(f.actor.stonedun_control(&f.key).is_err());
    assert_eq!(f.failure(), Some(Refusal::Source));
}

#[tokio::test]
async fn collector02_role_push_change_blocks_control_before_unsigned_write() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    f.push(&frame(10301, json!({"rid":8,"srv_id":"ns_300","name":"Other"}))).await;
    assert!(f.actor.stonedun_control(&f.key).is_err());
}

#[tokio::test]
async fn collector02_cancel_and_abort_never_make_result_or_remove_attempt() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.actor.stonedun_battle.active.as_ref().unwrap().cancel.cancel();
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.failure(), Some(Refusal::Cancelled));
    f.actor.stonedun_abort_collector();
    assert!(f.actor.stonedun_battle.active.is_some());
    assert!(f.actor.stonedun_take_battle(&f.key).is_err());
}

#[tokio::test]
async fn collector02_native_mutation_age_refuses_control_without_widening_limit() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    f.actor.native_clock.as_mut().unwrap().age_for_test(Duration::from_secs(9));
    assert!(f.actor.stonedun_control(&f.key).is_err());
    assert_eq!(f.failure(), Some(Refusal::Clock));
}

#[tokio::test]
async fn collector02_foreign_attempt_key_and_nonce_cannot_authorize() {
    let mut f = Fixture::new().await;
    f.ready().await;
    let other = AttemptKey(Arc::new(Seal {
        nonce:f.actor.session_nonce,valid:AtomicBool::new(true),
    }));
    assert!(f.actor.stonedun_control(&other).is_err());
}

#[tokio::test]
async fn collector02_private_history_survives_general_cache_eviction() {
    let mut f = Fixture::new().await;
    f.ready().await;
    let mut bytes = Vec::new();
    for _ in 0..150 { bytes.extend(frame(12741, json!({"msg":"unrelated"}))); }
    f.push(&bytes).await;
    assert!(f.actor.cache.len() <= 128);
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    let result = f.actor.stonedun_take_battle(&f.key).unwrap().unwrap();
    assert!(result.history.len() > 150);
    result.check_original(&f.actor, &f.key).unwrap();
}

#[tokio::test]
async fn collector02_private_packet_bound_does_not_silently_evict_custody() {
    let mut f = Fixture::new().await;
    f.ready().await;
    let mut bytes = Vec::new();
    for _ in 0..HISTORY_PACKETS { bytes.extend(frame(12741, json!({"msg":""}))); }
    f.push(&bytes).await;
    assert_eq!(f.failure(), Some(Refusal::Overflow));
    assert!(f.actor.stonedun_take_battle(&f.key).is_err());
}

#[tokio::test]
async fn collector02_trailing_or_body_projection_corruption_never_acks() {
    for tail in [false, true] {
        let mut f = Fixture::new().await;
        f.ready().await;
        let mut packet = packet(20002, f.actor.sequence + 1,
            json!({"combat_type":14,"action_count":1}));
        if tail { packet.tail = vec![1].into(); }
        else { packet.data.as_mut().unwrap()["action_count"] = json!(2); }
        f.actor.stonedun_remember(&packet);
        assert_eq!(f.failure(), Some(Refusal::Packet));
    }
}

#[tokio::test]
async fn collector02_fragmented_nested_initialization_is_validated_before_control() {
    let mut f = Fixture::new().await;
    f.initiation().await;
    f.push(&frame(13031, json!({"code":1,"msg":""}))).await;
    let bytes = init(20027, 14, 1);
    let split = bytes.len() - 3;
    f.peer.write_all(&bytes[..split]).await.unwrap();
    tokio::time::timeout(WAIT, f.actor.stream.readable()).await.unwrap().unwrap();
    // Cancellation-safe read retains the partial native bytes in Actor.buffer.
    let partial = tokio::time::timeout(Duration::from_millis(30), read_packet(
        &mut f.actor.stream,&mut f.actor.buffer,&f.actor.codec,&mut f.actor.sequence,
    )).await;
    assert!(partial.is_err());
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().pending.is_none());
    f.peer.write_all(&bytes[split..]).await.unwrap();
    let packet = tokio::time::timeout(WAIT, read_packet(
        &mut f.actor.stream,&mut f.actor.buffer,&f.actor.codec,&mut f.actor.sequence,
    )).await.unwrap().unwrap();
    f.actor.remember(packet).unwrap();
    f.control(20001).await;
    f.push(&frame(20001, json!({"code":1,"msg":""}))).await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.actor.stonedun_take_battle(&f.key).unwrap().unwrap().result(), 1);
}

#[tokio::test]
async fn collector02_no_generic_unsigned_command_or_repeated_initiation_allowed() {
    let mut f = Fixture::new().await;
    f.initiation().await;
    let body = f.actor.stonedun_battle.active.as_ref().unwrap().request_body.clone();
    assert!(f.actor.send(13031, &body).await.is_err());
    assert!(f.actor.send(20062, &[]).await.is_err());
}

#[tokio::test]
async fn collector02_deadline_and_idle_progress_do_not_restart_on_unrelated_packets() {
    let mut f = Fixture::new().await;
    f.ready().await;
    let state = f.actor.stonedun_battle.active.as_mut().unwrap();
    state.progress_at = Instant::now() - IDLE_LIMIT;
    f.push(&frame(12741, json!({"msg":"no battle progress"}))).await;
    assert!(f.actor.stonedun_control(&f.key).is_err());
    assert_eq!(f.failure(), Some(Refusal::Deadline));
}

#[tokio::test]
async fn collector02_completed_facts_are_revoked_by_later_conflicting_same_actor_result() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    let battle = f.actor.stonedun_take_battle(&f.key).unwrap().unwrap();
    f.push(&frame(20006, json!({"combat_type":14,"result":2}))).await;
    assert!(battle.check_original(&f.actor, &f.key).is_err());
}

#[tokio::test]
async fn collector02_source_change_after_prepare_but_before_wire_sends_no_signature() {
    let mut f = Fixture::new().await;
    let original_index = f.actor.index;
    let saved = f.store.snapshot().unwrap();
    f.store.save_task(saved.revision.as_deref(), "stonedun",
        json!({"do_challenge":false})).unwrap();
    let body = f.actor.stonedun_battle.active.as_ref().unwrap().request_body.clone();
    assert!(f.actor.send(13031, &body).await.is_err());
    assert_eq!(f.actor.index, original_index);
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().wire_floor.is_none());
}

#[tokio::test]
async fn collector02_pre_replied_ready_in_actual_socket_is_drained_before_send() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    let trigger = f.actor.stonedun_control(&f.key).unwrap().unwrap();
    f.peer.write_all(&frame(20001, json!({"code":1,"msg":""}))).await.unwrap();
    tokio::time::timeout(WAIT, f.actor.stream.readable()).await.unwrap().unwrap();
    assert!(f.actor.stonedun_send_control(trigger).await.is_err());
    assert_eq!(f.failure(), Some(Refusal::Ready));
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().controls.is_empty());
}

#[tokio::test]
async fn collector02_unknown_result_value_and_missing_ready_confirmation_refuse() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.push(&frame(20006, json!({"combat_type":14,"result":3}))).await;
    assert_eq!(f.failure(), Some(Refusal::Phase));
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    f.control(20001).await;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.failure(), Some(Refusal::Phase));
}

#[tokio::test]
async fn collector02_mutated_native_receive_schema_cannot_shorten_playback_validation() {
    let mut f = Fixture::new().await;
    f.ready().await;
    let mut codec = Codec::new(crate::PROTOCOL).unwrap();
    codec.schema.recv.get_mut("20002").unwrap().retain(|field| field.name == "combat_type");
    f.actor.codec = Arc::new(codec);
    f.push(&frame(20002, json!({"combat_type":14,"action_count":1}))).await;
    assert_eq!(f.failure(), Some(Refusal::Packet));
}

#[tokio::test]
async fn collector02_mutated_native_send_schema_cannot_borrow_original_trigger() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    let trigger = f.actor.stonedun_control(&f.key).unwrap().unwrap();
    let mut codec = Codec::new(crate::PROTOCOL).unwrap();
    codec.schema.send.get_mut("20001").unwrap().push(Field {
        name:"unrequested".into(),kind:"uint8".into(),fields:vec![],
    });
    f.actor.codec = Arc::new(codec);
    assert!(f.actor.stonedun_send_control(trigger).await.is_err());
    assert!(f.actor.stonedun_battle.active.as_ref().unwrap().controls.is_empty());
}

#[tokio::test]
async fn collector02_real_malformed_ready_body_and_tail_cannot_be_masked() {
    for tail in [false, true] {
        let mut f = Fixture::new().await;
        f.accepted_init().await;
        f.control(20001).await;
        let body = if tail { vec![1, 0, 0, 99] } else { vec![1, 0] };
        let mut bytes = codec::frame(20001, &body).unwrap();
        bytes.extend(frame(20006, json!({"combat_type":14,"result":1})));
        f.push(&bytes).await;
        assert_eq!(f.failure(), Some(Refusal::Packet));
    }
}

#[tokio::test]
async fn collector02_native_rollback_after_actual_clock_packet_refuses_control() {
    let mut f = Fixture::new().await;
    f.accepted_init().await;
    f.push(&frame(1199, json!({"time":(NOW - 2) as u32}))).await;
    assert!(f.actor.stonedun_control(&f.key).is_err());
    assert_eq!(f.failure(), Some(Refusal::Clock));
}

#[tokio::test]
async fn collector02_byte_bound_and_total_deadline_are_not_reset_by_result() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.actor.stonedun_battle.active.as_mut().unwrap().bytes = HISTORY_BYTES;
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.failure(), Some(Refusal::Overflow));
    let mut f = Fixture::new().await;
    f.ready().await;
    f.actor.stonedun_battle.active.as_mut().unwrap().deadline = Instant::now();
    f.push(&frame(20006, json!({"combat_type":14,"result":1}))).await;
    assert_eq!(f.failure(), Some(Refusal::Deadline));
}

#[tokio::test]
async fn collector02_eof_during_playback_does_not_create_result_or_clear_attempt() {
    let mut f = Fixture::new().await;
    f.ready().await;
    f.peer.shutdown().await.unwrap();
    let result = tokio::time::timeout(WAIT, read_packet(
        &mut f.actor.stream,&mut f.actor.buffer,&f.actor.codec,&mut f.actor.sequence,
    )).await.unwrap();
    assert!(result.is_err());
    f.actor.stonedun_abort_collector();
    assert!(f.actor.stonedun_battle.active.is_some());
    assert!(f.actor.stonedun_take_battle(&f.key).is_err());
}

async fn issued_control(command: u16) -> (Fixture, ControlTrigger) {
    let mut f = Fixture::new().await;
    match command {
        20001 => f.accepted_init().await,
        20028 => {
            f.ready().await;
            f.push(&init(20013, 14, 1)).await;
        }
        20019 => {
            f.ready().await;
            f.push(&frame(20002, json!({"combat_type":14,"action_count":1}))).await;
        }
        20005 => {
            f.ready().await;
            f.push(&frame(20004, json!({"combat_type":14,"action_count":1}))).await;
        }
        _ => panic!("unsupported control command {command}"),
    }
    let trigger = f.actor.stonedun_control(&f.key).unwrap().unwrap();
    assert_eq!(trigger.command, command);
    (f, trigger)
}

async fn no_control_bytes(peer: &mut TcpStream) {
    let mut bytes = [0u8; 1];
    assert!(
        tokio::time::timeout(Duration::from_millis(30), peer.read(&mut bytes)).await.is_err(),
        "refused control unexpectedly wrote bytes or closed the original TCP connection",
    );
}

#[tokio::test]
async fn collector03_retained_token_does_not_authorize_generic_matching_send() {
    for command in [20001, 20028, 20019, 20005] {
        let (mut f, trigger) = issued_control(command).await;
        let original_index = f.actor.index;
        let original_controls = f.actor.stonedun_battle.active.as_ref().unwrap().controls.len();
        assert!(f.actor.send(command, &[]).await.is_err());
        assert_eq!(f.actor.index, original_index);
        assert_eq!(f.failure(), Some(Refusal::Phase));
        let state = f.actor.stonedun_battle.active.as_ref().unwrap();
        assert_eq!(state.controls.len(), original_controls);
        let pending = state.pending.as_ref().unwrap();
        assert_eq!(pending.phase, ControlPhase::Leased);
        assert!(pending.send_floor.is_none());
        assert!(!state.seal.valid.load(Ordering::SeqCst));
        no_control_bytes(&mut f.peer).await;
        assert_eq!(trigger.command, command);
    }
}

#[tokio::test]
async fn collector03_dropped_token_does_not_authorize_generic_matching_send() {
    for command in [20001, 20028, 20019, 20005] {
        let (mut f, trigger) = issued_control(command).await;
        drop(trigger);
        let original_index = f.actor.index;
        let original_controls = f.actor.stonedun_battle.active.as_ref().unwrap().controls.len();
        assert!(f.actor.send(command, &[]).await.is_err());
        assert_eq!(f.actor.index, original_index);
        assert_eq!(f.failure(), Some(Refusal::Phase));
        let state = f.actor.stonedun_battle.active.as_ref().unwrap();
        assert_eq!(state.controls.len(), original_controls);
        let pending = state.pending.as_ref().unwrap();
        assert_eq!(pending.phase, ControlPhase::Leased);
        assert!(pending.send_floor.is_none());
        assert!(!state.seal.valid.load(Ordering::SeqCst));
        no_control_bytes(&mut f.peer).await;
    }
}

#[tokio::test]
async fn collector03_consumed_original_token_writes_one_exact_unsigned_control() {
    for command in [20001, 20028, 20019, 20005] {
        let (mut f, trigger) = issued_control(command).await;
        let original_index = f.actor.index;
        let original_controls = f.actor.stonedun_battle.active.as_ref().unwrap().controls.len();
        f.actor.stonedun_send_control(trigger).await.unwrap();
        assert_eq!(f.actor.index, original_index);
        assert_eq!(f.failure(), None);
        let state = f.actor.stonedun_battle.active.as_ref().unwrap();
        assert_eq!(state.controls.len(), original_controls + 1);
        assert_eq!(state.controls.last().unwrap().1, command);
        if matches!(command, 20001 | 20028) {
            let pending = state.pending.as_ref().unwrap();
            assert_eq!(pending.phase, ControlPhase::Written);
            assert!(pending.send_floor.is_some());
        } else {
            assert!(state.pending.is_none());
        }
        let (actual, body) = request(&mut f.peer).await;
        assert_eq!(actual, command);
        assert_eq!(body, json!({}));
        no_control_bytes(&mut f.peer).await;
    }
}
