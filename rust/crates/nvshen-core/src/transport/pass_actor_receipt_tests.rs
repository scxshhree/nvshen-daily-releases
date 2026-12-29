#![cfg(windows)]
use super::super::receipts::FinalDrain;
use super::*;
use crate::{
    battlepass::{Options as PassOptions, State as PassState},
    economic::{
        battlepass::PassPermit, Domain, Error as EconomicError, Guild, Journal, Quote, Revisions,
    },
    economic_callers::ExecutionAdmission,
    legacy_admission::battlepass::{receipt_key, Entry},
    login::gateway::Role,
    pass_receipt_model::{self as stored, Identity as PassIdentity, Intent, Progress, Terminal},
    settings::Store,
    transport::pass_receipts::{DebitProof, NativeStep, NativeTarget, StateProof},
};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Mutex};

const ACCOUNT: &str = "actual-pass-receipt-fixture";
const CHANNEL: &str = "gjx";

pub(crate) async fn reverse127_case(paid:bool)->(tempfile::TempDir,tempfile::TempDir) {
    let original=OriginalFixture::new_with_imported_lock(paid,true);
    let Fixture {session,mut actor,peer,scope,cancel}=fixture(&frame(10350,holiday(10))).await;
    let clock=actor.native_clock.as_ref().unwrap().observation(actor.session_nonce).unwrap();
    let admission=original.admission.battlepass_origin(
        ACCOUNT,CHANNEL,&role(),&session,&scope,&clock,Entry::Canonical,
    ).unwrap();
    let same_journal=crate::settings::daily_complete::ReceiptJournalCustody::capture_existing(&original.source.path().canonicalize().unwrap().join("diamond_spending.sqlite3")).unwrap();
    let server=receipt_driver(peer,actor.index as usize,original.options.clone(),600,paid,false);
    let observation=actor.observe_battlepass(&scope,ReadSelection::MemeOnly,&cancel).await.unwrap();
    let observed=observation.state(29620).unwrap();
    let intent=if paid {Intent::Unlock}else{
        let (rules,_)=stored::rules().unwrap();
        let ready=observed.state().ready(&rules,observation.server_time() as u64).unwrap();
        Intent::Claim(PassIdentity::from_target(ready.first().unwrap()))
    };
    let target=actor.pass_receipt_target(admission,observation,29620,intent,50,&cancel).unwrap();
    target.recheck().unwrap();
    assert_eq!(target.stored().recipe.cost,if paid{150}else{0});
    crate::transport::recruit_native_read::action::reverse127_prepare(
        if paid{"pass-paid"}else{"pass-free"},original.source.path(),
    ).await;
    same_journal.current().unwrap();
    target.recheck().unwrap();
    let journal=Journal::for_role(&original.source.path().canonicalize().unwrap().join("diamond_spending.sqlite3"),
        &identity(),role().rid,&role().server_id).unwrap();
    assert_eq!(target.admission().path(),journal.pass_path());
    let outcome=journal.reserve_pass(target);
    assert!(matches!(outcome,Err(EconomicError::Pending)));
    let (trace,_peer)=server.finish().await;
    assert!(trace.commands.iter().all(|command|![29621,29622].contains(command)));
    (original.source,original._destination)
}

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn identity() -> String {
    crate::spending::identity(ACCOUNT, CHANNEL, 7, "ns_300").unwrap()
}

struct OriginalFixture {
    source: tempfile::TempDir,
    _destination: tempfile::TempDir,
    admission: ExecutionAdmission,
    options: PassOptions,
}

impl OriginalFixture {
    fn new(paid: bool) -> Self {
        Self::new_with_imported_lock(paid,false)
    }
    fn new_with_imported_lock(paid:bool,existing_lock:bool)->Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let row = json!({
            "claim":true,"meme_only":true,"unlock_profitable":paid,
            "allow_meme_resources":paid,"max_unlock_cost":200,"dry_run":false,"max_claim":50,
        });
        fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"battlepass":row})).unwrap(),
        )
        .unwrap();
        // The later real competing recruiter uses this SAME legacy source
        // lock; import must observe its original physical identity first.
        if existing_lock{
            fs::write(source.path().join("unattended.lock"),b"").unwrap();
            // This reverse overlap targets an already-original shared SQLite
            // file. Preserve its physical owner before PassAdmission captures
            // it; the real competitor then creates its own schema/pending row.
            // A captured Absent journal must still reject a late foreign leaf.
            let db=rusqlite::Connection::open(source.path().join("diamond_spending.sqlite3")).unwrap();
            db.execute_batch("PRAGMA user_version=0").unwrap();
            assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM sqlite_master WHERE type='table'",[],|row|row.get(0)).unwrap(),0);
        }
        if paid {
            let care = crate::care::defaults();
            fs::write(
                source.path().join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
        }
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        Self {
            source,
            _destination: destination,
            admission,
            options: PassOptions::parse(Some(&row)).unwrap(),
        }
    }

    fn sentinel(&self) -> PathBuf {
        self.source
            .path()
            .join("pass_unlock_receipts")
            .join(format!("{}.lock", receipt_key(7, "ns_300").unwrap()))
    }

    fn journal(&self) -> Journal {
        Journal::new(
            &self.source.path().join("diamond_spending.sqlite3"),
            &identity(),
        )
        .unwrap()
    }

    fn ordinary_gate(&self) -> crate::spending::Gate {
        crate::spending::Gate::new(
            &self.source.path().join("diamond_spending.sqlite3"),
            ACCOUNT,
            CHANNEL,
            7,
            "ns_300",
            crate::spending::Policy::default(),
        )
        .unwrap()
    }
}

#[derive(Default)]
struct ReceiptTrace {
    commands: Vec<u16>,
    signatures: usize,
    states: Vec<(ReceiptInstant, u32)>,
    fourth_page_reply: Option<ReceiptInstant>,
}

struct ReceiptDriver {
    stop: CancellationToken,
    fourth_page_due: Arc<Mutex<Option<ReceiptInstant>>>,
    handle: JoinHandle<(ReceiptTrace, TcpStream)>,
}

impl ReceiptDriver {
    fn delay_next_fourth_page_until(&self, due: ReceiptInstant) {
        let mut value = self.fourth_page_due.lock().unwrap();
        assert!(value.replace(due).is_none());
    }

    async fn finish(self) -> (ReceiptTrace, TcpStream) {
        self.stop.cancel();
        tokio::time::timeout(WAIT, self.handle)
            .await
            .unwrap()
            .unwrap()
    }
}

fn receipt_driver(
    mut peer: TcpStream,
    signature_offset: usize,
    options: PassOptions,
    lifetime: u32,
    paid: bool,
    senior: bool,
) -> ReceiptDriver {
    let stop = CancellationToken::new();
    let done = stop.clone();
    let fourth_page_due = Arc::new(Mutex::new(None::<ReceiptInstant>));
    let page_due = fourth_page_due.clone();
    let handle = tokio::spawn(async move {
        let (rules, _) = stored::rules().unwrap();
        let started = ReceiptInstant::now();
        let mut native = PassState::parse(
            29620,
            json!({
                "end_time":lifetime,"activity":80,"junior_status":u8::from(!paid),
                "senior_status":u8::from(senior),"reward_list":[],
            }),
            &rules,
        )
        .unwrap();
        let mut gold = 5000u64;
        let mut received = BTreeMap::<u32, u64>::new();
        let mut trace = ReceiptTrace::default();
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
                assert_eq!(values["idx"], (signature_offset + trace.signatures) as u64);
                assert_eq!(values["sign"].as_str().unwrap().len(), 32);
                continue;
            }
            assert!(
                [1199, 10300, 29620, 29621, 29622, 10500, 10501, 10502, 10503].contains(&command),
                "unexpected fixture command {command}"
            );
            trace.commands.push(command);
            if command == 1199 {
                assert_eq!(values, json!({}));
                peer.write_all(&frame(
                    1199,
                    json!({
                        "time":NOW+started.elapsed().as_secs() as i64,
                    }),
                ))
                .await
                .unwrap();
                continue;
            }
            if command == 29620 {
                assert_eq!(values, json!({}));
                let remaining = lifetime.saturating_sub(started.elapsed().as_secs() as u32);
                let mut current = native.value().clone();
                current["end_time"] = json!(remaining);
                native = PassState::parse(29620, current, &rules).unwrap();
                trace.states.push((ReceiptInstant::now(), remaining));
                peer.write_all(&frame(29620, native.value().clone()))
                    .await
                    .unwrap();
                continue;
            }
            if command == 29621 || command == 29622 {
                let now = (NOW + started.elapsed().as_secs() as i64) as u64;
                let action = if command == 29621 {
                    let plan = crate::battlepass::plan_unlock(&native, &rules, &options, 50, now)
                        .unwrap()
                        .unwrap();
                    gold = gold.checked_sub(u64::from(plan.cost)).unwrap();
                    plan.activation.unwrap()
                } else {
                    let action = native
                        .ready(&rules, now)
                        .unwrap()
                        .into_iter()
                        .find(|target| target.command() == command && target.values() == &values)
                        .expect("claim must be an actual currently earned domain target");
                    let plan = crate::battlepass::plan_claim(&native, &rules, &options, 50, now)
                        .unwrap()
                        .unwrap();
                    let track = plan
                        .tracks
                        .iter()
                        .find(|track| track.reward_id == action.identity().reward_id)
                        .unwrap();
                    for (&bid, &amount) in &track.items {
                        assert_ne!(
                            bid, 3,
                            "this native fixture intentionally uses item-only meme claims"
                        );
                        let prior = received.get(&bid).copied().unwrap_or(0);
                        received.insert(bid, prior.checked_add(amount).unwrap());
                    }
                    action
                };
                assert_eq!(action.command(), command);
                assert_eq!(action.values(), &values);
                native = native.expected_after(&action, &rules).unwrap();
                peer.write_all(&frame(
                    command,
                    json!({"flag":1,"msg":"actual loopback ACK"}),
                ))
                .await
                .unwrap();
                continue;
            }
            assert_eq!(values, json!({}));
            if command == 10300 {
                peer.write_all(&frame(10302, assets(u32::try_from(gold).unwrap())))
                    .await
                    .unwrap();
                continue;
            }
            let due = if command == 10503 {
                page_due.lock().unwrap().take()
            } else {
                None
            };
            if let Some(due) = due {
                tokio::time::sleep_until(tokio::time::Instant::from_std(due)).await;
            }
            let mut items = vec![];
            if command == 10500 {
                items.push(json!({"id":1,"base_id":10004,"quantity":2}));
                items.extend(received.iter().enumerate().map(|(index, (&bid, &amount))| {
                    json!({
                        "id":index+10,"base_id":bid,"quantity":u32::try_from(amount).unwrap(),
                    })
                }));
            } else if command == 10501 {
                items.push(json!({"id":1,"base_id":20000,"quantity":1}));
            }
            if command == 10503 {
                trace.fourth_page_reply = Some(ReceiptInstant::now());
            }
            peer.write_all(&frame(
                command,
                json!({
                    "volume":100,"open_times":0,"item_list":items,
                }),
            ))
            .await
            .unwrap();
        }
        (trace, peer)
    });
    ReceiptDriver {
        stop,
        fourth_page_due,
        handle,
    }
}

struct ManagedRun {
    session: Session,
    actor: Actor,
    scope: RunScope,
    cancel: CancellationToken,
    server: ReceiptDriver,
    target: NativeTarget,
    permit: PassPermit,
    debit: Option<DebitProof>,
    original_receive: ReceiptInstant,
}

async fn actual_step(
    actor: &mut Actor,
    target: &NativeTarget,
    permit: &mut PassPermit,
    step: &NativeStep,
    cancel: &CancellationToken,
) -> StateProof {
    let proof = actor.pass_receipt_wire(target, step, cancel).unwrap();
    let owner = permit.handoff(proof).unwrap();
    actor
        .pass_receipt_begin(owner, target, step, cancel)
        .unwrap();
    let action = target
        .stored()
        .target_for(step.fact(), step.index())
        .unwrap();
    let body = actor
        .codec
        .encode(action.command(), action.values())
        .unwrap();
    // Drive the actual fixed primitive only after durable handoff and native begin.
    let ack_packet = tokio::time::timeout(
        WAIT,
        actor.perform(action.command(), &body, action.command(), None),
    )
    .await
    .unwrap()
    .unwrap();
    let ack = actor.pass_receipt_ack(target, cancel).unwrap();
    assert_eq!(ack.ack().sequence, ack_packet.sequence);
    assert_eq!(ack.ack().command, action.command());
    permit.record_ack(&ack).unwrap();
    let after = actor
        .pass_receipt_confirm_state(target, cancel)
        .await
        .unwrap();
    assert!(after.after().frame.sequence > ack_packet.sequence);
    permit.record_state(&after).unwrap();
    after
}

async fn known_managed_run(
    original: &OriginalFixture,
    lifetime: u32,
    paid: bool,
    senior: bool,
) -> ManagedRun {
    let Fixture {
        session,
        mut actor,
        peer,
        scope,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original
        .admission
        .battlepass_origin(
            ACCOUNT,
            CHANNEL,
            &role(),
            &session,
            &scope,
            &clock,
            Entry::Canonical,
        )
        .unwrap();
    assert_eq!(admission.evidence().unwrap()["legacy"]["mode"], "execute");
    assert!(original.sentinel().exists());
    let server = receipt_driver(
        peer,
        actor.index as usize,
        original.options.clone(),
        lifetime,
        paid,
        senior,
    );
    let observation = actor
        .observe_battlepass(&scope, ReadSelection::MemeOnly, &cancel)
        .await
        .unwrap();
    let observed = observation.state(29620).unwrap();
    let original_receive = observed.observed_at();
    let intent = if paid {
        Intent::Unlock
    } else {
        let (rules, _) = stored::rules().unwrap();
        let action = observed
            .state()
            .ready(&rules, observation.server_time() as u64)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        Intent::Claim(PassIdentity::from_target(&action))
    };
    let target = actor
        .pass_receipt_target(admission, observation, 29620, intent, 50, &cancel)
        .unwrap();
    assert_eq!(target.stored().name, "Fixture");
    assert_eq!(target.stored().recipe.claims(), 1);
    assert_eq!(target.stored().recipe.cost, if paid { 150 } else { 0 });
    let mut permit = target
        .admission()
        .journal()
        .reserve_pass(target.clone())
        .unwrap();
    let first = actor.pass_receipt_first(&target, &cancel).unwrap();
    let first_state = actual_step(&mut actor, &target, &mut permit, &first, &cancel).await;
    let debit = if paid {
        let observed = actor
            .observe_battlepass(&scope, ReadSelection::MemeOnly, &cancel)
            .await
            .unwrap();
        let debit = actor
            .pass_receipt_debit(&target, &first_state, &observed, &cancel)
            .unwrap();
        permit.record_debit(&debit).unwrap();
        let next = actor
            .pass_receipt_next(&target, permit.progress(), observed, &cancel)
            .unwrap();
        permit.reserve_next(&next).unwrap();
        actual_step(&mut actor, &target, &mut permit, &next, &cancel).await;
        Some(debit)
    } else {
        None
    };
    assert_eq!(permit.progress().confirmed_claims(target.stored()), 1);
    assert!(permit.progress().terminal.is_none());
    ManagedRun {
        session,
        actor,
        scope,
        cancel,
        server,
        target,
        permit,
        debit,
        original_receive,
    }
}

struct StoredRow {
    target_raw: String,
    progress_raw: String,
    progress: Progress,
    state: String,
    claims: usize,
}

fn stored_row(original: &OriginalFixture, receipt: &str) -> StoredRow {
    let journal = original.journal();
    journal.pass_pending().unwrap();
    let db = rusqlite::Connection::open_with_flags(
        journal.pass_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let (target_raw,progress_raw,state,claims):(String,String,String,usize) = db.query_row(
        "SELECT target_json,progress_json,state,confirmed_claims FROM battlepass_runs WHERE id=?",
        [receipt],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).unwrap();
    let progress = stored::decode(&progress_raw).unwrap();
    StoredRow {
        target_raw,
        progress_raw,
        progress,
        state,
        claims,
    }
}

fn donor_quote() -> Quote {
    Quote::donation(
        &role(),
        Guild::new(9, "ns_300").unwrap(),
        NOW,
        Revisions::new(&"e".repeat(64), None, None).unwrap(),
        &json!({"business":{"fixture":true},"resources":{"fixture":true}}),
    )
    .unwrap()
}

fn assert_foreign_fences(original: &OriginalFixture) {
    let journal = original.journal();
    assert!(journal.pass_pending().unwrap());
    assert_eq!(
        journal.pass_preflight(7, "ns_300"),
        Err(EconomicError::Pending)
    );
    assert_eq!(
        journal.check_admission(Domain::Donation),
        Err(EconomicError::Pending)
    );
    assert_eq!(
        journal.reserve(donor_quote()).err(),
        Some(EconomicError::Pending)
    );
    assert!(matches!(
        original
            .ordinary_gate()
            .begin("tower", 20, 5200, NOW, crate::spending::Options::default(),),
        Err(crate::spending::Error::Pending)
    ));
}

fn assert_retained_sentinel(original: &OriginalFixture, bytes: &[u8]) {
    assert_eq!(fs::read(original.sentinel()).unwrap(), bytes);
    assert_foreign_fences(original);
}

#[tokio::test]
async fn actual_managed_fourth_page_quiet_expiry_retains_ack_state_debit_count_and_sentinel() {
    let original = OriginalFixture::new(true);
    let sentinel;
    let receipt;
    {
        let mut run = known_managed_run(&original, 8, true, false).await;
        sentinel = fs::read(original.sentinel()).unwrap();
        receipt = run.permit.id().to_owned();
        let known = stored_row(&original, &receipt);
        assert_eq!(known.claims, 1);
        assert_eq!(known.state, "state_confirmed");
        assert!(known
            .progress
            .steps
            .iter()
            .all(|step| step.ack.is_some() && step.after.is_some()));
        assert!(known.progress.debit().is_some());
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        let expiry = run.original_receive + Duration::from_secs(8);
        tokio::time::sleep_until(tokio::time::Instant::from_std(
            expiry - Duration::from_secs(2),
        ))
        .await;
        run.server
            .delay_next_fourth_page_until(expiry - Duration::from_millis(150));
        let read = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await;
        assert_eq!(read.err().unwrap().cause, Cause::ScopeChanged);
        assert!(ReceiptInstant::now() >= expiry);
        let final_packet = run
            .actor
            .cache
            .iter()
            .rev()
            .find(|packet| packet.command == 29620)
            .unwrap();
        assert!(
            final_packet.data.as_ref().unwrap()["end_time"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert_eq!(run.permit.progress(), &known.progress);
        assert!(run.permit.progress().terminal.is_none());
        assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], false);
        let after = stored_row(&original, &receipt);
        assert_eq!(after.target_raw, known.target_raw);
        assert_eq!(after.progress_raw, known.progress_raw);
        assert_foreign_fences(&original);
        run.permit
            .retain_unknown("actual final native quiet window crossed fixed expiry")
            .unwrap();
        let retained = stored_row(&original, &receipt);
        assert_eq!(retained.progress.steps, known.progress.steps);
        assert_eq!(retained.claims, 1);
        assert!(retained.progress.pending());
        assert_eq!(retained.progress.unknown.len(), 1);
        let (trace, _peer) = run.server.finish().await;
        assert_eq!(
            &trace.commands[trace.commands.len() - 6..],
            &[29620, 10300, 10500, 10501, 10502, 10503]
        );
        assert!(trace.states.last().unwrap().1 > 0);
        assert!(trace.states.last().unwrap().0 < expiry);
        assert!(trace.fourth_page_reply.unwrap() < expiry);
        drop(run.permit);
        drop(run.debit);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert_retained_sentinel(&original, &sentinel);
    assert_eq!(stored_row(&original, &receipt).claims, 1);
}

#[tokio::test]
async fn actual_same_day_expiry_before_native_close_keeps_delivered_business_fence() {
    let original = OriginalFixture::new(false);
    let sentinel;
    let receipt;
    {
        let mut run = known_managed_run(&original, 8, false, false).await;
        sentinel = fs::read(original.sentinel()).unwrap();
        receipt = run.permit.id().to_owned();
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let proof = run
            .actor
            .pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                None,
                &delivered,
                &run.cancel,
            )
            .unwrap();
        run.permit.complete(&proof).unwrap();
        assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], true);
        assert!(run.permit.progress().awaiting_native_close);
        assert!(run.permit.progress().native_close.is_none());
        let before = stored_row(&original, &receipt);
        assert_eq!(before.state, "confirmed");
        assert_foreign_fences(&original);
        let expiry = run.original_receive + Duration::from_secs(8);
        tokio::time::sleep_until(tokio::time::Instant::from_std(
            expiry + Duration::from_millis(20),
        ))
        .await;
        let now = run
            .actor
            .native_clock
            .as_ref()
            .unwrap()
            .observation(run.actor.session_nonce)
            .unwrap()
            .server_time(&run.session)
            .unwrap();
        assert_eq!(
            crate::spending::server_day(now).unwrap(),
            run.target.stored().day
        );
        assert!(run
            .actor
            .pass_receipt_close(
                &run.target,
                &receipt,
                run.permit.progress(),
                Some(&delivered),
                &run.cancel,
            )
            .is_err());
        assert_eq!(run.permit.progress(), &before.progress);
        let after = stored_row(&original, &receipt);
        assert_eq!(after.progress_raw, before.progress_raw);
        assert_eq!(after.claims, 1);
        assert!(after.progress.pending());
        assert!(matches!(
            after.progress.terminal,
            Some(Terminal::ManagedDelivery { .. })
        ));
        assert_foreign_fences(&original);
        let (_trace, _peer) = run.server.finish().await;
        drop(run.permit);
        drop(proof);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert_retained_sentinel(&original, &sentinel);
    assert!(
        stored_row(&original, &receipt)
            .progress
            .awaiting_native_close
    );
}

#[tokio::test]
async fn actual_sealed_native_close_commits_exact_evidence_and_only_then_releases_db_fences() {
    let original = OriginalFixture::new(false);
    let receipt;
    {
        let mut run = known_managed_run(&original, 60, false, true).await;
        receipt = run.permit.id().to_owned();
        assert!(run.target.stored().recipe.tracks[0].junior);
        assert!(run.target.stored().recipe.tracks[0].senior);
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let completion = run
            .actor
            .pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                None,
                &delivered,
                &run.cancel,
            )
            .unwrap();
        run.permit.complete(&completion).unwrap();
        let waiting = stored_row(&original, &receipt);
        assert_eq!(waiting.claims, 1);
        assert!(waiting.progress.awaiting_native_close);
        assert!(waiting.progress.pending());
        assert_foreign_fences(&original);
        let expected_hash = stored::hash(waiting.progress_raw.as_bytes());
        let native = run
            .actor
            .pass_receipt_close(
                &run.target,
                &receipt,
                run.permit.progress(),
                Some(&delivered),
                &run.cancel,
            )
            .unwrap();
        let exact_close = native.evidence().clone();
        assert_eq!(exact_close.receipt, receipt);
        assert_eq!(exact_close.progress_sha256, expected_hash);
        assert_eq!(
            exact_close.state_sequence,
            delivered.state(29620).unwrap().sequence()
        );
        exact_close.moment.validate(run.target.stored()).unwrap();
        assert!(exact_close.moment.at_ms > 0);
        assert_foreign_fences(&original);
        run.permit.close_after_native_check(native).unwrap();
        assert!(!run.permit.progress().pending());
        assert!(!run.permit.progress().awaiting_native_close);
        assert_eq!(
            run.permit.progress().native_close.as_ref(),
            Some(&exact_close)
        );
        let closed = stored_row(&original, &receipt);
        assert_eq!(
            closed.target_raw,
            stored::encode(run.target.stored()).unwrap()
        );
        assert_eq!(
            closed.progress_raw,
            stored::encode(run.permit.progress()).unwrap()
        );
        assert_eq!(closed.progress.native_close, Some(exact_close));
        assert_eq!(closed.claims, 1);
        assert_eq!(closed.state, "confirmed");
        assert!(!original.journal().pass_pending().unwrap());
        assert!(original.journal().pass_preflight(7, "ns_300").is_ok());
        assert!(original.journal().check_admission(Domain::Donation).is_ok());
        let (trace, _peer) = run.server.finish().await;
        assert_eq!(
            trace
                .commands
                .iter()
                .filter(|&&command| command == 29622)
                .count(),
            1
        );
        assert!(!trace.commands.contains(&29621));
        drop(run.permit);
        drop(completion);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert!(!original.sentinel().exists());
    assert!(!stored_row(&original, &receipt).progress.pending());
}

#[tokio::test]
async fn actual_native_close_commit_failure_retains_delivered_proof_and_original_sentinel() {
    let original = OriginalFixture::new(false);
    let sentinel;
    let receipt;
    {
        let mut run = known_managed_run(&original, 60, false, false).await;
        sentinel = fs::read(original.sentinel()).unwrap();
        receipt = run.permit.id().to_owned();
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let completion = run
            .actor
            .pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                None,
                &delivered,
                &run.cancel,
            )
            .unwrap();
        run.permit.complete(&completion).unwrap();
        let before = stored_row(&original, &receipt);
        {
            let db = rusqlite::Connection::open(original.journal().pass_path()).unwrap();
            db.execute_batch(
                "CREATE TRIGGER fail_actual_native_close BEFORE UPDATE ON battlepass_runs
                 WHEN NEW.progress_json LIKE '%\"native_close\":{%'
                 BEGIN SELECT RAISE(ABORT,'actual native close commit fixture'); END;",
            )
            .unwrap();
        }
        let native = run
            .actor
            .pass_receipt_close(
                &run.target,
                &receipt,
                run.permit.progress(),
                Some(&delivered),
                &run.cancel,
            )
            .unwrap();
        assert_eq!(
            run.permit.close_after_native_check(native),
            Err(EconomicError::Storage)
        );
        // The injected commit fault has fired. Remove only this fixture trigger
        // before auditing through the ordinary strict schema reader.
        rusqlite::Connection::open(original.journal().pass_path()).unwrap()
            .execute_batch("DROP TRIGGER fail_actual_native_close").unwrap();
        let after = stored_row(&original, &receipt);
        assert_eq!(after.target_raw, before.target_raw);
        assert_eq!(after.progress_raw, before.progress_raw);
        assert_eq!(after.progress, run.permit.progress().clone());
        assert_eq!(after.state, "confirmed");
        assert_eq!(after.claims, 1);
        assert!(after.progress.awaiting_native_close);
        assert!(after.progress.native_close.is_none());
        assert_foreign_fences(&original);
        let (_trace, _peer) = run.server.finish().await;
        drop(run.permit);
        drop(completion);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert_retained_sentinel(&original, &sentinel);
    assert!(stored_row(&original, &receipt).progress.pending());
}

async fn stage_loopback_final_drain(
    actor: &mut Actor,
    peer: &mut TcpStream,
    observation: &PassObservation,
    cancel: &CancellationToken,
    checkpoint: FinalDrain,
    command: u16,
    values: &Value,
) -> u64 {
    actor.pass_check_observation(observation, cancel).unwrap();
    assert!(actor.buffer.is_empty());
    let sent = frame(command, values.clone());
    peer.write_all(&sent).await.unwrap();
    let mut received = vec![0; sent.len()];
    tokio::time::timeout(WAIT, actor.stream.read_exact(&mut received))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received, sent);
    // Defer only real socket bytes; no native packet or authority has been created yet.
    actor.pass_check_observation(observation, cancel).unwrap();
    let cursor = actor.sequence;
    actor.pass_receipt_test_stage_final_drain(checkpoint, received);
    assert!(actor.pass_receipt_test_final_drain_pending());
    cursor
}

fn assert_final_drain_received(
    actor: &Actor,
    cursor: u64,
    command: u16,
    values: &Value,
    flight_active: bool,
) {
    assert!(!actor.pass_receipt_test_final_drain_pending());
    assert_eq!(actor.sequence, cursor.checked_add(1).unwrap());
    let packet = actor
        .cache
        .iter()
        .find(|packet| packet.sequence == actor.sequence)
        .unwrap();
    assert_eq!(packet.command, command);
    assert_eq!(packet.data.as_ref(), Some(values));
    assert!(packet.tail.is_empty());
    assert_eq!(actor.pass_receipt_test_has_flight(), flight_active);
}

async fn actual_final_completion_resource_change(command: u16, values: Value) {
    let original = OriginalFixture::new(true);
    let sentinel;
    let receipt;
    {
        let mut run = known_managed_run(&original, 60, true, false).await;
        sentinel = fs::read(original.sentinel()).unwrap();
        receipt = run.permit.id().to_owned();
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let before = stored_row(&original, &receipt);
        assert_eq!(before.state, "state_confirmed");
        assert_eq!(before.claims, 1);
        assert!(before
            .progress
            .steps
            .iter()
            .all(|step| step.ack.is_some() && step.after.is_some()));
        assert!(before.progress.debit().is_some());
        assert!(before.progress.terminal.is_none());
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        let (trace, mut peer) = run.server.finish().await;
        assert_eq!(
            trace
                .commands
                .iter()
                .filter(|&&value| value == 29621)
                .count(),
            1
        );
        assert_eq!(
            trace
                .commands
                .iter()
                .filter(|&&value| value == 29622)
                .count(),
            1
        );
        let cursor = stage_loopback_final_drain(
            &mut run.actor,
            &mut peer,
            &delivered,
            &run.cancel,
            FinalDrain::ManagedCompletion,
            command,
            &values,
        )
        .await;
        assert!(run
            .actor
            .pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                run.debit.as_ref(),
                &delivered,
                &run.cancel,
            )
            .is_err());
        assert_final_drain_received(&run.actor, cursor, command, &values, true);
        assert!(run.session.is_connected());
        assert_eq!(
            run.actor.pass_check_observation(&delivered, &run.cancel),
            Err(Cause::ScopeChanged)
        );
        assert_eq!(run.permit.progress(), &before.progress);
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], false);
        let after = stored_row(&original, &receipt);
        assert_eq!(after.target_raw, before.target_raw);
        assert_eq!(after.progress_raw, before.progress_raw);
        assert_eq!(after.claims, 1);
        assert!(after.progress.pending());
        assert!(after.progress.terminal.is_none());
        assert!(after.progress.native_close.is_none());
        assert_foreign_fences(&original);
        drop(run.permit);
        drop(run.debit);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert_retained_sentinel(&original, &sentinel);
    let retained = stored_row(&original, &receipt);
    assert_eq!(retained.claims, 1);
    assert!(retained.progress.debit().is_some());
    assert!(retained.progress.terminal.is_none());
}

async fn actual_final_close_resource_change(command: u16, values: Value) {
    let original = OriginalFixture::new(true);
    let sentinel;
    let receipt;
    {
        let mut run = known_managed_run(&original, 60, true, false).await;
        sentinel = fs::read(original.sentinel()).unwrap();
        receipt = run.permit.id().to_owned();
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let completion = run
            .actor
            .pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                run.debit.as_ref(),
                &delivered,
                &run.cancel,
            )
            .unwrap();
        run.permit.complete(&completion).unwrap();
        let before = stored_row(&original, &receipt);
        assert_eq!(before.state, "confirmed");
        assert_eq!(before.claims, 1);
        assert!(before.progress.debit().is_some());
        assert!(before.progress.awaiting_native_close);
        assert!(before.progress.native_close.is_none());
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], true);
        assert_foreign_fences(&original);
        let (trace, mut peer) = run.server.finish().await;
        assert_eq!(
            trace
                .commands
                .iter()
                .filter(|&&value| value == 29621)
                .count(),
            1
        );
        assert_eq!(
            trace
                .commands
                .iter()
                .filter(|&&value| value == 29622)
                .count(),
            1
        );
        let cursor = stage_loopback_final_drain(
            &mut run.actor,
            &mut peer,
            &delivered,
            &run.cancel,
            FinalDrain::Close,
            command,
            &values,
        )
        .await;
        assert!(run
            .actor
            .pass_receipt_close(
                &run.target,
                &receipt,
                run.permit.progress(),
                Some(&delivered),
                &run.cancel,
            )
            .is_err());
        assert_final_drain_received(&run.actor, cursor, command, &values, true);
        assert!(run.session.is_connected());
        assert_eq!(
            run.actor.pass_check_observation(&delivered, &run.cancel),
            Err(Cause::ScopeChanged)
        );
        assert_eq!(run.permit.progress(), &before.progress);
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], true);
        let after = stored_row(&original, &receipt);
        assert_eq!(after.target_raw, before.target_raw);
        assert_eq!(after.progress_raw, before.progress_raw);
        assert_eq!(after.claims, 1);
        assert!(after.progress.pending());
        assert!(after.progress.awaiting_native_close);
        assert!(after.progress.native_close.is_none());
        assert!(matches!(
            after.progress.terminal,
            Some(Terminal::ManagedDelivery { .. })
        ));
        assert_foreign_fences(&original);
        drop(run.permit);
        drop(completion);
        drop(run.debit);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert_retained_sentinel(&original, &sentinel);
    let retained = stored_row(&original, &receipt);
    assert_eq!(retained.claims, 1);
    assert!(retained.progress.debit().is_some());
    assert!(retained.progress.awaiting_native_close);
    assert!(retained.progress.native_close.is_none());
}

#[tokio::test]
async fn actual_final_completion_drain_holiday_update_refuses_old_delivery_and_keeps_fences() {
    actual_final_completion_resource_change(10351, holiday(17)).await;
}

#[tokio::test]
async fn actual_final_completion_drain_changed_asset_refuses_old_delivery_and_keeps_fences() {
    actual_final_completion_resource_change(
        10305,
        json!({
            "assets":[{"label":3,"val":4849}],
        }),
    )
    .await;
}

#[tokio::test]
async fn actual_final_close_drain_holiday_update_refuses_close_and_keeps_delivered_fences() {
    actual_final_close_resource_change(10351, holiday(17)).await;
}

#[tokio::test]
async fn actual_final_close_drain_changed_asset_refuses_close_and_keeps_delivered_fences() {
    actual_final_close_resource_change(
        10305,
        json!({
            "assets":[{"label":3,"val":4849}],
        }),
    )
    .await;
}

async fn actual_unchanged_final_drain(checkpoint: FinalDrain) {
    let original = OriginalFixture::new(true);
    let receipt;
    {
        let mut run = known_managed_run(&original, 60, true, false).await;
        receipt = run.permit.id().to_owned();
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let (_trace, mut peer) = run.server.finish().await;
        let values = json!({"assets":[{"label":3,"val":4850}]});
        let completion_cursor = if checkpoint == FinalDrain::ManagedCompletion {
            Some(
                stage_loopback_final_drain(
                    &mut run.actor,
                    &mut peer,
                    &delivered,
                    &run.cancel,
                    checkpoint,
                    10305,
                    &values,
                )
                .await,
            )
        } else {
            None
        };
        let completion = run
            .actor
            .pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                run.debit.as_ref(),
                &delivered,
                &run.cancel,
            )
            .unwrap();
        if let Some(cursor) = completion_cursor {
            assert_final_drain_received(&run.actor, cursor, 10305, &values, true);
        }
        run.permit.complete(&completion).unwrap();
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], true);
        assert_foreign_fences(&original);
        let close_cursor = if checkpoint == FinalDrain::Close {
            Some(
                stage_loopback_final_drain(
                    &mut run.actor,
                    &mut peer,
                    &delivered,
                    &run.cancel,
                    checkpoint,
                    10305,
                    &values,
                )
                .await,
            )
        } else {
            None
        };
        let native = run
            .actor
            .pass_receipt_close(
                &run.target,
                &receipt,
                run.permit.progress(),
                Some(&delivered),
                &run.cancel,
            )
            .unwrap();
        if let Some(cursor) = close_cursor {
            assert_final_drain_received(&run.actor, cursor, 10305, &values, false);
        }
        assert!(!run.actor.pass_receipt_test_has_flight());
        run.permit.close_after_native_check(native).unwrap();
        assert!(!run.permit.progress().pending());
        assert_eq!(
            run.permit.progress().confirmed_claims(run.target.stored()),
            1
        );
        assert!(run.permit.progress().debit().is_some());
        assert!(run.permit.progress().native_close.is_some());
        assert!(!original.journal().pass_pending().unwrap());
        drop(run.permit);
        drop(completion);
        drop(run.debit);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    assert!(!original.sentinel().exists());
    let closed = stored_row(&original, &receipt);
    assert_eq!(closed.claims, 1);
    assert!(!closed.progress.pending());
    assert!(closed.progress.native_close.is_some());
}

#[tokio::test]
async fn actual_final_completion_drain_unchanged_asset_allows_delivery_and_sealed_close() {
    actual_unchanged_final_drain(FinalDrain::ManagedCompletion).await;
}

#[tokio::test]
async fn actual_final_close_drain_unchanged_asset_allows_exact_commit_and_release() {
    actual_unchanged_final_drain(FinalDrain::Close).await;
}

async fn actual_final_observation_clock(checkpoint: FinalDrain, expired: bool) {
    let original = OriginalFixture::new(true);
    let sentinel;
    let receipt;
    {
        let mut run = known_managed_run(&original, 120, true, false).await;
        sentinel = fs::read(original.sentinel()).unwrap();
        receipt = run.permit.id().to_owned();
        let delivered = run
            .actor
            .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
            .await
            .unwrap();
        let close = checkpoint == FinalDrain::CloseObservation;
        if close {
            let completion = run
                .actor
                .pass_receipt_complete_managed(
                    &run.target,
                    &receipt,
                    run.permit.progress(),
                    run.debit.as_ref(),
                    &delivered,
                    &run.cancel,
                )
                .unwrap();
            run.permit.complete(&completion).unwrap();
        }
        let before = stored_row(&original, &receipt);
        let deadline = run.target.stored().deadline.unwrap();
        let sample = if expired { deadline } else { deadline - 30 };
        assert_eq!(
            crate::spending::server_day(sample as i64).unwrap(),
            run.target.stored().day
        );
        assert!(
            run.actor
                .native_clock
                .as_ref()
                .unwrap()
                .server_time()
                .unwrap()
                < sample as i64
        );
        let (_trace, mut peer) = run.server.finish().await;
        let values = json!({"time":sample});
        let cursor = stage_loopback_final_drain(
            &mut run.actor,
            &mut peer,
            &delivered,
            &run.cancel,
            checkpoint,
            1199,
            &values,
        )
        .await;
        if close {
            let proof = run.actor.pass_receipt_close(
                &run.target,
                &receipt,
                run.permit.progress(),
                Some(&delivered),
                &run.cancel,
            );
            if expired {
                assert!(proof.is_err());
            } else {
                let proof = proof.unwrap();
                assert!(proof.evidence().moment.now >= sample as i64);
                assert!(proof.evidence().moment.now < deadline as i64);
                run.permit.close_after_native_check(proof).unwrap();
            }
        } else {
            let completion = run.actor.pass_receipt_complete_managed(
                &run.target,
                &receipt,
                run.permit.progress(),
                run.debit.as_ref(),
                &delivered,
                &run.cancel,
            );
            if expired {
                assert!(completion.is_err());
            } else {
                let completion = completion.unwrap();
                match completion.terminal() {
                    Terminal::ManagedDelivery { published, .. } => {
                        assert!(published.now >= sample as i64);
                        assert!(published.now < deadline as i64);
                    }
                    _ => panic!("managed completion required"),
                }
                run.permit.complete(&completion).unwrap();
                let proof = run
                    .actor
                    .pass_receipt_close(
                        &run.target,
                        &receipt,
                        run.permit.progress(),
                        Some(&delivered),
                        &run.cancel,
                    )
                    .unwrap();
                run.permit.close_after_native_check(proof).unwrap();
            }
        }
        assert_final_drain_received(&run.actor, cursor, 1199, &values, expired);
        // Time changed without invalidating the resources, so refusal must be deadline-specific.
        run.actor
            .pass_check_observation(&delivered, &run.cancel)
            .unwrap();
        assert!(
            run.actor
                .native_clock
                .as_ref()
                .unwrap()
                .server_time()
                .unwrap()
                >= sample as i64
        );
        assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
        let after = stored_row(&original, &receipt);
        assert_eq!(after.claims, 1);
        assert!(after.progress.debit().is_some());
        if expired {
            assert_eq!(after.target_raw, before.target_raw);
            assert_eq!(after.progress_raw, before.progress_raw);
            assert_eq!(run.permit.progress(), &before.progress);
            assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], close);
            assert_eq!(after.progress.awaiting_native_close, close);
            assert!(after.progress.pending());
            assert!(after.progress.native_close.is_none());
            assert_foreign_fences(&original);
        } else {
            assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], true);
            assert!(!after.progress.pending());
            assert!(after.progress.native_close.is_some());
        }
        drop(run.permit);
        drop(run.debit);
        drop(run.target);
        drop(run.actor);
        drop(run.session);
    }
    if expired {
        assert_retained_sentinel(&original, &sentinel);
    } else {
        assert!(!original.sentinel().exists());
    }
}

#[tokio::test]
async fn actual_final_completion_full_check_clock_expiry_refuses_with_resources_still_current() {
    actual_final_observation_clock(FinalDrain::ManagedObservation, true).await;
}

#[tokio::test]
async fn actual_final_close_full_check_clock_expiry_keeps_delivered_fence() {
    actual_final_observation_clock(FinalDrain::CloseObservation, true).await;
}

#[tokio::test]
async fn actual_final_completion_full_check_predeadline_clock_records_latest_moment() {
    actual_final_observation_clock(FinalDrain::ManagedObservation, false).await;
}

#[tokio::test]
async fn actual_final_close_full_check_predeadline_clock_allows_exact_release() {
    actual_final_observation_clock(FinalDrain::CloseObservation, false).await;
}

struct PreparedStep {
    _session: Session,
    actor: Actor,
    scope: RunScope,
    cancel: CancellationToken,
    server: ReceiptDriver,
    target: NativeTarget,
    permit: PassPermit,
    ack_packet: Option<Packet>,
}

async fn prepared_step(original: &OriginalFixture, receive: bool) -> PreparedStep {
    let Fixture {
        session,
        mut actor,
        peer,
        scope,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original
        .admission
        .battlepass_origin(
            ACCOUNT,
            CHANNEL,
            &role(),
            &session,
            &scope,
            &clock,
            Entry::Canonical,
        )
        .unwrap();
    let server = receipt_driver(
        peer,
        actor.index as usize,
        original.options.clone(),
        60,
        true,
        false,
    );
    let observation = actor
        .observe_battlepass(&scope, ReadSelection::MemeOnly, &cancel)
        .await
        .unwrap();
    let target = actor
        .pass_receipt_target(admission, observation, 29620, Intent::Unlock, 50, &cancel)
        .unwrap();
    let mut permit = target
        .admission()
        .journal()
        .reserve_pass(target.clone())
        .unwrap();
    let step = actor.pass_receipt_first(&target, &cancel).unwrap();
    let wire = actor.pass_receipt_wire(&target, &step, &cancel).unwrap();
    let owner = permit.handoff(wire).unwrap();
    actor
        .pass_receipt_begin(owner, &target, &step, &cancel)
        .unwrap();
    let action = target
        .stored()
        .target_for(step.fact(), step.index())
        .unwrap();
    let body = actor
        .codec
        .encode(action.command(), action.values())
        .unwrap();
    let ack_packet = if receive {
        Some(
            tokio::time::timeout(
                WAIT,
                actor.perform(action.command(), &body, action.command(), None),
            )
            .await
            .unwrap()
            .unwrap(),
        )
    } else {
        tokio::time::timeout(WAIT, actor.send(action.command(), &body))
            .await
            .unwrap()
            .unwrap();
        // The native ACK is ready on the real socket but has not been received.
        tokio::time::timeout(WAIT, actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        None
    };
    PreparedStep {
        _session: session,
        actor,
        scope,
        cancel,
        server,
        target,
        permit,
        ack_packet,
    }
}

fn request_shutdown(actor: &Actor, cancel: &CancellationToken, stop: bool) {
    if stop {
        actor.stop.cancel();
    } else {
        cancel.cancel();
    }
}

async fn actual_received_ack_shutdown(stop: bool) {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let sentinel = fs::read(original.sentinel()).unwrap();
    let cursor = run.actor.sequence;
    request_shutdown(&run.actor, &run.cancel, stop);
    let proof = run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .unwrap();
    assert_eq!(
        proof.ack().sequence,
        run.ack_packet.as_ref().unwrap().sequence
    );
    run.permit.record_ack(&proof).unwrap();
    assert_eq!(run.actor.sequence, cursor);
    let saved = stored_row(&original, &receipt);
    assert_eq!(saved.progress.steps[0].ack.as_ref(), Some(proof.ack()));
    assert!(saved.progress.steps[0].after.is_none());
    assert!(saved.progress.pending());
    assert!(run
        .actor
        .pass_receipt_confirm_state(&run.target, &run.cancel)
        .await
        .is_err());
    assert_eq!(run.actor.sequence, cursor);
    let (trace, _peer) = run.server.finish().await;
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29621)
            .count(),
        1
    );
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29620)
            .count(),
        1
    );
    assert_retained_sentinel(&original, &sentinel);
}

#[tokio::test]
async fn actual_ack_received_then_cancel_is_durably_recorded_without_new_input() {
    actual_received_ack_shutdown(false).await;
}

#[tokio::test]
async fn actual_ack_received_then_actor_stop_is_durably_recorded_without_new_input() {
    actual_received_ack_shutdown(true).await;
}

async fn actual_received_state_shutdown(stop: bool) {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let sentinel = fs::read(original.sentinel()).unwrap();
    let ack = run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .unwrap();
    run.permit.record_ack(&ack).unwrap();
    run.actor
        .pass_receipt_test_shutdown_after_state(run.cancel.clone(), stop);
    let proof = run
        .actor
        .pass_receipt_confirm_state(&run.target, &run.cancel)
        .await
        .unwrap();
    assert!(run.cancel.is_cancelled() || run.actor.stop.is_cancelled());
    assert!(proof.after().frame.sequence > run.ack_packet.as_ref().unwrap().sequence);
    let cursor = run.actor.sequence;
    run.permit.record_state(&proof).unwrap();
    assert_eq!(run.actor.sequence, cursor);
    let saved = stored_row(&original, &receipt);
    assert_eq!(saved.progress.steps[0].after.as_ref(), Some(proof.after()));
    assert_eq!(saved.progress.steps[0].ack.as_ref(), Some(ack.ack()));
    assert!(saved.progress.debit().is_none());
    assert!(saved.progress.pending());
    let (trace, _peer) = run.server.finish().await;
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29620)
            .count(),
        2
    );
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29621)
            .count(),
        1
    );
    assert_retained_sentinel(&original, &sentinel);
}

#[tokio::test]
async fn actual_independent_state_received_then_cancel_is_durably_recorded() {
    actual_received_state_shutdown(false).await;
}

#[tokio::test]
async fn actual_independent_state_received_then_actor_stop_is_durably_recorded() {
    actual_received_state_shutdown(true).await;
}

async fn actual_received_debit_shutdown(stop: bool) {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let sentinel = fs::read(original.sentinel()).unwrap();
    let ack = run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .unwrap();
    run.permit.record_ack(&ack).unwrap();
    let state = run
        .actor
        .pass_receipt_confirm_state(&run.target, &run.cancel)
        .await
        .unwrap();
    run.permit.record_state(&state).unwrap();
    let observed = run
        .actor
        .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
        .await
        .unwrap();
    let proof = run
        .actor
        .pass_receipt_debit(&run.target, &state, &observed, &run.cancel)
        .unwrap();
    let before = stored_row(&original, &receipt);
    request_shutdown(&run.actor, &run.cancel, stop);
    assert!(run
        .actor
        .pass_receipt_debit(&run.target, &state, &observed, &run.cancel,)
        .is_err());
    let saved = stored_row(&original, &receipt);
    assert!(saved.progress.debit().is_none());
    assert!(run.permit.evidence()["confirmedDebit"].is_null());
    assert!(saved.progress.pending());
    assert_eq!(saved.progress_raw, before.progress_raw);
    run.permit.record_debit(&proof).unwrap();
    assert_eq!(run.permit.evidence()["confirmedDebit"], 150);
    assert_eq!(
        stored_row(&original, &receipt).progress.debit(),
        Some(proof.resources())
    );
    let (trace, _peer) = run.server.finish().await;
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29621)
            .count(),
        1
    );
    assert!(!trace.commands.contains(&29622));
    assert_retained_sentinel(&original, &sentinel);
}

#[tokio::test]
async fn actual_debit_after_cancel_refuses_new_proof_but_saves_returned_proof() {
    actual_received_debit_shutdown(false).await;
}

#[tokio::test]
async fn actual_debit_after_actor_stop_refuses_new_proof_but_saves_returned_proof() {
    actual_received_debit_shutdown(true).await;
}

async fn actual_received_delivery_shutdown(stop: bool) {
    let original = OriginalFixture::new(true);
    let mut run = known_managed_run(&original, 60, true, false).await;
    let receipt = run.permit.id().to_owned();
    let sentinel = fs::read(original.sentinel()).unwrap();
    let delivered = run
        .actor
        .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
        .await
        .unwrap();
    let completion = run
        .actor
        .pass_receipt_complete_managed(
            &run.target,
            &receipt,
            run.permit.progress(),
            run.debit.as_ref(),
            &delivered,
            &run.cancel,
        )
        .unwrap();
    let before = stored_row(&original, &receipt);
    request_shutdown(&run.actor, &run.cancel, stop);
    assert!(run
        .actor
        .pass_receipt_complete_managed(
            &run.target,
            &receipt,
            run.permit.progress(),
            run.debit.as_ref(),
            &delivered,
            &run.cancel,
        )
        .is_err());
    let saved = stored_row(&original, &receipt);
    assert!(saved.progress.terminal.is_none());
    assert!(!saved.progress.awaiting_native_close);
    assert!(saved.progress.native_close.is_none());
    assert_eq!(run.permit.evidence()["verifiedResourceDelivery"], false);
    assert_eq!(saved.progress_raw, before.progress_raw);
    run.permit.complete(&completion).unwrap();
    let known = stored_row(&original, &receipt);
    assert!(matches!(
        known.progress.terminal,
        Some(Terminal::ManagedDelivery { .. })
    ));
    assert!(known.progress.awaiting_native_close);
    assert!(known.progress.native_close.is_none());
    assert!(run
        .actor
        .pass_receipt_close(
            &run.target,
            &receipt,
            run.permit.progress(),
            Some(&delivered),
            &run.cancel,
        )
        .is_err());
    assert_eq!(
        stored_row(&original, &receipt).progress_raw,
        known.progress_raw
    );
    let (trace, _peer) = run.server.finish().await;
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29621)
            .count(),
        1
    );
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29622)
            .count(),
        1
    );
    assert_retained_sentinel(&original, &sentinel);
}

#[tokio::test]
async fn actual_delivery_after_cancel_refuses_new_completion_but_saves_returned_completion() {
    actual_received_delivery_shutdown(false).await;
}

#[tokio::test]
async fn actual_delivery_after_actor_stop_refuses_new_completion_but_saves_returned_completion() {
    actual_received_delivery_shutdown(true).await;
}

#[tokio::test]
async fn actual_cancellation_before_ack_receive_refuses_and_keeps_attempted_pending() {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, false).await;
    let receipt = run.permit.id().to_owned();
    let before = stored_row(&original, &receipt);
    let cursor = run.actor.sequence;
    run.cancel.cancel();
    assert!(run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .is_err());
    assert!(run
        .actor
        .pass_receipt_confirm_state(&run.target, &run.cancel)
        .await
        .is_err());
    assert_eq!(run.actor.sequence, cursor);
    let saved = stored_row(&original, &receipt);
    assert_eq!(saved.progress_raw, before.progress_raw);
    assert!(saved.progress.steps[0].ack.is_none());
    assert!(saved.progress.pending());
    let (trace, _peer) = run.server.finish().await;
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29621)
            .count(),
        1
    );
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29620)
            .count(),
        1
    );
}

#[tokio::test]
async fn actual_cancellation_before_independent_state_send_preserves_only_known_ack() {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let ack = run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .unwrap();
    run.permit.record_ack(&ack).unwrap();
    let before = stored_row(&original, &receipt);
    let cursor = run.actor.sequence;
    run.cancel.cancel();
    assert!(run
        .actor
        .pass_receipt_confirm_state(&run.target, &run.cancel)
        .await
        .is_err());
    assert_eq!(run.actor.sequence, cursor);
    assert_eq!(
        stored_row(&original, &receipt).progress_raw,
        before.progress_raw
    );
    let (trace, _peer) = run.server.finish().await;
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29620)
            .count(),
        1
    );
}

async fn remember_loopback(actor: &mut Actor, peer: &mut TcpStream, bytes: Vec<u8>) {
    peer.write_all(&bytes).await.unwrap();
    let packet = tokio::time::timeout(
        WAIT,
        super::super::read_packet(
            &mut actor.stream,
            &mut actor.buffer,
            &actor.codec,
            &mut actor.sequence,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let _ = actor.remember(packet);
}

async fn actual_ack_shutdown_invalid_input(bytes: Vec<u8>) {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let before = stored_row(&original, &receipt);
    let (_trace, mut peer) = run.server.finish().await;
    remember_loopback(&mut run.actor, &mut peer, bytes).await;
    run.cancel.cancel();
    let cursor = run.actor.sequence;
    assert!(run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .is_err());
    assert_eq!(run.actor.sequence, cursor);
    assert_eq!(
        stored_row(&original, &receipt).progress_raw,
        before.progress_raw
    );
    assert_foreign_fences(&original);
}

#[tokio::test]
async fn actual_received_ack_after_cancel_refuses_foreign_actor_without_input() {
    let original = OriginalFixture::new(true);
    let run = prepared_step(&original, true).await;
    let Fixture {
        session: _session,
        mut actor,
        peer: _peer,
        scope: _,
        cancel,
    } = fixture(&frame(10350, holiday(10))).await;
    cancel.cancel();
    let cursor = actor.sequence;
    assert!(actor.pass_receipt_ack(&run.target, &cancel).is_err());
    assert_eq!(actor.sequence, cursor);
    let (_trace, _peer) = run.server.finish().await;
}

#[tokio::test]
async fn actual_received_ack_after_cancel_refuses_changed_native_role() {
    actual_ack_shutdown_invalid_input(frame(
        10301,
        json!({
            "rid":7,"srv_id":"ns_300","name":"Foreign","lev":80,
        }),
    ))
    .await;
}

#[tokio::test]
async fn actual_received_ack_after_cancel_refuses_activity_reset_epoch() {
    actual_ack_shutdown_invalid_input(frame(16607, json!({"type":0}))).await;
}

#[tokio::test]
async fn actual_received_ack_after_cancel_refuses_malformed_activity_packet() {
    actual_ack_shutdown_invalid_input(codec::frame(16607, &[]).unwrap()).await;
}

#[tokio::test]
async fn actual_received_ack_after_cancel_refuses_partial_native_input() {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let before = stored_row(&original, &receipt);
    let (_trace, mut peer) = run.server.finish().await;
    let full = frame(16607, json!({"type":0}));
    peer.write_all(&full[..3]).await.unwrap();
    tokio::time::timeout(WAIT, run.actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    assert!(run.actor.drain_scope_input().is_err());
    assert_eq!(run.actor.buffer.len(), 3);
    run.cancel.cancel();
    let cursor = run.actor.sequence;
    assert!(run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .is_err());
    assert_eq!(run.actor.sequence, cursor);
    assert_eq!(run.actor.buffer.len(), 3);
    assert_eq!(
        stored_row(&original, &receipt).progress_raw,
        before.progress_raw
    );
}

async fn actual_delivery_shutdown_invalid_input(command: u16, values: Value) {
    let original = OriginalFixture::new(true);
    let mut run = known_managed_run(&original, 60, true, false).await;
    let receipt = run.permit.id().to_owned();
    let delivered = run
        .actor
        .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
        .await
        .unwrap();
    let before = stored_row(&original, &receipt);
    let (_trace, mut peer) = run.server.finish().await;
    remember_loopback(&mut run.actor, &mut peer, frame(command, values)).await;
    run.cancel.cancel();
    let cursor = run.actor.sequence;
    assert!(run
        .actor
        .pass_receipt_complete_managed(
            &run.target,
            &receipt,
            run.permit.progress(),
            run.debit.as_ref(),
            &delivered,
            &run.cancel,
        )
        .is_err());
    assert_eq!(run.actor.sequence, cursor);
    assert_eq!(
        stored_row(&original, &receipt).progress_raw,
        before.progress_raw
    );
    assert_foreign_fences(&original);
}

#[tokio::test]
async fn actual_delivery_after_cancel_refuses_changed_resource_and_keeps_known_claims() {
    actual_delivery_shutdown_invalid_input(
        10305,
        json!({
            "assets":[{"label":3,"val":4849}],
        }),
    )
    .await;
}

#[tokio::test]
async fn actual_delivery_after_cancel_refuses_deadline_and_keeps_known_claims() {
    let original = OriginalFixture::new(true);
    let mut run = known_managed_run(&original, 60, true, false).await;
    let receipt = run.permit.id().to_owned();
    let delivered = run
        .actor
        .observe_battlepass(&run.scope, ReadSelection::MemeOnly, &run.cancel)
        .await
        .unwrap();
    let before = stored_row(&original, &receipt);
    let deadline = run.target.stored().deadline.unwrap();
    let (_trace, mut peer) = run.server.finish().await;
    remember_loopback(
        &mut run.actor,
        &mut peer,
        frame(1199, json!({"time":deadline})),
    )
    .await;
    run.cancel.cancel();
    assert!(run
        .actor
        .pass_receipt_complete_managed(
            &run.target,
            &receipt,
            run.permit.progress(),
            run.debit.as_ref(),
            &delivered,
            &run.cancel,
        )
        .is_err());
    assert_eq!(
        stored_row(&original, &receipt).progress_raw,
        before.progress_raw
    );
    assert_foreign_fences(&original);
}

#[tokio::test]
async fn actual_delivery_after_cancel_refuses_native_disconnect_and_keeps_known_claims() {
    actual_delivery_shutdown_invalid_input(
        10310,
        json!({
            "is_show":0,"msg":"loopback closed",
        }),
    )
    .await;
}

#[tokio::test]
async fn actual_known_ack_after_deadline_and_cancel_is_saved_without_reopening_actions() {
    let original = OriginalFixture::new(true);
    let mut run = prepared_step(&original, true).await;
    let receipt = run.permit.id().to_owned();
    let deadline = run.target.stored().deadline.unwrap();
    let (_trace, mut peer) = run.server.finish().await;
    remember_loopback(
        &mut run.actor,
        &mut peer,
        frame(1199, json!({"time":deadline})),
    )
    .await;
    run.cancel.cancel();
    let cursor = run.actor.sequence;
    let ack = run
        .actor
        .pass_receipt_ack(&run.target, &run.cancel)
        .unwrap();
    run.permit.record_ack(&ack).unwrap();
    assert_eq!(run.actor.sequence, cursor);
    assert!(run
        .actor
        .pass_receipt_confirm_state(&run.target, &run.cancel)
        .await
        .is_err());
    let saved = stored_row(&original, &receipt);
    assert_eq!(saved.progress.steps[0].ack.as_ref(), Some(ack.ack()));
    assert!(saved.progress.steps[0].after.is_none());
    assert!(saved.progress.pending());
}
