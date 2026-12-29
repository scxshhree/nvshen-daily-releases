use super::*;
use crate::stonedun::StonedunCommand;
use std::sync::{atomic::{AtomicBool, Ordering}, Barrier};

const NOW: i64 = 1_793_621_877;

fn receive(sequence: u64, command: u16, value: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet { command, sequence, body:body.into(), data:Some(decoded.data), tail:vec![].into() }
}
fn fact(packet: &Packet) -> Value {
    json!({"command":packet.command,"sequence":packet.sequence,
        "bodySha256":hash(&packet.body),"data":packet.data})
}
fn counters(count: u8) -> Value {
    json!((1..=6).map(|kind| json!({"type":kind,"day_num":count})).collect::<Vec<_>>())
}
fn state_value(count: u8, passed: &[u32]) -> Value {
    json!({"list":counters(count),
        "pass_list":passed.iter().map(|id|json!({"id":id})).collect::<Vec<_>>()})
}
fn options() -> Value {
    json!({"star_full":true,"clear_free":true,"sweep":true,
        "do_challenge":true,"max_sweep":6,"dun_id":1,"dry_run":false})
}

struct Fixture {
    _temp: tempfile::TempDir,
    journal: Journal,
    before: Before,
    owner: Arc<Owner>,
}
impl Fixture {
    fn free_sweep() -> Self { Self::new(1, 0, Some(101)) }
    fn paid_sweep() -> Self { Self::new(6, 2, Some(609)) }
    fn challenge() -> Self { Self::new(1, 0, None) }
    fn new(kind: u8, used: u8, passed: Option<u32>) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("diamond_spending.sqlite3");
        let role = receive(1,10301,json!({
            "rid":7,"srv_id":"ns_300","name":"StonedunReceiptFixture",
            "lev":110,"vip_lev":13,"power":1,"max_power":u32::MAX
        }));
        let stats = StonedunStats::from_packets(Codec::bundled().unwrap(), &role, None).unwrap();
        let state = receive(2,13030,state_value(used,&passed.into_iter().collect::<Vec<_>>()));
        let state = StonedunState::from_packet(
            Codec::bundled().unwrap(),&state,&StonedunRules::bundled().unwrap(),Some(110),
        ).unwrap();
        let idle = StonedunCombatState::from_packet(
            Codec::bundled().unwrap(),&receive(3,20030,json!({"is_in_combat":0})),
        ).unwrap();
        let planner = StonedunPlanner::new(
            StonedunRules::bundled().unwrap(),StonedunOptions::parse_normalized(&options()).unwrap(),
        );
        let proposal = match planner.plan_kind(&state,&stats,Some(&idle),kind,0).unwrap() {
            StonedunNext::Proposal(value) => *value,
            value => panic!("{value:?}"),
        };
        let policy = crate::spending::Policy::default();
        let identity = crate::spending::identity("receipt-account","official",7,"ns_300").unwrap();
        let before = Before {
            schema:1,journal:path.clone(),
            origin:OriginalSource {
                account:"receipt-account".into(),channel:"official".into(),
                rid:7,server:"ns_300".into(),name:"StonedunReceiptFixture".into(),
                accounts:Source {path:temp.path().join("accounts.enc"),sha256:"A".repeat(64)},
                settings:Source {path:temp.path().join("settings.enc"),sha256:"B".repeat(64)},
                imported:Some(Source {path:temp.path().join("legacy"),sha256:"C".repeat(64)}),
                saved_options:options(),saved_policy:serde_json::to_value(&policy).unwrap(),
                policy_sha256:hash(raw(&policy).unwrap().as_bytes()),
            },
            run_owner:uuid::Uuid::new_v4(),attempt_owner:uuid::Uuid::new_v4(),
            day:crate::spending::server_day(NOW).unwrap(),native_timestamp:NOW,
            native_clock:fact(&receive(5,1199,json!({"time":NOW}))),
            request_body:Codec::bundled().unwrap().encode(
                proposal.command().id(),&proposal.request_values(),
            ).unwrap(),
            proposal:proposal.evidence(),
            wallet:fact(&receive(4,10302,json!({"gold":5000,"red_gold":0,"coin":10000}))),
            validated_proposal:std::sync::OnceLock::new(),
        };
        let owner = Arc::new(Owner {
            session:SessionNonce::generate(),attempt:before.attempt_owner,run:before.run_owner,
            native:None,
            before_sha256:before.digest().unwrap(),fixture:std::sync::Mutex::new(true),
        });
        Self {_temp:temp,journal:Journal::for_role(&path,&identity,7,"ns_300").unwrap(),before,owner}
    }
    fn original(&self) -> OriginalAttempt {
        OriginalAttempt {before:self.before.clone(),owner:Arc::clone(&self.owner)}
    }
    fn fresh_attempt(&self) -> OriginalAttempt {
        let mut before = self.before.clone();
        before.attempt_owner = uuid::Uuid::new_v4();
        let owner = Arc::new(Owner {
            session:SessionNonce::generate(),attempt:before.attempt_owner,run:before.run_owner,
            native:None,
            before_sha256:before.digest().unwrap(),fixture:std::sync::Mutex::new(true),
        });
        OriginalAttempt {before,owner}
    }
    fn ack(&self) -> ActorAck {
        let command = self.before.proposal().unwrap().command().id();
        let id = self.before.proposal().unwrap().stage().id();
        let data = if command == 13032 {json!({"code":1,"msg":"","id":id})}
            else {json!({"code":1,"msg":""})};
        ActorAck {owner:Arc::clone(&self.owner),ack:Ack {wire_cursor:5,packet:fact(&receive(6,command,data))}}
    }
    fn known(&self, result: Option<u8>) -> ActorKnown {
        let proposal = self.before.proposal().unwrap();
        let mut after = self.before.proposal["before"]["canonicalState"].clone();
        for row in after["list"].as_array_mut().unwrap() {
            if row["type"] == proposal.stage().kind() {
                row["day_num"] = json!(proposal.attempt_index());
            }
        }
        if result == Some(1) {
            after["pass_list"].as_array_mut().unwrap().push(json!({"id":proposal.stage().id()}));
        }
        ActorKnown {
            owner:Arc::clone(&self.owner),
            known:Known {
                after:fact(&receive(8,13030,after)),
                battle:result.map(|result|fact(&receive(7,20006,json!({"combat_type":14,"result":result})))),
                native_clock:fact(&receive(9,1199,json!({"time":NOW}))),
            },
        }
    }
    fn known_at(
        &self, result: Option<u8>, result_sequence: u64, after_sequence: u64, clock_sequence: u64,
    ) -> ActorKnown {
        let mut known = self.known(result);
        known.known.after = fact(&receive(after_sequence,13030,known.known.after["data"].clone()));
        known.known.battle = result.map(|result|fact(&receive(
            result_sequence,20006,json!({"combat_type":14,"result":result}),
        )));
        known.known.native_clock = fact(&receive(clock_sequence,1199,json!({"time":NOW})));
        known
    }
    fn resources(&self) -> ActorResources {
        let amount = self.before.amount().unwrap();
        let events = if amount == 0 {vec![]} else {vec![fact(&receive(7,10305,json!({
            "assets":[{"label":3,"val":5000-amount}]
        })))]};
        ActorResources {
            owner:Arc::clone(&self.owner),
            resources:Resources {
                events,after_wallet:fact(&receive(10,10302,json!({
                    "gold":5000-amount,"red_gold":0,"coin":10000
                }))),
            },
        }
    }
    fn publication(&self) -> ActorPublication {
        let stored = rows(&self.db()).unwrap();
        let known = stored.first().and_then(|row| row.known.clone())
            .unwrap_or_else(||self.known(None).known);
        let cost = stored.first().and_then(|row| row.cost.clone())
            .unwrap_or_else(||self.resources().resources);
        self.publication_for(&known,&cost)
    }
    fn publication_for(&self, known: &Known, cost: &Resources) -> ActorPublication {
        let clock_sequence = number_sequence(&cost.after_wallet).unwrap()
            .max(number_sequence(&known.native_clock).unwrap()) + 1;
        self.publication_with(
            known,cost,cost.after_wallet.clone(),
            fact(&receive(clock_sequence,1199,json!({"time":NOW}))),&[],
        )
    }
    fn publication_with(
        &self, known: &Known, cost: &Resources, wallet: Value, clock: Value, additional: &[Value],
    ) -> ActorPublication {
        let baseline = number_sequence(&self.before.wallet).unwrap();
        let end = number_sequence(&clock).unwrap();
        let wallet_sequence = number_sequence(&wallet).unwrap();
        let wallet_clock = additional.iter().chain(std::iter::once(&known.native_clock))
            .filter(|fact|fact["command"]==1199 && number_sequence(fact).unwrap()<wallet_sequence)
            .max_by_key(|fact|number_sequence(fact).unwrap())
            .cloned().unwrap_or_else(||known.native_clock.clone());
        let mut packets = ((baseline+1)..=end)
            .map(|sequence|fact(&receive(sequence,1199,json!({"time":NOW}))))
            .collect::<Vec<_>>();
        let mut original = vec![self.before.native_clock.clone(),self.ack().ack.packet];
        original.extend(cost.events.clone());
        original.push(cost.after_wallet.clone());
        original.extend(known.battle.clone());
        original.push(known.after.clone());
        original.push(known.native_clock.clone());
        original.extend(additional.iter().cloned());
        original.push(wallet.clone());
        original.push(clock.clone());
        for received in original {
            let sequence = number_sequence(&received).unwrap();
            if sequence > baseline && sequence <= end {
                packets[usize::try_from(sequence-baseline-1).unwrap()] = received;
            }
        }
        let sampled_at = Instant::now();
        ActorPublication {
            owner:Arc::clone(&self.owner),
            final_resources:FinalResources {
                cost_sha256:hash(raw(cost).unwrap().as_bytes()),
                known_sha256:hash(raw(known).unwrap().as_bytes()),
                packets,
                post_state_request_cursor:known.battle.as_ref()
                    .map(|battle|number_sequence(battle).unwrap())
                    .unwrap_or_else(||number_sequence(&self.ack().ack.packet).unwrap()),
                wallet_request_cursor:number_sequence(&wallet_clock).unwrap(),
                clock_request_cursor:number_sequence(&wallet).unwrap(),
                wallet_clock,after_wallet:wallet,native_clock:clock,
            },
            wallet_sampled_at:sampled_at,sampled_at,
        }
    }
    fn db(&self) -> Connection { Connection::open(&self.before.journal).unwrap() }
    fn handed(&self) -> StonedunPermit {
        let mut permit = self.journal.reserve_stonedun(self.original()).unwrap();
        let handoff = permit.handoff().unwrap();
        assert_eq!(handoff.command(),self.before.proposal().unwrap().command().id());
        assert_eq!(handoff.body(),self.before.request_body);
        permit
    }
    fn acknowledged(&self) -> StonedunPermit {
        let mut permit = self.handed();
        permit.record_ack(&self.ack()).unwrap();
        permit
    }
}

#[test]
fn fixture_payload_reconstructs_real_bundled_free_paid_and_challenge_proposals() {
    for fixture in [Fixture::free_sweep(),Fixture::paid_sweep(),Fixture::challenge()] {
        fixture.before.validate().unwrap();
        assert_eq!(fixture.before.origin.identity().unwrap(),fixture.journal.identity);
        assert_eq!(fixture.before.cursor().unwrap(),5);
    }
}

#[test]
fn free_reservation_is_durable_before_send_and_creates_no_diamond_entry() {
    let fixture = Fixture::free_sweep();
    let permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let pending = fixture.journal.stonedun_pending().unwrap();
    assert_eq!(pending.len(),1);
    assert_eq!(pending[0]["state"],"reserved");
    assert_eq!(pending[0]["replayAuthorized"],false);
    assert_eq!(fixture.db().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
    drop(permit);
    assert_eq!(fixture.journal.stonedun_pending().unwrap().len(),1);
}

#[test]
fn paid_reservation_atomically_links_exact_native_stargod_quote_and_policy() {
    let fixture = Fixture::paid_sweep();
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let db = fixture.db();
    let row:(String,i64,i64,String,Option<i64>) = db.query_row(
        "SELECT category,reserved,income,state,spent FROM entries",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
    ).unwrap();
    assert_eq!(row,("stargod".into(),100,0,"pending".into(),None));
    assert_eq!(rows(&db).unwrap()[0].before.origin.policy_sha256,fixture.before.origin.policy_sha256);
}

#[test]
fn source_role_account_and_channel_are_retained_not_recomputed_from_later_rows() {
    let fixture = Fixture::free_sweep();
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let stored = &rows(&fixture.db()).unwrap()[0].before.origin;
    assert_eq!(stored,&fixture.before.origin);
    assert_eq!(stored.account,"receipt-account");
    assert_eq!(stored.channel,"official");
    assert_eq!(stored.rid,7);
    assert_eq!(stored.server,"ns_300");
}

#[test]
fn pending_free_attempt_blocks_restart_even_on_a_different_native_day() {
    let fixture = Fixture::free_sweep();
    drop(fixture.journal.reserve_stonedun(fixture.original()).unwrap());
    let reopened = Journal::new(&fixture.before.journal,&fixture.journal.identity).unwrap();
    assert_eq!(reopened.stonedun_pending().unwrap().len(),1);
    let mut next = fixture.fresh_attempt();
    next.before.day += 1;
    next.before.native_timestamp += 86400;
    next.before.native_clock = fact(&receive(5,1199,json!({"time":NOW+86400})));
    next.owner = Arc::new(Owner {
        session:SessionNonce::generate(),attempt:next.before.attempt_owner,run:next.before.run_owner,
        native:None,
        before_sha256:next.before.digest().unwrap(),fixture:std::sync::Mutex::new(true),
    });
    assert!(matches!(reopened.reserve_stonedun(next),Err(Error::Pending)));
}

#[test]
fn same_role_under_another_account_channel_cannot_escape_unresolved_attempt() {
    let fixture = Fixture::free_sweep();
    drop(fixture.journal.reserve_stonedun(fixture.original()).unwrap());
    let mut next = fixture.fresh_attempt();
    next.before.origin.account = "different-account".into();
    next.before.origin.channel = "other-channel".into();
    next.owner = Arc::new(Owner {
        session:SessionNonce::generate(),attempt:next.before.attempt_owner,run:next.before.run_owner,
        native:None,
        before_sha256:next.before.digest().unwrap(),fixture:std::sync::Mutex::new(true),
    });
    let journal = Journal::new(&fixture.before.journal,&next.before.origin.identity().unwrap()).unwrap();
    assert!(matches!(journal.reserve_stonedun(next),Err(Error::Pending)));
}

#[test]
fn current_source_drift_refuses_handoff_but_never_deletes_reservation() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    *fixture.owner.fixture.lock().unwrap() = false;
    assert!(permit.handoff().is_err());
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"reserved");
}

#[test]
fn immutable_original_custody_saves_known_facts_after_current_source_changes() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    *fixture.owner.fixture.lock().unwrap() = false;
    permit.record_known(&fixture.known(None)).unwrap();
    permit.record_resources(&fixture.resources()).unwrap();
    assert_eq!(permit.finish_known(&fixture.publication()).unwrap(),StonedunTerminalKind::Sweep);
    assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
}

#[test]
fn unknown_handoff_and_accepted_ack_survive_drop_and_restart() {
    let fixture = Fixture::paid_sweep();
    let permit = fixture.acknowledged();
    drop(permit);
    let reopened = Journal::new(&fixture.before.journal,&fixture.journal.identity).unwrap();
    let pending = reopened.stonedun_pending().unwrap();
    assert_eq!(pending[0]["state"],"acknowledged");
    assert_eq!(pending[0]["ack"]["packet"]["data"]["code"],1);
    assert_eq!(fixture.db().query_row::<String,_,_>("SELECT state FROM entries",[],|row|row.get(0)).unwrap(),"pending");
}

#[test]
fn mismatching_accepted_sweep_ack_is_retained_but_cannot_become_complete() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.handed();
    let mut ack = fixture.ack();
    ack.ack.packet = fact(&receive(6,13032,json!({"code":1,"msg":"","id":102})));
    permit.record_ack(&ack).unwrap();
    assert!(permit.record_known(&fixture.known(None)).is_err());
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["ack"]["packet"]["data"]["id"],102);
}

#[test]
fn known_result_is_durable_before_wallet_and_retains_no_replay_permission() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(Some(1))).unwrap();
    assert!(permit.finish_known(&fixture.publication()).is_err());
    drop(permit);
    let pending = fixture.journal.stonedun_pending().unwrap();
    assert_eq!(pending[0]["state"],"known");
    assert_eq!(pending[0]["known"]["battle"]["data"]["result"],1);
    assert_eq!(pending[0]["replayAuthorized"],false);
}

#[test]
fn genuine_loss_zero_and_two_are_consumed_not_wins_and_stop_same_run() {
    for result in [0,2] {
        let fixture = Fixture::challenge();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(Some(result))).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let outcome = permit.finish_known(&fixture.publication()).unwrap();
        assert_eq!(outcome,if result==0 {StonedunTerminalKind::Loss0} else {StonedunTerminalKind::Loss2});
        assert!(outcome.must_stop_run());
        assert!(matches!(fixture.journal.reserve_stonedun(fixture.fresh_attempt()),Err(Error::Confirmed)));
    }
}

#[test]
fn ack_only_and_counter_only_cannot_create_known_challenge_result() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    assert!(permit.finish_known(&fixture.publication()).is_err());
    let mut known = fixture.known(Some(1));
    known.known.battle = None;
    assert!(permit.record_known(&known).is_err());
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
}

#[test]
fn native_result_wrong_day_never_finishes_original_old_day_attempt() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    let mut known = fixture.known(Some(1));
    known.known.native_clock = fact(&receive(9,1199,json!({"time":NOW+86400})));
    assert!(permit.record_known(&known).is_err());
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
}

#[test]
fn duplicate_ack_known_resources_and_terminal_are_not_reaccepted() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    assert!(permit.record_ack(&fixture.ack()).is_err());
    permit.record_known(&fixture.known(None)).unwrap();
    assert!(permit.record_known(&fixture.known(None)).is_err());
    permit.record_resources(&fixture.resources()).unwrap();
    assert!(permit.record_resources(&fixture.resources()).is_err());
    permit.finish_known(&fixture.publication()).unwrap();
    assert!(permit.finish_known(&fixture.publication()).is_err());
}

#[test]
fn wrong_actor_owner_cannot_supply_any_ack_result_cost_or_unsent_proof() {
    let fixture = Fixture::free_sweep();
    let other = Fixture::free_sweep();
    let mut permit = fixture.handed();
    assert!(permit.record_ack(&other.ack()).is_err());
    assert!(permit.finish_actor_unsent(&ActorUnsent {owner:Arc::clone(&other.owner)}).is_err());
    permit.record_ack(&fixture.ack()).unwrap();
    assert!(permit.record_known(&other.known(None)).is_err());
    assert!(permit.record_resources(&other.resources()).is_err());
    assert!(permit.finish_known(&other.publication()).is_err());
}

#[test]
fn same_numeric_sequences_and_copied_data_do_not_replace_unforgeable_arc_owner() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.handed();
    let copied = Arc::new(Owner {
        session:fixture.owner.session,attempt:fixture.owner.attempt,run:fixture.owner.run,
        native:None,
        before_sha256:fixture.owner.before_sha256.clone(),fixture:std::sync::Mutex::new(true),
    });
    let ack = ActorAck {owner:copied,ack:fixture.ack().ack};
    assert!(permit.record_ack(&ack).is_err());
}

#[test]
fn only_same_actor_unsent_proof_releases_handed_free_and_paid_attempts() {
    for fixture in [Fixture::free_sweep(),Fixture::paid_sweep()] {
        let mut permit = fixture.handed();
        permit.finish_actor_unsent(&ActorUnsent {owner:Arc::clone(&fixture.owner)}).unwrap();
        assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
        let rows = rows(&fixture.db()).unwrap();
        assert_eq!(rows[0].state,"not_sent");
        if rows[0].debit_id.is_some() {
            assert_eq!(fixture.db().query_row::<String,_,_>("SELECT state FROM entries",[],|row|row.get(0)).unwrap(),"cancelled");
        }
    }
}

#[test]
fn accepted_ack_or_known_result_cannot_be_cancelled_as_not_sent() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    assert!(permit.finish_actor_unsent(&ActorUnsent {owner:Arc::clone(&fixture.owner)}).is_err());
    permit.record_known(&fixture.known(None)).unwrap();
    assert!(permit.finish_actor_unsent(&ActorUnsent {owner:Arc::clone(&fixture.owner)}).is_err());
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
}

#[test]
fn stonedun_recheck_free_sweep_requires_known_result_matching_wallet_and_quota() {
    let fixture=Fixture::free_sweep();
    let mut permit=fixture.acknowledged();
    let known=fixture.known(None);
    permit.record_known(&known).unwrap();
    let db=fixture.db();
    let mut row=rows(&db).unwrap().remove(0);
    let role=fixture.before.proposal["stats"]["role10301"].clone();
    let initial=fixture.before.proposal["before"]["native13030"]["data"].clone();
    for (gold,state,ok) in [(5000,known.known.after["data"].clone(),true),(5050,known.known.after["data"].clone(),true),(4999,known.known.after["data"].clone(),false),(5050,initial.clone(),false),(5000,initial,false)] {
        row.state="checked_sweep".into();
        row.version=4;
        row.terminal=Some(Terminal::RecheckedSweep {
            second:None,
            before_sha256:fixture.before.digest().unwrap(),role:role.clone(),
            state:fact(&receive(2,13030,state)),
            wallet:fact(&receive(3,10302,json!({"gold":gold,"red_gold":0,"coin":10001}))),
            clock:fact(&receive(4,1199,json!({"time":NOW+60}))),
        });
        assert_eq!(row.validate_with_before(&db,&row.before.validated().unwrap()).is_ok(),ok);
        row.cost=Some(fixture.resources().resources);
        row.version=5;
        assert_eq!(row.validate_with_before(&db,&row.before.validated().unwrap()).is_ok(),ok);
        row.cost=None;
        let known=row.known.take();
        row.version=3;
        assert_eq!(row.validate_with_before(&db,&row.before.validated().unwrap()).is_ok(),ok);
        row.known=known;
    }
}
#[test]
fn stonedun_recheck_free_sweep_without_ack_needs_two_equal_quota_reads() {
    let fixture=Fixture::free_sweep();
    let _permit=fixture.handed();
    let db=fixture.db();
    let mut row=rows(&db).unwrap().remove(0);
    let after=fixture.known(None).known.after["data"].clone();
    let prior=fixture.before.proposal["before"]["native13030"]["data"].clone();
    for (second,elapsed,ok) in [(Some(after.clone()),60,true),(Some(prior),60,false),(None,60,false),(Some(after.clone()),59,false)] {
        row.state="checked_sweep".into();
        row.version=2;
        row.terminal=Some(Terminal::RecheckedSweep{
            before_sha256:fixture.before.digest().unwrap(),role:fixture.before.proposal["stats"]["role10301"].clone(),
            state:fact(&receive(2,13030,after.clone())),second:second.map(|data|fact(&receive(3,13030,data))),
            wallet:fact(&receive(4,10302,json!({"gold":5000,"red_gold":0,"coin":10001}))),
            clock:fact(&receive(5,1199,json!({"time":NOW+elapsed}))),
        });
        assert_eq!(row.validate_with_before(&db,&row.before.validated().unwrap()).is_ok(),ok);
    }
}
#[test]
fn paid_net_endpoint_alone_does_not_count_as_gross_charge_proof() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let mut cost = fixture.resources();
    cost.resources.events.clear();
    assert!(permit.record_resources(&cost).is_err());
    assert_eq!(fixture.db().query_row::<String,_,_>("SELECT state FROM entries",[],|row|row.get(0)).unwrap(),"pending");
}

#[test]
fn exact_gross_debit_and_separate_income_are_saved_even_when_net_balance_recovers() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let mut cost = fixture.resources();
    cost.resources.events.push(fact(&receive(8,10305,json!({"assets":[{"label":3,"val":5100}]}))));
    cost.resources.after_wallet = fact(&receive(10,10302,json!({"gold":5100,"red_gold":0,"coin":10000})));
    permit.record_resources(&cost).unwrap();
    let row:(i64,i64,String) = fixture.db().query_row(
        "SELECT spent,income,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).unwrap();
    assert_eq!(row,(100,200,"confirmed".into()));
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
}

#[test]
fn gross_two_hundred_debit_with_one_hundred_income_cannot_pass_net_one_hundred() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let mut cost = fixture.resources();
    cost.resources.events = vec![
        fact(&receive(7,10305,json!({"assets":[{"label":3,"val":4800}]}))),
        fact(&receive(8,10305,json!({"assets":[{"label":3,"val":4900}]}))),
    ];
    assert!(permit.record_resources(&cost).is_err());
}

#[test]
fn free_proof_refuses_any_gold_or_red_debit_and_unexpected_coin_decrease() {
    for (gold,red,coin,label,val) in [
        (4999,0,10000,3,4999),(5000,1,10000,4,1),(5000,0,9999,1,9999),
    ] {
        let fixture = Fixture::free_sweep();
        let mut permit = fixture.acknowledged();
        let resources = Resources {
            events:vec![fact(&receive(7,10305,json!({"assets":[{"label":label,"val":val}]})))],
            after_wallet:fact(&receive(10,10302,json!({"gold":gold,"red_gold":red,"coin":coin}))),
        };
        assert!(permit.record_resources(&ActorResources {owner:Arc::clone(&fixture.owner),resources}).is_err());
    }
}

#[test]
fn malformed_duplicate_or_pre_send_resource_updates_refuse_without_erasing_ack() {
    for sequence in [4,5,7] {
        let fixture = Fixture::paid_sweep();
        let mut permit = fixture.acknowledged();
        let mut resources = fixture.resources();
        resources.resources.events = vec![fact(&receive(sequence,10305,json!({
            "assets":if sequence==7 {json!([{"label":3,"val":4900},{"label":3,"val":4900}])}
                else {json!([{"label":3,"val":4900}])}
        })))];
        assert!(permit.record_resources(&resources).is_err());
        assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
    }
}

#[test]
fn paid_known_result_can_wait_after_gross_charge_without_recharging_on_restart() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_resources(&fixture.resources()).unwrap();
    drop(permit);
    let pending = fixture.journal.stonedun_pending().unwrap();
    assert_eq!(pending[0]["state"],"acknowledged");
    assert!(!pending[0]["resources"].is_null());
    assert!(matches!(fixture.journal.reserve_stonedun(fixture.fresh_attempt()),Err(Error::Pending)));
}

#[test]
fn paid_limits_reserve_category_zero_and_low_balance_roll_back_both_rows() {
    for (day_limit,category,reserve,balance) in [
        (0,700,1000,5000),(3000,0,1000,5000),(3000,700,4999,5000),(3000,700,0,99),
    ] {
        let mut fixture = Fixture::paid_sweep();
        let mut policy = crate::spending::Policy { day_limit, ..Default::default() };
        policy.categories.insert("stargod".into(),category);
        policy.reserve = reserve;
        fixture.before.origin.saved_policy = serde_json::to_value(&policy).unwrap();
        fixture.before.origin.policy_sha256 = hash(raw(&policy).unwrap().as_bytes());
        fixture.before.wallet = fact(&receive(4,10302,json!({"gold":balance,"red_gold":0,"coin":10000})));
        fixture.owner = Arc::new(Owner {
            session:SessionNonce::generate(),attempt:fixture.before.attempt_owner,run:fixture.before.run_owner,
            native:None,
            before_sha256:fixture.before.digest().unwrap(),fixture:std::sync::Mutex::new(true),
        });
        assert!(fixture.journal.reserve_stonedun(fixture.original()).is_err());
        assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
    }
}

#[test]
fn paid_ordinary_paid_challenge_false_switch_and_wrong_quote_are_invalid_stored_before() {
    for mutation in 0..5 {
        let fixture = Fixture::paid_sweep();
        let mut before = fixture.before.clone();
        match mutation {
            0 => before.proposal["stage"]["dun_type"] = json!(1),
            1 => before.proposal["command"] = json!(StonedunCommand::Challenge.id()),
            2 => before.origin.saved_options["star_full"] = json!(false),
            3 => before.origin.saved_options["sweep"] = json!(false),
            4 => before.proposal["attempt"]["cost"] = json!(1),
            _ => unreachable!(),
        }
        assert!(before.validate().is_err());
    }
}

#[test]
fn changed_source_revision_body_identity_or_native_day_cannot_use_old_owner() {
    for mutation in 0..6 {
        let fixture = Fixture::free_sweep();
        let mut original = fixture.original();
        match mutation {
            0 => original.before.origin.settings.sha256 = "D".repeat(64),
            1 => original.before.origin.accounts.sha256 = "E".repeat(64),
            2 => original.before.request_body.push(0),
            3 => original.before.origin.rid = 8,
            4 => original.before.day += 1,
            5 => original.before.origin.imported.as_mut().unwrap().sha256 = "F".repeat(64),
            _ => unreachable!(),
        }
        assert!(fixture.journal.reserve_stonedun(original).is_err());
    }
}

#[test]
fn original_receipt_cannot_be_relocated_to_a_new_empty_spending_database() {
    let fixture = Fixture::free_sweep();
    let other = tempfile::tempdir().unwrap();
    let journal = Journal::new(&other.path().join("diamond_spending.sqlite3"),&fixture.journal.identity).unwrap();
    assert!(matches!(journal.reserve_stonedun(fixture.original()),Err(Error::Changed)));
}

#[test]
fn duplicate_consumed_day_kind_attempt_refuses_after_a_completed_receipt() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(None)).unwrap();
    permit.record_resources(&fixture.resources()).unwrap();
    permit.finish_known(&fixture.publication()).unwrap();
    assert!(matches!(fixture.journal.reserve_stonedun(fixture.fresh_attempt()),Err(Error::Confirmed)));
}

#[test]
fn cas_version_or_original_row_replacement_refuses_without_overwriting_evidence() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.handed();
    fixture.db().execute("UPDATE stonedun_attempts_v1 SET version=version+1",[]).unwrap();
    assert!(permit.record_ack(&fixture.ack()).is_err());
    let row = &rows(&fixture.db()).unwrap()[0];
    assert_eq!(row.state,"handed");
    assert!(row.ack.is_none());
}

#[test]
fn schema_impostor_malformed_original_and_terminal_forgery_refuse_read() {
    for mutation in 0..3 {
        let fixture = Fixture::free_sweep();
        let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
        let db = fixture.db();
        match mutation {
            0 => {db.execute_batch("ALTER TABLE stonedun_attempts_v1 ADD COLUMN extra TEXT;").unwrap();}
            1 => {db.execute("UPDATE stonedun_attempts_v1 SET before_json='{}'",[]).unwrap();}
            2 => {db.execute("UPDATE stonedun_attempts_v1 SET state='complete',terminal_json='{}'",[]).unwrap();}
            _ => unreachable!(),
        }
        assert!(fixture.journal.stonedun_pending().is_err());
    }
}

#[test]
fn simultaneous_sqlite_reservation_has_one_original_winner_and_one_pending_refusal() {
    let fixture = Fixture::free_sweep();
    let first = fixture.original();
    let second = fixture.fresh_attempt();
    let first_journal = fixture.journal.clone();
    let second_journal = fixture.journal.clone();
    let barrier = Arc::new(Barrier::new(2));
    let other_barrier = Arc::clone(&barrier);
    let first = std::thread::spawn(move || {
        barrier.wait(); first_journal.reserve_stonedun(first).map(|_|())
    });
    let second = std::thread::spawn(move || {
        other_barrier.wait(); second_journal.reserve_stonedun(second).map(|_|())
    });
    let results = [first.join().unwrap(),second.join().unwrap()];
    assert_eq!(results.iter().filter(|value|value.is_ok()).count(),1);
    assert!(results.iter().any(|value|matches!(value,Err(Error::Pending))));
    assert_eq!(fixture.journal.stonedun_pending().unwrap().len(),1);
}

#[test]
fn a_held_immediate_transaction_serializes_the_original_reservation() {
    let fixture = Fixture::free_sweep();
    let db = fixture.db();
    db.execute_batch("BEGIN IMMEDIATE;").unwrap();
    let ready = Arc::new(Barrier::new(2));
    let worker_ready = Arc::clone(&ready);
    let finished = Arc::new(AtomicBool::new(false));
    let worker_finished = Arc::clone(&finished);
    let journal = fixture.journal.clone();
    let original = fixture.original();
    let worker = std::thread::spawn(move || {
        worker_ready.wait();
        let result = journal.reserve_stonedun(original).map(|_|());
        worker_finished.store(true,Ordering::SeqCst);
        result
    });
    ready.wait();
    assert!(!finished.load(Ordering::SeqCst));
    db.execute_batch("COMMIT;").unwrap();
    worker.join().unwrap().unwrap();
    assert_eq!(fixture.journal.stonedun_pending().unwrap().len(),1);
}

#[test]
fn known_fact_borrow_survives_sql_failure_and_can_retry_without_replaying_send() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    let known = fixture.known(Some(1));
    fixture.db().execute_batch(
        "CREATE TRIGGER stop_known BEFORE UPDATE ON stonedun_attempts_v1
        WHEN NEW.known_json IS NOT NULL BEGIN SELECT RAISE(ABORT,'known-save-fault'); END;",
    ).unwrap();
    assert!(permit.record_known(&known).is_err());
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
    fixture.db().execute_batch("DROP TRIGGER stop_known;").unwrap();
    permit.record_known(&known).unwrap();
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
}

#[test]
fn linked_gross_charge_rolls_back_with_sql_failure_and_original_proof_can_retry() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let resources = fixture.resources();
    fixture.db().execute_batch(
        "CREATE TRIGGER stop_cost BEFORE UPDATE ON stonedun_attempts_v1
        WHEN NEW.cost_json IS NOT NULL BEGIN SELECT RAISE(ABORT,'cost-save-fault'); END;",
    ).unwrap();
    assert!(permit.record_resources(&resources).is_err());
    assert_eq!(fixture.db().query_row::<String,_,_>("SELECT state FROM entries",[],|row|row.get(0)).unwrap(),"pending");
    assert!(fixture.journal.stonedun_pending().unwrap()[0]["resources"].is_null());
    fixture.db().execute_batch("DROP TRIGGER stop_cost;").unwrap();
    permit.record_resources(&resources).unwrap();
    assert_eq!(fixture.db().query_row::<String,_,_>("SELECT state FROM entries",[],|row|row.get(0)).unwrap(),"confirmed");
}

#[test]
fn terminal_save_failure_keeps_ack_known_cost_and_same_publication_for_retry() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(None)).unwrap();
    permit.record_resources(&fixture.resources()).unwrap();
    let publication = fixture.publication();
    fixture.db().execute_batch(
        "CREATE TRIGGER stop_terminal BEFORE UPDATE ON stonedun_attempts_v1
        WHEN NEW.terminal_json IS NOT NULL BEGIN SELECT RAISE(ABORT,'terminal-save-fault'); END;",
    ).unwrap();
    assert!(permit.finish_known(&publication).is_err());
    let pending = fixture.journal.stonedun_pending().unwrap();
    assert_eq!(pending[0]["state"],"known");
    assert!(!pending[0]["resources"].is_null());
    fixture.db().execute_batch("DROP TRIGGER stop_terminal;").unwrap();
    assert_eq!(permit.finish_known(&publication).unwrap(),StonedunTerminalKind::Sweep);
}

#[test]
fn free_quota_pending_fences_existing_economic_and_diamond_reservations() {
    let fixture = Fixture::free_sweep();
    drop(fixture.journal.reserve_stonedun(fixture.original()).unwrap());
    assert_eq!(fixture.journal.check_admission(crate::economic::Domain::Donation),Err(Error::Pending));
    let gate = crate::spending::Gate::new(
        &fixture.before.journal,"receipt-account","official",7,"ns_300",
        crate::spending::Policy::default(),
    ).unwrap();
    assert!(matches!(
        gate.begin("tower",20,5000,NOW,crate::spending::Options::default()),
        Err(crate::spending::Error::Pending)
    ));
}

#[test]
fn paid_completion_keeps_exact_consumed_attempt_and_confirmed_stargod_gross_debit() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(None)).unwrap();
    permit.record_resources(&fixture.resources()).unwrap();
    assert_eq!(permit.finish_known(&fixture.publication()).unwrap(),StonedunTerminalKind::Sweep);
    assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
    let stored = rows(&fixture.db()).unwrap();
    assert_eq!(stored[0].before.attempt().unwrap(),3);
    assert_eq!(stored[0].state,"complete");
    let row:(i64,i64,String) = fixture.db().query_row(
        "SELECT spent,income,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).unwrap();
    assert_eq!(row,(100,0,"confirmed".into()));
    assert!(matches!(fixture.journal.reserve_stonedun(fixture.fresh_attempt()),Err(Error::Confirmed)));
}

#[test]
fn replacing_the_original_paid_funding_link_refuses_even_with_an_identical_other_entry() {
    let fixture = Fixture::paid_sweep();
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    fixture.db().execute_batch(
        "INSERT INTO entries SELECT 'different-debit',identity,day,category,reserved,spent,
        income,state,created,updated FROM entries;
        UPDATE stonedun_attempts_v1 SET debit_id='different-debit';",
    ).unwrap();
    assert!(fixture.journal.stonedun_pending().is_err());
}

fn wallet_fact(sequence: u64, gold: u32) -> Value {
    fact(&receive(sequence,10302,json!({"gold":gold,"red_gold":0,"coin":10000})))
}
fn gold_fact(sequence: u64, gold: u32) -> Value {
    fact(&receive(sequence,10305,json!({"assets":[{"label":3,"val":gold}]})))
}
fn early_paid(fixture: &Fixture) -> ActorResources {
    let mut early = fixture.resources();
    early.resources.after_wallet = wallet_fact(8,4900);
    early
}
fn original_facts(fixture: &Fixture) -> (String,String,String,u32) {
    fixture.db().query_row(
        "SELECT ack_json,known_json,cost_json,version FROM stonedun_attempts_v1",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).unwrap()
}

#[test]
fn final_resource_endpoint_before_result_remains_pending() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    let mut early = fixture.resources();
    early.resources.after_wallet = wallet_fact(7,5000);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(Some(1),9,10,11);
    permit.record_known(&known).unwrap();
    let retained = original_facts(&fixture);
    let publication = fixture.publication_for(&known.known,&early.resources);
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),retained);
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
}

#[test]
fn final_resource_endpoint_after_result_before_post_state_remains_pending() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    let mut early = fixture.resources();
    early.resources.after_wallet = wallet_fact(8,5000);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(Some(1),7,10,11);
    permit.record_known(&known).unwrap();
    let retained = original_facts(&fixture);
    let publication = fixture.publication_for(&known.known,&early.resources);
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),retained);
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
}

#[test]
fn early_free_wallet_cannot_hide_a_later_native_debit() {
    let fixture = Fixture::challenge();
    let mut permit = fixture.acknowledged();
    let mut early = fixture.resources();
    early.resources.after_wallet = wallet_fact(7,5000);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(Some(1),9,10,11);
    permit.record_known(&known).unwrap();
    let retained = original_facts(&fixture);
    let publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(12,4999),
        fact(&receive(13,1199,json!({"time":NOW}))),&[gold_fact(8,4999)],
    );
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),retained);
    let pending = fixture.journal.stonedun_pending().unwrap();
    assert_eq!(pending[0]["state"],"known");
    assert_eq!(pending[0]["resources"]["after_wallet"]["sequence"],7);
    assert_eq!(pending[0]["replayAuthorized"],false);
    assert_eq!(fixture.db().query_row::<u32,_,_>(
        "SELECT COUNT(*) FROM entries",[],|row|row.get(0),
    ).unwrap(),0);
}

#[test]
fn paid_early_charge_waits_for_final_seal_without_second_charge_or_rewrite() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let early = early_paid(&fixture);
    permit.record_resources(&early).unwrap();
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
    let known = fixture.known_at(None,0,10,11);
    permit.record_known(&known).unwrap();
    let original = original_facts(&fixture);
    assert!(permit.finish_known(&fixture.publication_for(&known.known,&early.resources)).is_err());
    assert_eq!(original_facts(&fixture),original);
    assert_eq!(fixture.db().query_row::<(i64,String),_,_>(
        "SELECT spent,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?)),
    ).unwrap(),(100,"confirmed".into()));
    fixture.db().execute_batch(
        "CREATE TRIGGER no_second_confirmation BEFORE UPDATE ON entries
        BEGIN SELECT RAISE(ABORT,'early-confirmation-is-immutable'); END;",
    ).unwrap();
    let publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(12,4900),
        fact(&receive(13,1199,json!({"time":NOW}))),&[],
    );
    assert_eq!(permit.finish_known(&publication).unwrap(),StonedunTerminalKind::Sweep);
    let completed = original_facts(&fixture);
    assert_eq!((&completed.0,&completed.1,&completed.2),(&original.0,&original.1,&original.2));
    assert_eq!(completed.3,original.3+1);
    assert_eq!(fixture.db().query_row::<(u32,i64,i64,String),_,_>(
        "SELECT COUNT(*),spent,income,state FROM entries",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).unwrap(),(1,100,0,"confirmed".into()));
    assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
    assert_eq!(rows(&fixture.db()).unwrap()[0].state,"complete");
}

#[test]
fn final_income_is_separate_from_immutable_early_spending_confirmation() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let early = early_paid(&fixture);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(None,0,10,11);
    permit.record_known(&known).unwrap();
    let original = original_facts(&fixture);
    let publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(13,5100),
        fact(&receive(14,1199,json!({"time":NOW}))),&[gold_fact(12,5100)],
    );
    let gross = publication.final_resources.validate(
        &fixture.before,&fixture.ack().ack,&known.known,&early.resources,
    ).unwrap();
    assert_eq!(gross,Gross {gold_debit:100,gold_income:200});
    permit.finish_known(&publication).unwrap();
    assert_eq!(original_facts(&fixture).2,original.2);
    assert_eq!(fixture.db().query_row::<(i64,i64,String),_,_>(
        "SELECT spent,income,state FROM entries",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).unwrap(),(100,0,"confirmed".into()));
    assert_eq!(rows(&fixture.db()).unwrap()[0].state,"complete");
}

#[test]
fn complete_transcript_rejects_gaps_duplicates_reorder_and_same_net_hidden_debit() {
    for mutation in 0..4 {
        let fixture = Fixture::challenge();
        let mut permit = fixture.acknowledged();
        let mut early = fixture.resources();
        early.resources.after_wallet = wallet_fact(7,5000);
        permit.record_resources(&early).unwrap();
        let known = fixture.known_at(Some(1),10,11,12);
        permit.record_known(&known).unwrap();
        let original = original_facts(&fixture);
        let mut publication = fixture.publication_with(
            &known.known,&early.resources,wallet_fact(13,5000),
            fact(&receive(14,1199,json!({"time":NOW}))),
            &[gold_fact(8,4999),gold_fact(9,5000)],
        );
        match mutation {
            0 => {},
            1 => { publication.final_resources.packets.remove(3); },
            2 => {
                let duplicate = publication.final_resources.packets[3].clone();
                publication.final_resources.packets.insert(3,duplicate);
            },
            3 => publication.final_resources.packets.swap(3,4),
            _ => unreachable!(),
        }
        assert!(permit.finish_known(&publication).is_err());
        assert_eq!(original_facts(&fixture),original);
        assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
    }
}

#[test]
fn final_transcript_must_extend_the_exact_original_early_resource_prefix() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let early = early_paid(&fixture);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(None,0,10,11);
    permit.record_known(&known).unwrap();
    let original = original_facts(&fixture);
    let mut publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(12,4900),
        fact(&receive(13,1199,json!({"time":NOW}))),&[],
    );
    publication.final_resources.packets[2] = fact(&receive(
        7,10305,json!({"assets":[{"label":3,"val":4900},{"label":1,"val":10000}]}),
    ));
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),original);
    assert_eq!(fixture.db().query_row::<String,_,_>(
        "SELECT state FROM entries",[],|row|row.get(0),
    ).unwrap(),"confirmed");
}

#[test]
fn final_seal_requires_exact_cost_and_known_digests_and_facts() {
    for mutation in 0..4 {
        let fixture = Fixture::challenge();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(Some(1))).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let original = original_facts(&fixture);
        let mut publication = fixture.publication();
        match mutation {
            0 => publication.final_resources.cost_sha256 = "A".repeat(64),
            1 => publication.final_resources.known_sha256 = "B".repeat(64),
            2 => publication.final_resources.packets[2] = fact(&receive(
                7,20006,json!({"combat_type":14,"result":2}),
            )),
            3 => publication.final_resources.packets[3] = fact(&receive(
                8,13030,state_value(1,&[]),
            )),
            _ => unreachable!(),
        }
        assert!(permit.finish_known(&publication).is_err());
        assert_eq!(original_facts(&fixture),original);
    }
}

#[test]
fn final_read_boundaries_must_follow_result_post_state_and_wallet() {
    for mutation in 0..6 {
        let fixture = Fixture::challenge();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(Some(1))).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let original = original_facts(&fixture);
        let mut publication = fixture.publication();
        match mutation {
            0 => publication.final_resources.post_state_request_cursor = 6,
            1 => publication.final_resources.post_state_request_cursor = 8,
            2 => publication.final_resources.wallet_request_cursor = 8,
            3 => publication.final_resources.wallet_request_cursor = 10,
            4 => publication.final_resources.clock_request_cursor = 9,
            5 => publication.final_resources.clock_request_cursor = 11,
            _ => unreachable!(),
        }
        assert!(permit.finish_known(&publication).is_err());
        assert_eq!(original_facts(&fixture),original);
    }
}

#[test]
fn final_native_clock_requires_original_day_forward_time_and_tight_final_window() {
    for seconds in [NOW-1,NOW+10,NOW+86400] {
        let fixture = Fixture::free_sweep();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let original = original_facts(&fixture);
        let mut publication = fixture.publication();
        let clock = fact(&receive(11,1199,json!({"time":seconds})));
        publication.final_resources.native_clock = clock.clone();
        *publication.final_resources.packets.last_mut().unwrap() = clock;
        assert!(permit.finish_known(&publication).is_err());
        assert_eq!(original_facts(&fixture),original);
    }
}

#[test]
fn stale_or_future_monotonic_publication_cannot_complete() {
    for mutation in 0..4 {
        let fixture = Fixture::free_sweep();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let original = original_facts(&fixture);
        let mut publication = fixture.publication();
        match mutation {
            0 => {
                let old = Instant::now()-Duration::from_secs(10);
                publication.sampled_at = old;
                publication.wallet_sampled_at = old;
            },
            1 => publication.sampled_at = Instant::now()+Duration::from_secs(60),
            2 => publication.wallet_sampled_at = Instant::now()-Duration::from_secs(10),
            3 => publication.wallet_sampled_at = Instant::now()+Duration::from_secs(60),
            _ => unreachable!(),
        }
        assert!(permit.finish_known(&publication).is_err());
        assert_eq!(original_facts(&fixture),original);
        assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
    }
}

#[test]
fn final_sql_failure_keeps_every_early_fact_and_borrowed_final_seal_for_retry() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let early = early_paid(&fixture);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(None,0,10,11);
    permit.record_known(&known).unwrap();
    let original = original_facts(&fixture);
    let publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(12,4900),
        fact(&receive(13,1199,json!({"time":NOW}))),&[],
    );
    fixture.db().execute_batch(
        "CREATE TRIGGER stop_final BEFORE UPDATE ON stonedun_attempts_v1
        WHEN NEW.terminal_json IS NOT NULL
        BEGIN SELECT RAISE(ABORT,'final-seal-save-fault'); END;
        CREATE TRIGGER keep_confirmation BEFORE UPDATE ON entries
        BEGIN SELECT RAISE(ABORT,'must-not-reconfirm'); END;",
    ).unwrap();
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),original);
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
    assert_eq!(fixture.db().query_row::<(u32,i64,String),_,_>(
        "SELECT COUNT(*),spent,state FROM entries",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).unwrap(),(1,100,"confirmed".into()));
    fixture.db().execute_batch("DROP TRIGGER stop_final;").unwrap();
    assert_eq!(permit.finish_known(&publication).unwrap(),StonedunTerminalKind::Sweep);
    let complete = original_facts(&fixture);
    assert_eq!((&complete.0,&complete.1,&complete.2),(&original.0,&original.1,&original.2));
    assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
}

#[test]
fn persisted_complete_requires_final_seal_with_same_join() {
    for mutation in 0..8 {
        let fixture = Fixture::challenge();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(Some(1))).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        permit.finish_known(&fixture.publication()).unwrap();
        let mut terminal = rows(&fixture.db()).unwrap()[0].terminal.clone().unwrap();
        let Terminal::Complete { final_resources, .. } = &mut terminal else { panic!("complete"); };
        match mutation {
            0 => final_resources.cost_sha256 = "C".repeat(64),
            1 => final_resources.known_sha256 = "D".repeat(64),
            2 => final_resources.wallet_request_cursor = 7,
            3 => final_resources.post_state_request_cursor = 6,
            4 => { final_resources.packets.remove(2); },
            5 => final_resources.after_wallet = wallet_fact(6,5000),
            6 => final_resources.clock_request_cursor = 9,
            7 => {
                let clock = fact(&receive(11,1199,json!({"time":NOW+86400})));
                final_resources.native_clock = clock.clone();
                *final_resources.packets.last_mut().unwrap() = clock;
            },
            _ => unreachable!(),
        }
        fixture.db().execute(
            "UPDATE stonedun_attempts_v1 SET terminal_json=?",
            [raw(&terminal).unwrap()],
        ).unwrap();
        assert!(fixture.journal.stonedun_pending().is_err());
    }
}

#[test]
fn same_numeric_owner_copy_cannot_publish_a_valid_final_seal() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(None)).unwrap();
    permit.record_resources(&fixture.resources()).unwrap();
    let original = original_facts(&fixture);
    let mut publication = fixture.publication();
    publication.owner = Arc::new(Owner {
        session:fixture.owner.session,attempt:fixture.owner.attempt,run:fixture.owner.run,
        native:None,
        before_sha256:fixture.owner.before_sha256.clone(),fixture:std::sync::Mutex::new(true),
    });
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),original);
}

#[test]
fn an_already_final_cost_endpoint_is_retained_without_erasing_its_endpoint_event() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(None)).unwrap();
    let mut cost = fixture.resources();
    cost.resources.events.push(cost.resources.after_wallet.clone());
    permit.record_resources(&cost).unwrap();
    let original = original_facts(&fixture);
    let publication = fixture.publication();
    assert_eq!(publication.final_resources.after_wallet,cost.resources.after_wallet);
    permit.finish_known(&publication).unwrap();
    assert_eq!(original_facts(&fixture).2,original.2);
    assert_eq!(rows(&fixture.db()).unwrap()[0].state,"complete");
}

#[test]
fn resources_after_final_wallet_refuse_until_a_fresh_final_endpoint() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    let known = fixture.known(None);
    permit.record_known(&known).unwrap();
    let cost = fixture.resources();
    permit.record_resources(&cost).unwrap();
    let original = original_facts(&fixture);
    let late_income = gold_fact(11,5001);
    let early_endpoint = fixture.publication_with(
        &known.known,&cost.resources,wallet_fact(10,5000),
        fact(&receive(12,1199,json!({"time":NOW}))),std::slice::from_ref(&late_income),
    );
    assert!(permit.finish_known(&early_endpoint).is_err());
    assert_eq!(original_facts(&fixture),original);
    let fresh_endpoint = fixture.publication_with(
        &known.known,&cost.resources,wallet_fact(13,5001),
        fact(&receive(14,1199,json!({"time":NOW}))),&[late_income],
    );
    assert_eq!(permit.finish_known(&fresh_endpoint).unwrap(),StonedunTerminalKind::Sweep);
    assert_eq!(original_facts(&fixture).2,original.2);
}

#[test]
fn complete_paid_receipt_never_authorizes_an_extra_later_charge() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let early = early_paid(&fixture);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(None,0,10,11);
    permit.record_known(&known).unwrap();
    let original = original_facts(&fixture);
    let publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(13,4800),
        fact(&receive(14,1199,json!({"time":NOW}))),&[gold_fact(12,4800)],
    );
    assert!(permit.finish_known(&publication).is_err());
    assert_eq!(original_facts(&fixture),original);
    assert_eq!(fixture.db().query_row::<(i64,String),_,_>(
        "SELECT spent,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?)),
    ).unwrap(),(100,"confirmed".into()));
    assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"known");
}

#[test]
fn final_window_size_and_exact_original_native_clock_are_required() {
    for mutation in 0..3 {
        let fixture = Fixture::free_sweep();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let original = original_facts(&fixture);
        let mut publication = fixture.publication();
        match mutation {
            0 => publication.final_resources.packets.clear(),
            1 => publication.final_resources.packets = vec![
                publication.final_resources.packets[0].clone(); FINAL_PACKETS+1
            ],
            2 => publication.final_resources.packets[0] = fact(&receive(
                5,1199,json!({"time":NOW+1}),
            )),
            _ => unreachable!(),
        }
        assert!(permit.finish_known(&publication).is_err());
        assert_eq!(original_facts(&fixture),original);
    }
}

#[test]
fn an_old_known_result_can_finish_with_a_new_fresh_same_day_wallet_window() {
    let fixture = Fixture::paid_sweep();
    let mut permit = fixture.acknowledged();
    let early = early_paid(&fixture);
    permit.record_resources(&early).unwrap();
    let known = fixture.known_at(None,0,10,11);
    permit.record_known(&known).unwrap();
    let original = original_facts(&fixture);
    let publication = fixture.publication_with(
        &known.known,&early.resources,wallet_fact(13,4900),
        fact(&receive(14,1199,json!({"time":NOW+120}))),
        &[fact(&receive(12,1199,json!({"time":NOW+120})))],
    );
    assert_eq!(publication.final_resources.wallet_clock["sequence"],12);
    assert_eq!(permit.finish_known(&publication).unwrap(),StonedunTerminalKind::Sweep);
    let completed = original_facts(&fixture);
    assert_eq!((&completed.0,&completed.1,&completed.2),(&original.0,&original.1,&original.2));
    assert_eq!(fixture.db().query_row::<(i64,String),_,_>(
        "SELECT spent,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?)),
    ).unwrap(),(100,"confirmed".into()));
    assert!(fixture.journal.stonedun_pending().unwrap().is_empty());
}

#[test]
fn a_legacy_complete_without_final_window_is_rejected_without_rewriting_early_facts() {
    let fixture = Fixture::free_sweep();
    let mut permit = fixture.acknowledged();
    permit.record_known(&fixture.known(None)).unwrap();
    permit.record_resources(&fixture.resources()).unwrap();
    permit.finish_known(&fixture.publication()).unwrap();
    let original = original_facts(&fixture);
    let mut terminal = serde_json::to_value(
        rows(&fixture.db()).unwrap()[0].terminal.clone().unwrap(),
    ).unwrap();
    assert!(terminal.as_object_mut().unwrap().remove("final_resources").is_some());
    fixture.db().execute(
        "UPDATE stonedun_attempts_v1 SET terminal_json=?", [raw(&terminal).unwrap()],
    ).unwrap();
    assert!(fixture.journal.stonedun_pending().is_err());
    assert_eq!(original_facts(&fixture),original);
}

fn role_journal(
    fixture: &Fixture, account: &str, channel: &str, rid: u32, server: &str,
) -> Journal {
    let identity=crate::spending::identity(account,channel,rid,server).unwrap();
    Journal::for_role(&fixture.before.journal,&identity,rid,server).unwrap()
}

fn actual_donation_quote(rid: u32, server: &str) -> crate::economic::Quote {
    crate::economic::Quote::donation(
        &crate::login::gateway::Role {
            rid,server_id:server.into(),name:"RoleFenceFixture".into(),level:110,
        },
        crate::economic::Guild::new(1,"ns_300").unwrap(),NOW,
        crate::economic::Revisions::new(&"a".repeat(64),None,None).unwrap(),
        &json!({"originalFixture":true}),
    ).unwrap()
}

fn actual_reciprocal(
    fixture: &Fixture, domain: &str, account: &str, channel: &str, rid: u32, server: &str,
) -> Result<(),Error> {
    let journal=role_journal(fixture,account,channel,rid,server);
    match domain {
        "diamonds"=>{
            let gate=crate::spending::Gate::new(
                &fixture.before.journal,account,channel,rid,server,
                crate::spending::Policy::default(),
            ).unwrap();
            match gate.begin("tower",20,5000,NOW,crate::spending::Options::default()) {
                Ok(_)=>Ok(()),
                Err(crate::spending::Error::Pending)=>Err(Error::Pending),
                Err(_)=>Err(Error::Storage),
            }
        }
        "economic"=>journal.reserve(actual_donation_quote(rid,server)).map(|_|()),
        // These public preflights invoke the SAME clear/foreign functions used
        // by their real reserve paths; no native Target factory is opened.
        "quickbattle"=>journal.quickbattle_preflight(),
        "pass"=>journal.pass_preflight(rid,server),
        _=>panic!("unknown reciprocal path"),
    }
}

fn assert_role_wide_reciprocal(paid: bool, domain: &str) {
    let fixture=if paid {Fixture::paid_sweep()} else {Fixture::free_sweep()};
    drop(fixture.handed());
    let before: (String,String,u32)=fixture.db().query_row(
        "SELECT before_json,state,version FROM stonedun_attempts_v1",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).unwrap();
    let rebound=role_journal(&fixture,"rebound-account","other-channel",7,"ns_300");
    assert_ne!(rebound.identity,fixture.journal.identity);
    assert_eq!(
        actual_reciprocal(&fixture,domain,"rebound-account","other-channel",7,"ns_300"),
        Err(Error::Pending),
    );
    let after: (String,String,u32)=fixture.db().query_row(
        "SELECT before_json,state,version FROM stonedun_attempts_v1",[],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).unwrap();
    assert_eq!(before,after);
    assert_eq!(fixture.db().query_row::<u32,_,_>(
        "SELECT COUNT(*) FROM entries WHERE identity=?",[&rebound.identity],|row|row.get(0),
    ).unwrap(),0);
    assert_eq!(rebound.stonedun_pending().unwrap().len(),1);
}

#[test]
fn role_wide_free_pending_blocks_rebound_generic_diamond_reservation() {
    assert_role_wide_reciprocal(false,"diamonds");
}

#[test]
fn role_wide_paid_pending_blocks_rebound_generic_diamond_reservation() {
    assert_role_wide_reciprocal(true,"diamonds");
}

#[test]
fn role_wide_free_pending_blocks_rebound_generic_economic_reservation() {
    assert_role_wide_reciprocal(false,"economic");
}

#[test]
fn role_wide_paid_pending_blocks_rebound_generic_economic_reservation() {
    assert_role_wide_reciprocal(true,"economic");
}

#[test]
fn role_wide_free_pending_blocks_rebound_actual_quickbattle_preflight() {
    assert_role_wide_reciprocal(false,"quickbattle");
}

#[test]
fn role_wide_paid_pending_blocks_rebound_actual_quickbattle_preflight() {
    assert_role_wide_reciprocal(true,"quickbattle");
}

#[test]
fn role_wide_free_pending_blocks_rebound_actual_pass_preflight() {
    assert_role_wide_reciprocal(false,"pass");
}

#[test]
fn role_wide_paid_pending_blocks_rebound_actual_pass_preflight() {
    assert_role_wide_reciprocal(true,"pass");
}

#[test]
fn unrelated_native_roles_remain_eligible_on_every_actual_reciprocal_path() {
    for paid in [false,true] {
        for domain in ["diamonds","economic","quickbattle","pass"] {
            for (rid,server) in [(8,"ns_300"),(7,"ns_301")] {
                let fixture=if paid {Fixture::paid_sweep()} else {Fixture::free_sweep()};
                drop(fixture.handed());
                assert_eq!(
                    actual_reciprocal(&fixture,domain,"unrelated-account","other-channel",rid,server),
                    Ok(()),"{paid}:{domain}:{rid}:{server}",
                );
                assert_eq!(fixture.journal.stonedun_pending().unwrap().len(),1);
                assert!(role_journal(
                    &fixture,"unrelated-account","other-channel",rid,server,
                ).stonedun_pending().unwrap().is_empty());
            }
        }
    }
}

#[test]
fn role_wide_lookup_preserves_original_account_source_and_does_not_rebind_evidence() {
    let fixture=Fixture::free_sweep();
    drop(fixture.handed());
    let before=raw(&rows(&fixture.db()).unwrap()[0].before).unwrap();
    let rebound=role_journal(&fixture,"rebound-account","other-channel",7,"ns_300");
    let pending=rebound.stonedun_pending().unwrap();
    assert_eq!(pending.len(),1);
    assert_eq!(pending[0]["before"]["origin"]["account"],"receipt-account");
    assert_eq!(pending[0]["before"]["origin"]["channel"],"official");
    assert_eq!(pending[0]["before"]["origin"],serde_json::to_value(&fixture.before.origin).unwrap());
    assert_eq!(pending[0]["replayAuthorized"],false);
    assert_eq!(raw(&rows(&fixture.db()).unwrap()[0].before).unwrap(),before);
}

#[test]
fn changing_only_channel_does_not_escape_the_original_role_pending_fence() {
    let fixture=Fixture::free_sweep();
    drop(fixture.handed());
    assert_eq!(actual_reciprocal(
        &fixture,"diamonds","receipt-account","other-channel",7,"ns_300",
    ),Err(Error::Pending));
}

#[test]
fn changing_only_account_does_not_escape_the_original_role_pending_fence() {
    let fixture=Fixture::free_sweep();
    drop(fixture.handed());
    assert_eq!(actual_reciprocal(
        &fixture,"economic","rebound-account","official",7,"ns_300",
    ),Err(Error::Pending));
}

#[test]
fn corrupt_storage_refuses_rebound_and_unrelated_roles_on_all_actual_reciprocal_paths() {
    for paid in [false,true] {
        for domain in ["diamonds","economic","quickbattle","pass"] {
            for rid in [7,8] {
                let fixture=if paid {Fixture::paid_sweep()} else {Fixture::free_sweep()};
                drop(fixture.handed());
                fixture.db().execute(
                    "UPDATE stonedun_attempts_v1 SET before_json='{}'",[],
                ).unwrap();
                assert!(actual_reciprocal(
                    &fixture,domain,"rebound-account","other-channel",rid,"ns_300",
                ).is_err(),"{paid}:{domain}:{rid}");
                assert_eq!(fixture.db().query_row::<String,_,_>(
                    "SELECT before_json FROM stonedun_attempts_v1",[],|row|row.get(0),
                ).unwrap(),"{}");
            }
        }
    }
}

#[test]
fn bound_journal_cannot_reserve_a_generic_proposal_for_another_actual_role() {
    let fixture=Fixture::free_sweep();
    let journal=role_journal(&fixture,"rebound-account","other-channel",7,"ns_300");
    for (rid,server) in [(8,"ns_300"),(7,"ns_301")] {
        assert!(matches!(
            journal.reserve(actual_donation_quote(rid,server)),Err(Error::Changed),
        ));
    }
    assert!(!fixture.before.journal.exists());
}

#[test]
fn bound_journal_cannot_reserve_an_original_stonedun_attempt_for_another_native_role() {
    let fixture=Fixture::free_sweep();
    let wrong=Journal::for_role(
        &fixture.before.journal,&fixture.journal.identity,8,"ns_300",
    ).unwrap();
    assert!(matches!(wrong.reserve_stonedun(fixture.original()),Err(Error::Changed)));
    assert!(!fixture.before.journal.exists());
}

#[test]
fn original_known_result_can_publish_without_self_refusal_then_release_the_role_wide_fence() {
    for fixture in [Fixture::free_sweep(),Fixture::paid_sweep()] {
        let mut permit=fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        let original=original_facts(&fixture);
        let rebound=role_journal(&fixture,"rebound-account","other-channel",7,"ns_300");
        assert_eq!(rebound.check_admission(crate::economic::Domain::Donation),Err(Error::Pending));
        permit.finish_known(&fixture.publication()).unwrap();
        let completed=original_facts(&fixture);
        assert_eq!((&completed.0,&completed.1,&completed.2),(&original.0,&original.1,&original.2));
        assert!(rebound.stonedun_pending().unwrap().is_empty());
        assert!(rebound.quickbattle_preflight().is_ok());
        assert!(rebound.pass_preflight(7,"ns_300").is_ok());
    }
}

#[test]
fn rebound_role_fence_survives_a_new_day_without_resetting_the_original_receipt() {
    let fixture=Fixture::free_sweep();
    drop(fixture.handed());
    let before=raw(&rows(&fixture.db()).unwrap()[0].before).unwrap();
    let gate=crate::spending::Gate::new(
        &fixture.before.journal,"rebound-account","other-channel",7,"ns_300",
        crate::spending::Policy::default(),
    ).unwrap();
    assert!(matches!(
        gate.begin("tower",20,5000,NOW+86400,crate::spending::Options::default()),
        Err(crate::spending::Error::Pending),
    ));
    assert_eq!(raw(&rows(&fixture.db()).unwrap()[0].before).unwrap(),before);
}

#[test]
fn cloned_journal_and_gate_keep_the_same_native_role_exclusion_scope() {
    let fixture=Fixture::free_sweep();
    drop(fixture.handed());
    let journal=role_journal(&fixture,"rebound-account","other-channel",7,"ns_300").clone();
    assert_eq!(journal.quickbattle_preflight(),Err(Error::Pending));
    let gate=crate::spending::Gate::new(
        &fixture.before.journal,"rebound-account","other-channel",7,"ns_300",
        crate::spending::Policy::default(),
    ).unwrap().clone();
    assert!(matches!(
        gate.begin("tower",20,5000,NOW,crate::spending::Options::default()),
        Err(crate::spending::Error::Pending),
    ));
}

#[test]
fn an_early_confirmed_charge_does_not_release_the_original_pending_role_fence() {
    for domain in ["diamonds","economic","quickbattle","pass"] {
        let fixture=Fixture::paid_sweep();
        let mut permit=fixture.acknowledged();
        permit.record_resources(&fixture.resources()).unwrap();
        let original_cost=raw(rows(&fixture.db()).unwrap()[0].cost.as_ref().unwrap()).unwrap();
        assert_eq!(fixture.db().query_row::<String,_,_>(
            "SELECT state FROM entries",[],|row|row.get(0),
        ).unwrap(),"confirmed");
        assert_eq!(
            actual_reciprocal(&fixture,domain,"rebound-account","other-channel",7,"ns_300"),
            Err(Error::Pending),
        );
        assert_eq!(raw(rows(&fixture.db()).unwrap()[0].cost.as_ref().unwrap()).unwrap(),original_cost);
        assert_eq!(fixture.journal.stonedun_pending().unwrap()[0]["state"],"acknowledged");
    }
}

#[test]
fn actual_dispatch_budget_preflight_keeps_the_role_fence_without_blocking_another_role() {
    for fixture in [Fixture::free_sweep(),Fixture::paid_sweep()] {
        drop(fixture.handed());
        let rebound=role_journal(&fixture,"rebound-account","other-channel",7,"ns_300");
        let owner=super::super::role_owner::RoleOwner::capture(
            &rebound.identity,7,"ns_300",
        ).unwrap();
        assert_eq!(crate::spending::dispatch::public_preflight(
            &fixture.before.journal,&owner,
        ),Err(crate::spending::Error::Pending));
        let other=role_journal(&fixture,"unrelated-account","other-channel",8,"ns_300");
        let owner=super::super::role_owner::RoleOwner::capture(
            &other.identity,8,"ns_300",
        ).unwrap();
        assert_eq!(crate::spending::dispatch::public_preflight(
            &fixture.before.journal,&owner,
        ),Ok(()));
    }
}

#[test]
fn native_role_scope_constructor_rejects_invalid_identity_rid_and_server() {
    let fixture=Fixture::free_sweep();
    for (identity,rid,server) in [
        ("invalid".into(),7,"ns_300".into()),
        ("A".repeat(64),7,"ns_300".into()),
        (fixture.journal.identity.clone(),0,"ns_300".into()),
        (fixture.journal.identity.clone(),7,String::new()),
        (fixture.journal.identity.clone(),7,"x".repeat(1025)),
    ] {
        assert!(Journal::for_role(&fixture.before.journal,&identity,rid,&server).is_err());
    }
    assert!(!fixture.before.journal.exists());
}

#[test]
fn stonedun25_same_loaded_before_derives_once_but_new_parse_requires_full_validation() {
    let fixture = Fixture::free_sweep();
    let before = &fixture.before;
    let bytes = raw(before).unwrap();
    BEFORE_VALIDATIONS.with(|count| count.set(0));
    before.validate().unwrap();
    for _ in 0..8 {
        assert_eq!(before.amount().unwrap(), 0);
        assert_eq!(before.kind().unwrap(), 1);
        assert_eq!(before.attempt().unwrap(), 1);
        before.proposal().unwrap();
    }
    assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), 1);
    assert_eq!(raw(before).unwrap(), bytes);
    let independent: Before = parse(&bytes).unwrap();
    assert!(independent.validated_proposal.get().is_none());
    assert_eq!(&independent, before);
    independent.validate().unwrap();
    assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), 2);
    assert_eq!(raw(&independent).unwrap(), bytes);
}

#[test]
fn stonedun51_current_complete_row_uses_one_fingerprint_per_new_sql_parse() {
    for fixture in [Fixture::free_sweep(), Fixture::paid_sweep()] {
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        permit.finish_known(&fixture.publication()).unwrap();
        let db = fixture.db();
        BEFORE_DIGESTS.with(|count| count.set(0));
        BEFORE_VALIDATIONS.with(|count| count.set(0));
        KNOWN_VALIDATIONS.with(|count| count.set(0));
        RESOURCE_VALIDATIONS.with(|count| count.set(0));
        for scan in 1..=2 {
            let stored = rows(&db).unwrap();
            assert_eq!(stored.len(), 1);
            assert_eq!(stored[0].state, "complete");
            assert_eq!(BEFORE_DIGESTS.with(std::cell::Cell::get), scan);
            assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), scan);
            assert_eq!(KNOWN_VALIDATIONS.with(std::cell::Cell::get), scan);
            assert_eq!(RESOURCE_VALIDATIONS.with(std::cell::Cell::get), scan * 2);
        }
    }
}

#[test]
fn stonedun51_borrowed_before_cannot_validate_another_loaded_row() {
    let fixture = Fixture::free_sweep();
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let db = fixture.db();
    let first = rows(&db).unwrap();
    let second = rows(&db).unwrap();
    assert_eq!(first[0].before, second[0].before);
    let validated = first[0].before.validated().unwrap();
    assert_eq!(second[0].validate_with_before(&db, &validated), Err(Error::Storage));
    first[0].validate_with_before(&db, &validated).unwrap();
    assert_eq!(rows(&db).unwrap()[0].before_json, first[0].before_json);
}

#[test]
fn stonedun51_each_borrow_rechecks_a_warm_original_and_keeps_current_sql_corruption() {
    let fixture = Fixture::free_sweep();
    let mut before = fixture.before.clone();
    {
        let validated = before.validated().unwrap();
        assert_eq!(validated.proposal.attempt_index(), 1);
    }
    before.request_body.push(0);
    BEFORE_VALIDATIONS.with(|count| count.set(0));
    assert!(before.validated().is_err());
    assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), 1);
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let db = fixture.db();
    let original = rows(&db).unwrap()[0].before_json.clone();
    let mut changed: Before = parse(&original).unwrap();
    changed.request_body.push(0);
    let corrupt = raw(&changed).unwrap();
    db.execute("UPDATE stonedun_attempts_v1 SET before_json=?", [&corrupt]).unwrap();
    assert!(rows(&db).is_err());
    assert_eq!(db.query_row::<String, _, _>(
        "SELECT before_json FROM stonedun_attempts_v1", [], |row| row.get(0),
    ).unwrap(), corrupt);
}

#[test]
fn stonedun52_current_invalid_before_keeps_original_error_and_day_precedence() {
    let fixture = Fixture::free_sweep();
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let db = fixture.db();
    let original = rows(&db).unwrap()[0].before_json.clone();
    let mut changed: Before = parse(&original).unwrap();
    changed.request_body.push(0);
    let corrupt = raw(&changed).unwrap();
    db.execute("UPDATE stonedun_attempts_v1 SET before_json=?", [&corrupt]).unwrap();
    assert!(matches!(rows(&db), Err(Error::Invalid)));
    db.execute("UPDATE stonedun_attempts_v1 SET day=day+1", []).unwrap();
    BEFORE_VALIDATIONS.with(|count| count.set(0));
    assert!(matches!(rows(&db), Err(Error::Storage)));
    assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), 0);
    assert_eq!(db.query_row::<String, _, _>(
        "SELECT before_json FROM stonedun_attempts_v1", [], |row| row.get(0),
    ).unwrap(), corrupt);
}

#[test]
fn stonedun25_warmed_before_revalidates_changed_fields_and_reloads_changed_sql_rows() {
    let fixture = Fixture::free_sweep();
    fixture.before.validate().unwrap();
    for field in 0..5 {
        let mut changed = fixture.before.clone();
        match field {
            0 => changed.request_body.push(0),
            1 => changed.origin.rid += 1,
            2 => changed.day += 1,
            3 => changed.native_clock["data"]["time"] = json!(0),
            _ => { changed.wallet["data"].as_object_mut().unwrap().remove("gold"); }
        }
        BEFORE_VALIDATIONS.with(|count| count.set(0));
        assert!(changed.proposal().is_err());
        assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), 1);
    }
    let _permit = fixture.journal.reserve_stonedun(fixture.original()).unwrap();
    let db = fixture.db();
    let loaded = rows(&db).unwrap();
    loaded[0].before.proposal().unwrap();
    let original = loaded[0].before_json.clone();
    let mut corrupt: Before = parse(&original).unwrap();
    corrupt.request_body.push(0);
    let corrupt = raw(&corrupt).unwrap();
    assert!(parse::<Before>(&corrupt).is_ok());
    db.execute("UPDATE stonedun_attempts_v1 SET before_json=?", [&corrupt]).unwrap();
    BEFORE_VALIDATIONS.with(|count| count.set(0));
    assert!(rows(&db).is_err());
    assert_eq!(BEFORE_VALIDATIONS.with(std::cell::Cell::get), 1);
    let retained: String = db.query_row(
        "SELECT before_json FROM stonedun_attempts_v1", [], |row| row.get(0),
    ).unwrap();
    assert_eq!(retained, corrupt);
}

#[test]
fn stonedun31_complete_row_derives_known_and_early_cost_once_per_current_scan() {
    for fixture in [Fixture::free_sweep(), Fixture::paid_sweep()] {
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        permit.finish_known(&fixture.publication()).unwrap();
        let db = fixture.db();
        for _ in 0..2 {
            KNOWN_VALIDATIONS.with(|count| count.set(0));
            RESOURCE_VALIDATIONS.with(|count| count.set(0));
            let stored = rows(&db).unwrap();
            assert_eq!(stored.len(), 1);
            assert_eq!(stored[0].state, "complete");
            assert_eq!(KNOWN_VALIDATIONS.with(std::cell::Cell::get), 1);
            // The distinct final transcript is still independently derived.
            assert_eq!(RESOURCE_VALIDATIONS.with(std::cell::Cell::get), 2);
        }
    }
}

#[test]
fn stonedun31_complete_row_rereads_changed_facts_and_linked_debit_without_restoring() {
    for field in 0..5 {
        let fixture = Fixture::paid_sweep();
        let mut permit = fixture.acknowledged();
        permit.record_known(&fixture.known(None)).unwrap();
        permit.record_resources(&fixture.resources()).unwrap();
        permit.finish_known(&fixture.publication()).unwrap();
        let db = fixture.db();
        assert_eq!(rows(&db).unwrap()[0].state, "complete");
        if field == 4 {
            db.execute("UPDATE entries SET spent=spent+1", []).unwrap();
            assert!(rows(&db).is_err());
            let spent: u32 = db.query_row(
                "SELECT spent FROM entries", [], |row| row.get(0),
            ).unwrap();
            assert_eq!(spent, 101);
            continue;
        }
        let column = ["ack_json", "known_json", "cost_json", "terminal_json"][field];
        let original: String = db.query_row(
            &format!("SELECT {column} FROM stonedun_attempts_v1"), [], |row| row.get(0),
        ).unwrap();
        let corrupt = match field {
            0 => {
                let mut corrupt: Ack = parse(&original).unwrap();
                corrupt.packet = fact(&receive(
                    number_sequence(&corrupt.packet).unwrap(), 13032,
                    json!({"code":1,"msg":"","id":0}),
                ));
                raw(&corrupt).unwrap()
            }
            1 => {
                let mut corrupt: Known = parse(&original).unwrap();
                corrupt.native_clock = fact(&receive(
                    number_sequence(&corrupt.native_clock).unwrap(), 1199, json!({"time":0}),
                ));
                raw(&corrupt).unwrap()
            }
            2 => {
                let mut corrupt: Resources = parse(&original).unwrap();
                corrupt.after_wallet = wallet_fact(
                    number_sequence(&corrupt.after_wallet).unwrap(), 5000,
                );
                raw(&corrupt).unwrap()
            }
            3 => {
                let mut corrupt: Terminal = parse(&original).unwrap();
                let Terminal::Complete { final_resources, .. } = &mut corrupt else {
                    panic!("expected completed original row");
                };
                final_resources.known_sha256 = "A".repeat(64);
                raw(&corrupt).unwrap()
            }
            _ => unreachable!(),
        };
        db.execute(
            &format!("UPDATE stonedun_attempts_v1 SET {column}=?"), [&corrupt],
        ).unwrap();
        assert!(rows(&db).is_err());
        let retained: String = db.query_row(
            &format!("SELECT {column} FROM stonedun_attempts_v1"), [], |row| row.get(0),
        ).unwrap();
        assert_eq!(retained, corrupt);
    }
}
