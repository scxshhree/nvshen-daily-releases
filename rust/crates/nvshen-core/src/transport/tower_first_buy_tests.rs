//! Real loopback fixtures shared only with the private storage tests.
use super::*;
use crate::{
    economic::{tower::TowerBuyOutcome, Domain, Journal},
    economic_callers::ExecutionAdmission,
    settings::Store,
    spending::Policy,
    tower::native::first_buy::TowerFirstBuy,
};

const NOW: i64 = 1793621877;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Mode {
    Success,
    Reject,
    Offset,
    NoDebit,
    Disconnect,
    Changed,
}

pub(crate) struct Harness {
    pub(crate) session: Session,
    pub(crate) cancel: CancellationToken,
    pub(crate) source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: Store,
    revision: Option<String>,
    admission: ExecutionAdmission,
    actor: tokio::task::JoinHandle<()>,
    peer: tokio::task::JoinHandle<Vec<u16>>,
}

fn role() -> crate::login::gateway::Role {
    crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}
fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}
fn facts(count: u8, bought: u8, gold: u32, refreshed: bool) -> Vec<u8> {
    let mut bytes = frame(
        10301,
        json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
    );
    bytes.extend(frame(
        11320,
        json!({
            "result":1,"msg":"","max_tower":77,"count":count,"buy_count":bought,
            "award_list":[{"id":1,"status":0}]
        }),
    ));
    bytes.extend(frame(
        10400,
        json!({"quest_list":[{
            "id":90012,"finish":0,"accept_time":1793600000_u32,
            "progress":[{"id":1,"finish":0,"target":0,"target_val":3,"value":2,"ext_data":[]}]
        }]}),
    ));
    bytes.extend(frame(20030, json!({"is_in_combat":0})));
    bytes.extend(frame(
        10302,
        json!({"lev":80,"coin":50000,"gold":gold,"red_gold":0}),
    ));
    bytes.extend(frame(1199, json!({"time":NOW + i64::from(refreshed)})));
    bytes
}
async fn wire(peer: &mut TcpStream) -> std::io::Result<(u16, Vec<u8>)> {
    let size = peer.read_u32().await? as usize;
    if !(2..=1024).contains(&size) {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
    }
    let command = peer.read_u16().await?;
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await?;
    Ok((command, body))
}

impl Harness {
    pub(crate) async fn new(mode: Mode) -> Self {
        Self::with_policy(mode, Policy::default()).await
    }
    pub(crate) async fn with_policy(mode: Mode, policy: Policy) -> Self {
        Self::with_arena295(mode, policy, None).await
    }
    async fn with_arena295(mode: Mode, policy: Policy, arena: Option<Value>) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut params = json!({
            "tower":{"times":3,"max_buy":1,"daily_only":true,"sweep_to":0,"dry_run":false,"mode":"sweep"}
        });
        if let Some(arena) = arena {
            params["arena"] = arena;
        }
        std::fs::write(source.path().join("task_params.json"), serde_json::to_vec(&params).unwrap()).unwrap();
        let mut care = crate::care::defaults();
        care["spending"] = serde_json::to_value(policy).unwrap();
        std::fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(3600);
        peer.write_all(&facts(0, 0, 5000, false)).await.unwrap();
        tokio::time::timeout(Duration::from_secs(8), actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        actor.drain_scope_input().unwrap();
        let actor = tokio::spawn(actor.run());
        let peer = tokio::spawn(async move {
            let mut mutations = Vec::new();
            let mut signed = false;
            loop {
                let received = tokio::time::timeout(Duration::from_secs(12), wire(&mut peer))
                    .await
                    .expect("client must close its fixture connection");
                let (command, body) = match received {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(error) => panic!("fixture wire: {error}"),
                };
                if command == 1197 {
                    assert!(!signed);
                    assert_eq!(body.len(), 44);
                    signed = true;
                    continue;
                }
                if command == 10905 {
                    assert!(signed);
                    signed = false;
                    assert!(matches!(mode, Mode::Changed));
                    let mut output = frame(
                        10301,
                        json!({"rid":8,"srv_id":"ns_300","name":"Changed","lev":80}),
                    );
                    output.extend(frame(10905, json!({"world_lev":90})));
                    peer.write_all(&output).await.unwrap();
                    continue;
                }
                assert_eq!(command, 11321, "only fixed first purchase may mutate");
                assert!(signed);
                signed = false;
                assert!(body.is_empty(), "11321 has no price/target/body fields");
                mutations.push(command);
                assert_eq!(mutations.len(), 1, "no mutation replay");
                if matches!(mode, Mode::Disconnect) {
                    break;
                }
                let positive = !matches!(mode, Mode::Reject);
                let mut output = frame(
                    11321,
                    json!({
                        "result":u8::from(positive),"msg":"",
                        "count":u8::from(positive),"buy_count":u8::from(positive)
                    }),
                );
                if matches!(mode, Mode::Offset) {
                    for gold in [4980, 5000] {
                        output.extend(frame(10305, json!({"assets":[{"label":3,"val":gold}]})));
                    }
                }
                let gold = if matches!(mode, Mode::Reject | Mode::NoDebit) {
                    5000
                } else {
                    4980
                };
                output.extend(facts(u8::from(positive), u8::from(positive), gold, true));
                peer.write_all(&output).await.unwrap();
            }
            assert!(!signed, "no orphan gameplay signature");
            mutations
        });
        Self {
            session,
            cancel: CancellationToken::new(),
            source,
            destination,
            store,
            revision: saved.revision,
            admission,
            actor,
            peer,
        }
    }
    pub(crate) fn identity(&self) -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    pub(crate) fn journal(&self) -> Journal {
        Journal::new(
            &self
                .source
                .path()
                .canonicalize()
                .unwrap()
                .join("diamond_spending.sqlite3"),
            &self.identity(),
        )
        .unwrap()
    }
    pub(crate) async fn original(&self) -> TowerFirstBuy {
        let before = self.session.observe_tower(&self.cancel).await.unwrap();
        let scope = RunScope::new(&self.session, &role(), NOW).unwrap();
        TowerFirstBuy::capture(
            &Codec::new(crate::PROTOCOL).unwrap(),
            &self.session,
            before,
            &role(),
            scope,
            self.admission
                .tower_funding("fixture", "gjx", &role())
                .unwrap(),
        )
        .unwrap()
    }
    pub(crate) fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.source.path().join("diamond_spending.sqlite3")).unwrap()
    }
    pub(crate) fn states(&self) -> (String, String, Option<i64>) {
        self.db()
            .query_row(
                "SELECT a.state,e.state,e.spent FROM tower_first_buys a
            JOIN tower_funding_links l ON l.action_id=a.id JOIN entries e ON e.id=l.debit_id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    }
    pub(crate) fn drift(&self) {
        self.store.inject_external_change_for_test(self.revision.as_deref(),|document| {
            document["care"]["spending"]["reserve"]=json!(1001);
        }).unwrap();
    }
    pub(crate) async fn finish(self) -> Vec<u16> {
        self.session.close().await;
        self.actor.await.unwrap();
        let mutations = self.peer.await.unwrap();
        assert!(self.destination.path().exists());
        mutations
    }

    pub(crate) async fn arena_pending295(
        arena: Value,
    ) -> (tempfile::TempDir, tempfile::TempDir) {
        let h = Self::with_arena295(Mode::Success, Policy::default(), Some(arena)).await;
        let journal = Journal::for_role(
            &h.source.path().canonicalize().unwrap().join("diamond_spending.sqlite3"),
            &h.identity(), 7, "ns_300",
        ).unwrap();
        let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        drop(receipt);
        assert_eq!(h.states(), ("attempted".into(), "pending".into(), None));
        drop(permit);
        drop(journal);
        h.session.close().await;
        h.actor.await.unwrap();
        let mutations = h.peer.await.unwrap();
        assert_eq!(mutations, [11321]);
        (h.source, h.destination)
    }
}

#[cfg(windows)]
#[tokio::test]
async fn tower_recheck_matches_quota_and_exact_debit_without_second_buy() {
    for (mode,ok) in [(Mode::Success,true),(Mode::NoDebit,false),(Mode::Reject,false)] {
        let h=Harness::new(mode).await;
        let journal=h.journal();
        let mut permit=journal.reserve_first_tower_buy(h.original().await).unwrap();
        let receipt=permit.send_once(&h.session,&h.cancel).await.unwrap();
        drop(receipt);
        let after=h.session.observe_tower(&h.cancel).await.unwrap();
        let day=crate::spending::server_day(NOW).unwrap();
        let result=journal.recheck_tower_first_buy(day,&after,||Ok(()));
        if ok {
            assert_eq!(result,Ok(true));
            assert_eq!(h.states(),("confirmed".into(),"confirmed".into(),Some(20)));
            assert_eq!(journal.recheck_tower_first_buy(day,&after,||Ok(())),Ok(false));
        } else {
            assert!(result.is_err());
            assert_eq!(h.states(),("attempted".into(),"pending".into(),None));
        }
        drop(permit);
        assert_eq!(h.finish().await,vec![11321]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_real_success_spends_exact20_once_without_sweep_progress() {
    let h = Harness::new(Mode::Success).await;
    let journal = h.journal();
    let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
    let after = h.session.observe_tower(&h.cancel).await.unwrap();
    assert_eq!(permit.finish(receipt, after), Ok(TowerBuyOutcome::Bought));
    assert_eq!(
        h.states(),
        ("confirmed".into(), "confirmed".into(), Some(20))
    );
    assert!(journal.check_admission(Domain::Donation).is_ok());
    drop(permit);
    assert_eq!(h.finish().await, vec![11321]);
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_real_ack0_requires_unchanged_postfacts_and_cancels_budget() {
    let h = Harness::new(Mode::Reject).await;
    let mut permit = h
        .journal()
        .reserve_first_tower_buy(h.original().await)
        .unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let after = h.session.observe_tower(&h.cancel).await.unwrap();
    assert_eq!(permit.finish(receipt, after), Ok(TowerBuyOutcome::Rejected));
    assert_eq!(h.states(), ("rejected".into(), "cancelled".into(), None));
    drop(permit);
    assert_eq!(h.finish().await, vec![11321]);
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_offsets_or_missing_debit_remain_unknown_without_replay() {
    for mode in [Mode::Offset, Mode::NoDebit] {
        let h = Harness::new(mode).await;
        let journal = h.journal();
        let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        let after = h.session.observe_tower(&h.cancel).await.unwrap();
        assert!(permit.finish(receipt, after).is_err());
        assert_eq!(h.states(), ("attempted".into(), "pending".into(), None));
        assert_eq!(
            journal.check_admission(Domain::Donation),
            Err(crate::economic::Error::Pending)
        );
        drop(permit);
        assert_eq!(h.finish().await, vec![11321]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_cancel_or_changed_ready_role_sends_no_mutation() {
    for mode in [Mode::Success, Mode::Changed] {
        let h = Harness::new(mode).await;
        let mut permit = h
            .journal()
            .reserve_first_tower_buy(h.original().await)
            .unwrap();
        if matches!(mode, Mode::Changed) {
            h.session
                .request(
                    &Codec::new(crate::PROTOCOL).unwrap(),
                    RequestSpec {
                        command: 10905,
                        expected: 10905,
                        effect: Effect::ReadOnly,
                        timeout: Duration::from_secs(6),
                    },
                    &json!({}),
                    &h.cancel,
                )
                .await
                .unwrap();
        } else {
            h.cancel.cancel();
        }
        assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
        assert_eq!(h.states(), ("not_sent".into(), "cancelled".into(), None));
        drop(permit);
        assert!(h.finish().await.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_lost_ack_keeps_attempted_and_original_lock() {
    let h = Harness::new(Mode::Disconnect).await;
    let journal = h.journal();
    let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
    assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
    assert_eq!(h.states(), ("attempted".into(), "pending".into(), None));
    drop(permit);
    assert_eq!(
        journal.check_admission(Domain::Donation),
        Err(crate::economic::Error::Pending)
    );
    assert!(std::fs::read_dir(h.source.path().join("tower_receipts"))
        .unwrap()
        .any(|row| row
            .unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "lock")));
    assert_eq!(h.finish().await, vec![11321]);
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_foreign_after_or_terminal_db_fault_never_partially_confirms() {
    for foreign in [false, true] {
        let h = Harness::new(Mode::Success).await;
        let mut permit = h
            .journal()
            .reserve_first_tower_buy(h.original().await)
            .unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        let other = if foreign {
            Some(Harness::new(Mode::Success).await)
        } else {
            None
        };
        let after =
            if let Some(other) = &other {
                other.session.observe_tower(&other.cancel).await.unwrap()
            } else {
                h.db().execute_batch(
                "CREATE TRIGGER refuse_tower_confirm BEFORE UPDATE OF state ON tower_first_buys
                WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'terminal-fault'); END;"
            ).unwrap();
                h.session.observe_tower(&h.cancel).await.unwrap()
            };
        assert!(permit.finish(receipt, after).is_err());
        assert_eq!(h.states(), ("attempted".into(), "pending".into(), None));
        drop(permit);
        if let Some(other) = other {
            assert!(other.finish().await.is_empty());
        }
        assert_eq!(h.finish().await, vec![11321]);
    }
}

fn drift_original_bytes(harness: &Harness, name: &str) {
    let path = harness.source.path().join(name);
    let mut original = std::fs::read(&path).unwrap();
    original.extend_from_slice(b"\n");
    std::fs::write(&path, original).unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_original_source_drift_before_reserve_or_send_stops_mutation() {
    for boundary in ["reserve", "send"] {
        let h = Harness::new(Mode::Success).await;
        let original = h.original().await;
        let journal = h.journal();
        if boundary == "reserve" {
            drift_original_bytes(&h, "task_params.json");
            assert!(journal.reserve_first_tower_buy(original).is_err());
            assert!(journal.check_admission(Domain::Donation).is_ok());
        } else {
            let mut permit = journal.reserve_first_tower_buy(original).unwrap();
            drift_original_bytes(&h, "unattended_settings.json");
            assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
            assert_eq!(h.states(), ("not_sent".into(), "cancelled".into(), None));
            drop(permit);
        }
        assert!(h.finish().await.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_original_source_drift_before_terminal_keeps_pending() {
    let h = Harness::new(Mode::Success).await;
    let journal = h.journal();
    let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let after = h.session.observe_tower(&h.cancel).await.unwrap();
    drift_original_bytes(&h, "unattended_settings.json");
    assert!(permit.finish(receipt, after).is_err());
    assert_eq!(h.states(), ("attempted".into(), "pending".into(), None));
    drop(permit);
    assert_eq!(
        journal.check_admission(Domain::Donation),
        Err(crate::economic::Error::Pending)
    );
    assert!(std::fs::read_dir(h.source.path().join("tower_receipts"))
        .unwrap()
        .any(|row| row
            .unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "lock")));
    assert_eq!(h.finish().await, vec![11321]);
}

#[cfg(windows)]
#[tokio::test]
async fn first_tower_buy_original_role_override_funds20_despite_global_zero() {
    let mut h = Harness::new(Mode::Success).await;
    let path = h.source.path().join("unattended_settings.json");
    let mut care: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    care["spending"]["categories"]["tower"] = json!(0);
    let mut profile = care.clone();
    profile.as_object_mut().unwrap().remove("roles");
    profile["spending"]["categories"]["tower"] = json!(20);
    profile["spending"]["day_limit"] = json!(222);
    profile["spending"]["reserve"] = json!(42);
    care["roles"][h.identity().as_str()] = profile;
    std::fs::write(&path, serde_json::to_vec(&care).unwrap()).unwrap();
    let saved = h
        .store
        .import_folder(h.revision.as_deref(), h.source.path())
        .unwrap();
    h.admission = ExecutionAdmission::load(
        &h.store,
        saved.revision.as_deref(),
        &h.destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    h.revision = saved.revision;
    let journal = h.journal();
    let mut permit = journal.reserve_first_tower_buy(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let after = h.session.observe_tower(&h.cancel).await.unwrap();
    assert_eq!(permit.finish(receipt, after), Ok(TowerBuyOutcome::Bought));
    assert_eq!(
        h.states(),
        ("confirmed".into(), "confirmed".into(), Some(20))
    );
    assert!(journal.check_admission(Domain::Donation).is_ok());
    drop(permit);
    assert_eq!(h.finish().await, vec![11321]);
}
