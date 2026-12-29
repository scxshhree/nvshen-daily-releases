use super::*;

#[derive(Clone, Copy, Debug)]
enum Shape {
    Donation,
    Box(u8),
}

impl Shape {
    fn box_claim(self) -> bool {
        matches!(self, Self::Box(_))
    }

    fn counts(self, completed: bool) -> [u8; 3] {
        [u8::from(self.box_claim() || completed), 0, 0]
    }

    fn boxes(self, completed: bool) -> Vec<u8> {
        match self {
            Self::Donation => vec![],
            Self::Box(id) => (1..(if completed { id + 1 } else { id })).collect(),
        }
    }

    fn activity(self, completed: bool) -> u32 {
        match self {
            Self::Donation => {
                if completed {
                    50
                } else {
                    0
                }
            }
            Self::Box(_) => 3000,
        }
    }

    fn coin(self, completed: bool) -> u32 {
        match self {
            Self::Donation if completed => 1056,
            Self::Box(id) if completed => 21056 + [10000, 15000, 20000][usize::from(id - 1)],
            _ => 21056,
        }
    }

    fn state(self, completed: bool) -> Value {
        own_state(
            self.counts(completed),
            &self.boxes(completed),
            self.activity(completed),
        )
    }

    fn options(self) -> Value {
        json!({"do_donate":!self.box_claim(),"claim":self.box_claim(),"types":[1]})
    }
}

fn own_state(counts: [u8; 3], claimed: &[u8], activity: u32) -> Value {
    json!({
        "donate_list":counts.into_iter().enumerate()
            .map(|(index,num)| json!({"type":index+1,"num":num})).collect::<Vec<_>>(),
        "boxes":claimed.iter().map(|id| json!({"box_id":id})).collect::<Vec<_>>(),
        "donate_exp":activity,"day_send_num":0,"day_recv_num":0,
    })
}

fn role_frame(rid: u32, gid: u32) -> Vec<u8> {
    frame(
        10301,
        json!({
            "rid":rid,"srv_id":"ns_300","name":if rid == 7 { "Fixture" } else { "Other" },
            "lev":80,"gid":gid,"gsrv_id":"ns_300",
        }),
    )
}

fn observe_original(actor: &mut Actor, shape: Shape) -> DonationObservation {
    observe_original_at(actor, shape, shape.activity(false))
}

fn observe_original_at(actor: &mut Actor, shape: Shape, activity: u32) -> DonationObservation {
    let mut bytes = guild(9);
    bytes.extend(frame(
        13523,
        own_state(shape.counts(false), &shape.boxes(false), activity),
    ));
    bytes.extend(full(21056));
    remember(actor, bytes);
    pair(actor)
}

fn plan(codec: &Codec, observation: &DonationObservation, shape: Shape) -> Box<PlannedAction> {
    let inspection = observation.donation().retained_inspection(codec).unwrap();
    let planner = Planner::new(Rules::bundled().unwrap(), Some(&shape.options())).unwrap();
    let Next::Action(planned) = planner.next(&inspection, Some(observation.coin())).unwrap() else {
        panic!("one original native action must be eligible");
    };
    planned
}

struct Captured {
    session: Session,
    actor: Box<Actor>,
    peer: TcpStream,
    original: DonationObservation,
    planned: Box<PlannedAction>,
    duplicate: Box<PlannedAction>,
    compatible_other: Box<PlannedAction>,
    guard: DonationSendGuard,
    permit: Permit,
    journal: EconomicJournal,
    folder: tempfile::TempDir,
    codec: Arc<Codec>,
    ack: Packet,
}

async fn capture(shape: Shape, code: u8) -> Captured {
    capture_at(shape, code, shape.activity(false)).await
}

async fn capture_at(shape: Shape, code: u8, activity: u32) -> Captured {
    capture_reply(shape, code, activity, vec![]).await
}

async fn capture_reply(shape: Shape, code: u8, activity: u32, preack: Vec<u8>) -> Captured {
    let Fixture {
        session,
        mut actor,
        mut peer,
        scope,
        codec,
        ..
    } = fixture(shape.box_claim()).await;
    let original = observe_original_at(&mut actor, shape, activity);
    let planned = plan(&codec, &original, shape);
    let duplicate = plan(&codec, &original, shape);
    let other_original = observe_original_at(&mut actor, shape, activity);
    let compatible_other = plan(&codec, &other_original, shape);
    let fresh = observe_original_at(&mut actor, shape, activity);
    let quote = planned
        .quote(&selected(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let permit_quote = planned
        .quote(&selected(), NOW, Some(&"a".repeat(64)), None)
        .unwrap();
    let mut permit = journal.reserve(permit_quote).unwrap();
    permit.prepare_send(NOW).unwrap();
    let cancel = CancellationToken::new();
    let (guard, ()) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(
            planned.prepare_donation_send(
                &codec,
                &session,
                &scope,
                Constraints::role_day(),
                &quote,
                &fresh,
                &cancel,
            ),
            async {
                let Some(Message::PrepareDonationGuard {
                    preparation,
                    cancel,
                    reply,
                }) = actor.receiver.recv().await
                else {
                    panic!("only the typed original-plan preparation may be dispatched");
                };
                let result = actor.prepare_donation_guard_native(preparation, &cancel, &reply);
                assert!(reply.send(result).is_ok());
            },
        )
    })
    .await
    .unwrap();
    let guard = guard.unwrap();
    let action = planned.action().clone();
    let response = match shape {
        Shape::Donation => json!({"code":code,"msg":""}),
        Shape::Box(id) => json!({"code":code,"msg":"","box_id":id}),
    };
    let (ack, (), ()) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(
            permit.send_prepared_donation(&session, &guard, &cancel),
            async {
                let Some(Message::GuardedDonation {
                    handoff,
                    cancel,
                    reply,
                }) = actor.receiver.recv().await
                else {
                    panic!("the actual prepared permit must create the sealed handoff");
                };
                let result = actor
                    .perform_donation_guarded(&handoff, &cancel, &reply)
                    .await;
                assert!(reply.send(result).is_ok());
            },
            async {
                assert_eq!(
                    signed(&mut peer, action.command(), 1).await,
                    action.values()
                );
                let mut bytes = preack;
                bytes.extend(frame(action.command(), response));
                peer.write_all(&bytes).await.unwrap();
            },
        )
    })
    .await
    .unwrap();
    let ack = ack.unwrap();
    let wire = guard.wire_observation().unwrap();
    assert!(wire.cursor() < ack.sequence);
    assert_eq!(wire.cursor(), wire.observation().donation().cursor());
    assert_eq!(
        wire.cursor(),
        wire.native_guard().wire_assets().unwrap().sequence()
    );
    assert_eq!(
        wire.observation().coin().session_nonce(),
        session.scope_nonce()
    );
    assert_eq!(state(&folder), "attempted");
    Captured {
        session,
        actor,
        peer,
        original,
        planned,
        duplicate,
        compatible_other,
        guard,
        permit,
        journal,
        folder,
        codec,
        ack,
    }
}

impl Captured {
    async fn post(
        &mut self,
        extra: Vec<u8>,
        final_state: Value,
        final_coin: u32,
        refresh_coin: bool,
    ) -> Result<DonationObservation, Error> {
        let index = self.actor.index;
        let actor = &mut self.actor;
        let peer = &mut self.peer;
        let codec = self.codec.clone();
        let cancel = CancellationToken::new();
        let clock_body = codec.encode(1199, &json!({})).unwrap();
        let guild_body = codec.encode(13518, &json!({})).unwrap();
        let own_body = codec.encode(13523, &json!({})).unwrap();
        let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                async {
                    actor
                        .perform(1199, &clock_body, 1199, None)
                        .await
                        .map_err(|failure| Error::before(failure.cause))?;
                    actor
                        .perform(13518, &guild_body, 13518, None)
                        .await
                        .map_err(|failure| Error::before(failure.cause))?;
                    actor
                        .perform(13523, &own_body, 13523, None)
                        .await
                        .map_err(|failure| Error::before(failure.cause))?;
                    if refresh_coin {
                        actor
                            .observe_donation_observation(CoinQuery::Refresh, &cancel)
                            .await
                    } else {
                        actor
                            .capture_donation_observation(actor.coins.snapshot(), &cancel)
                            .map_err(Error::before)
                    }
                },
                async {
                    assert_eq!(signed(peer, 1199, index + 1).await, json!({}));
                    let mut bytes = extra;
                    bytes.extend(frame(1199, json!({"time":NOW})));
                    peer.write_all(&bytes).await.unwrap();
                    assert_eq!(signed(peer, 13518, index + 2).await, json!({}));
                    peer.write_all(&guild(9)).await.unwrap();
                    assert_eq!(signed(peer, 13523, index + 3).await, json!({}));
                    peer.write_all(&frame(13523, final_state)).await.unwrap();
                    if refresh_coin {
                        let (command, body) = wire(peer).await;
                        assert_eq!(command, 10300);
                        assert!(body.is_empty());
                        peer.write_all(&full(final_coin)).await.unwrap();
                    }
                },
            )
        })
        .await
        .unwrap();
        result
    }

    fn success(
        &self,
        after: &DonationObservation,
    ) -> Result<crate::donation::VerifiedBenefit, crate::donation::Error> {
        self.planned.verify_paired_success(
            &self.codec,
            &self.ack,
            self.guard.wire_observation().unwrap(),
            after,
        )
    }

    fn rejection(
        &self,
        after: &DonationObservation,
    ) -> Result<crate::donation::VerifiedRejection, crate::donation::Error> {
        self.planned.verify_paired_rejection(
            &self.codec,
            &self.ack,
            self.guard.wire_observation().unwrap(),
            after,
        )
    }

    fn still_attempted(&self) {
        assert_eq!(
            state(&self.folder),
            "attempted",
            "verification cannot settle a permit"
        );
        assert_eq!(self.journal.pending().unwrap().len(), 1);
        let _ = self.permit.quote();
    }

    async fn close(mut self) {
        self.actor.stream.shutdown().await.unwrap();
        eof(&mut self.peer).await;
        drop(self.actor);
        tokio::time::timeout(Duration::from_secs(1), self.session.close())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn donation_postproof_exact_donation_and_each_original_lowest_box_succeed_without_settlement()
{
    for shape in [Shape::Donation, Shape::Box(1), Shape::Box(2), Shape::Box(3)] {
        let mut test = capture(shape, 1).await;
        let after = test
            .post(vec![], shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        let verified = test.success(&after).unwrap();
        assert_eq!(verified.action(), test.planned.action());
        let (wire, ack, post) = verified.sequences();
        assert_eq!(wire, test.guard.wire_observation().unwrap().cursor());
        assert_eq!(ack, test.ack.sequence);
        assert_eq!(post, after.cursor());
        let evidence = &verified.independent_evidence()["nativeWindow"];
        assert_eq!(evidence["wireCursor"], wire);
        assert_eq!(evidence["ackCursor"], ack);
        assert_eq!(evidence["postCursor"], post);
        assert!(evidence["transitionSequence"].as_u64().is_some());
        let events = evidence["events"].as_array().unwrap();
        assert_eq!(events.len() as u64, post - wire);
        for (index, event) in events.iter().enumerate() {
            assert_eq!(event["sequence"], wire + index as u64 + 1);
        }
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_exact_unchanged_donation_and_box_rejections_require_independent_reads()
{
    for shape in [Shape::Donation, Shape::Box(1), Shape::Box(2), Shape::Box(3)] {
        let mut test = capture(shape, 0).await;
        let mut extra = frame(13523, shape.state(false));
        extra.extend(frame(13523, shape.state(false)));
        let after = test
            .post(extra, shape.state(false), shape.coin(false), true)
            .await
            .unwrap();
        let verified = test.rejection(&after).unwrap();
        assert_eq!(verified.action(), test.planned.action());
        assert_eq!(verified.protected(), verified.unchanged());
        assert!(verified.independent_evidence()["nativeWindow"]["transitionSequence"].is_null());
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_repeated_original_then_repeated_exact_legal_full_states_are_allowed() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 1).await;
        let mut extra = frame(13523, shape.state(false));
        extra.extend(frame(13523, shape.state(false)));
        extra.extend(frame(13523, shape.state(true)));
        extra.extend(frame(13523, shape.state(true)));
        let after = test
            .post(extra, shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        test.success(&after).unwrap();
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_exact_result_before_ack_is_accepted_only_with_fresh_full_postreads() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut preack = frame(13523, shape.state(true));
        preack.extend(full(shape.coin(true)));
        let mut test = capture_reply(shape, 1, shape.activity(false), preack).await;
        let after = test
            .post(vec![], shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        let verified = test.success(&after).unwrap();
        let transition = verified.independent_evidence()["nativeWindow"]["transitionSequence"]
            .as_u64()
            .unwrap();
        assert!(transition < test.ack.sequence);
        assert!(after.coin().values().unwrap().full_baseline().sequence() > test.ack.sequence);
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_exact_transition_then_return_to_original_cannot_be_hidden_by_final_success(
) {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 1).await;
        let activity = shape.activity(true);
        let legal = own_state(shape.counts(true), &shape.boxes(true), activity);
        let old = own_state(shape.counts(false), &shape.boxes(false), activity);
        let mut extra = frame(13523, legal);
        extra.extend(frame(13523, old));
        let after = test
            .post(extra, shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err(), "{shape:?}");
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_an_extra_own_type_or_count_cannot_be_healed_by_the_expected_final_reply(
) {
    for shape in [Shape::Donation, Shape::Box(1)] {
        for counts in [[2, 0, 0], [1, 1, 0], [1, 0, 1]] {
            let mut test = capture(shape, 1).await;
            let extra = frame(
                13523,
                own_state(counts, &shape.boxes(false), shape.activity(true)),
            );
            let after = test
                .post(extra, shape.state(true), shape.coin(true), true)
                .await
                .unwrap();
            assert!(test.success(&after).is_err(), "{shape:?}/{counts:?}");
            test.still_attempted();
            test.close().await;
        }
    }
}

#[tokio::test]
async fn donation_postproof_an_extra_or_missing_claimed_box_cannot_be_hidden_by_final_selected_box()
{
    for shape in [Shape::Donation, Shape::Box(1), Shape::Box(2), Shape::Box(3)] {
        let mut test = capture(shape, 1).await;
        let unexpected = match shape {
            Shape::Donation => vec![1],
            Shape::Box(1) => vec![1, 3],
            Shape::Box(2) => vec![],
            Shape::Box(_) => vec![1, 3],
        };
        let extra = frame(
            13523,
            own_state(shape.counts(true), &unexpected, shape.activity(true)),
        );
        let after = test
            .post(extra, shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err(), "{shape:?}");
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_both_day_counters_are_protected_even_when_restored() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        for field in ["day_send_num", "day_recv_num"] {
            let mut test = capture(shape, 1).await;
            let mut changed = shape.state(true);
            changed[field] = json!(1);
            let after = test
                .post(
                    frame(13523, changed),
                    shape.state(true),
                    shape.coin(true),
                    true,
                )
                .await
                .unwrap();
            assert!(test.success(&after).is_err(), "{shape:?}/{field}");
            test.close().await;
        }
    }
}

#[tokio::test]
async fn donation_postproof_selected_role_or_guild_switch_and_return_is_rejected() {
    for fault in ["role", "guild", "roleGuild"] {
        let shape = Shape::Donation;
        let mut test = capture(shape, 1).await;
        let mut extra = match fault {
            "role" => role_frame(8, 9),
            "guild" => guild(10),
            "roleGuild" => role_frame(7, 10),
            _ => unreachable!(),
        };
        extra.extend(role_frame(7, 9));
        extra.extend(guild(9));
        let after = test
            .post(extra, shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err(), "{fault}");
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_latest_malformed_then_complete_healing_never_removes_postwire_invalidation(
) {
    for command in [10301, 13518, 13523, 13575] {
        let shape = Shape::Donation;
        let mut test = capture(shape, 1).await;
        let mut extra = codec::frame(command, &[0]).unwrap();
        extra.extend(role_frame(7, 9));
        extra.extend(guild(9));
        let after = test
            .post(extra, shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err(), "{command}");
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_shared_growth_is_allowed_without_changing_original_box_or_own_proof() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 1).await;
        let start = shape.activity(false);
        let mut extra = frame(13575, json!({"donate_exp":start+1000}));
        extra.extend(frame(13575, json!({"donate_exp":start+2000})));
        let final_state = own_state(shape.counts(true), &shape.boxes(true), start + 3000);
        let after = test
            .post(extra, final_state, shape.coin(true), true)
            .await
            .unwrap();
        let verified = test.success(&after).unwrap();
        assert_eq!(verified.action(), test.planned.action());
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_shared_regression_then_recovery_is_not_hidden_by_final_growth() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 1).await;
        let high = shape.activity(false) + 1000;
        let mut extra = frame(13575, json!({"donate_exp":high}));
        extra.extend(frame(13575, json!({"donate_exp":high-1})));
        extra.extend(frame(13575, json!({"donate_exp":high})));
        let final_state = own_state(shape.counts(true), &shape.boxes(true), high);
        let after = test
            .post(extra, final_state, shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err());
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_full_own_shared_activity_must_not_regress_after_a_push() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let mut extra = frame(13575, json!({"donate_exp":1000}));
    extra.extend(frame(13523, own_state([1, 0, 0], &[], 999)));
    let after = test
        .post(extra, own_state([1, 0, 0], &[], 1000), 1056, true)
        .await
        .unwrap();
    assert!(test.success(&after).is_err());
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_ack_success_without_any_own_transition_is_not_a_benefit() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 1).await;
        let after = test
            .post(vec![], shape.state(false), shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err());
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_rejection_refuses_any_own_or_box_change_even_when_returned() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 0).await;
        let mut extra = frame(13523, shape.state(true));
        extra.extend(frame(
            13523,
            own_state(
                shape.counts(false),
                &shape.boxes(false),
                shape.activity(true),
            ),
        ));
        let after = test
            .post(
                extra,
                own_state(
                    shape.counts(false),
                    &shape.boxes(false),
                    shape.activity(true),
                ),
                shape.coin(false),
                true,
            )
            .await
            .unwrap();
        assert!(test.rejection(&after).is_err());
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_rejection_allows_only_monotonic_shared_growth_with_same_protected_own()
{
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 0).await;
        let activity = shape.activity(false) + 1000;
        let after = test
            .post(
                frame(13575, json!({"donate_exp":activity})),
                own_state(shape.counts(false), &shape.boxes(false), activity),
                shape.coin(false),
                true,
            )
            .await
            .unwrap();
        test.rejection(&after).unwrap();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_rejection_also_refuses_context_invalidity_history_loss_and_extra_changes(
) {
    for fault in [
        "role",
        "guild",
        "malformed",
        "sharedRegression",
        "eviction",
        "gap",
        "day",
        "extraBox",
        "otherType",
    ] {
        let shape = Shape::Donation;
        let mut test = capture(shape, 0).await;
        let mut activity = 0;
        let mut extra = match fault {
            "role" => role_frame(8, 9),
            "guild" => guild(10),
            "malformed" => codec::frame(13523, &[0]).unwrap(),
            "sharedRegression" => {
                activity = 1000;
                let mut bytes = frame(13575, json!({"donate_exp":1000}));
                bytes.extend(frame(13575, json!({"donate_exp":999})));
                bytes
            }
            "eviction" => {
                let mut bytes = vec![];
                for _ in 0..130 {
                    bytes.extend(frame(1199, json!({"time":NOW})));
                }
                bytes
            }
            "gap" => {
                test.actor.sequence += 1;
                role_frame(7, 9)
            }
            "day" => {
                let mut changed = shape.state(false);
                changed["day_recv_num"] = json!(1);
                frame(13523, changed)
            }
            "extraBox" => frame(13523, own_state([0, 0, 0], &[1], 0)),
            "otherType" => frame(13523, own_state([0, 1, 0], &[], 0)),
            _ => unreachable!(),
        };
        extra.extend(role_frame(7, 9));
        extra.extend(guild(9));
        let after = test
            .post(extra, own_state([0, 0, 0], &[], activity), 21056, true)
            .await
            .unwrap();
        assert!(test.rejection(&after).is_err(), "{fault}");
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_original_wire_binding_rejects_a_compatible_different_native_plan() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let after = test
        .post(vec![], shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    let wire = test.guard.wire_observation().unwrap();
    let wire_inspection = wire
        .observation()
        .donation()
        .retained_inspection(&test.codec)
        .unwrap();
    test.compatible_other
        .check_preflight(&wire_inspection, Some(wire.observation().coin()))
        .unwrap();
    assert!(wire.check_planned(&test.compatible_other).is_err());
    assert!(test
        .compatible_other
        .verify_paired_success(&test.codec, &test.ack, wire, &after)
        .is_err());
    wire.check_planned(&test.planned).unwrap();
    wire.check_planned(&test.duplicate).unwrap();
    test.duplicate
        .verify_paired_success(&test.codec, &test.ack, wire, &after)
        .unwrap();
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_original_wire_binding_cannot_be_reused_for_another_eligible_action() {
    let shape = Shape::Donation;
    let mut test = capture_at(shape, 1, 3000).await;
    let original = test
        .original
        .donation()
        .retained_inspection(&test.codec)
        .unwrap();
    let options = json!({"do_donate":false,"claim":true,"types":[1]});
    let planner = Planner::new(Rules::bundled().unwrap(), Some(&options)).unwrap();
    let Next::Action(foreign_action) = planner.next(&original, Some(test.original.coin())).unwrap()
    else {
        panic!("the same original native state also permits its lowest box");
    };
    assert!(matches!(
        foreign_action.action(),
        Action::DonationBox { box_id: 1, .. }
    ));
    let wire = test.guard.wire_observation().unwrap();
    let wire_inspection = wire
        .observation()
        .donation()
        .retained_inspection(&test.codec)
        .unwrap();
    foreign_action
        .check_preflight(&wire_inspection, Some(wire.observation().coin()))
        .unwrap();
    assert!(wire.check_planned(&foreign_action).is_err());
    let after = test
        .post(vec![], own_state([1, 0, 0], &[], 3050), 1056, true)
        .await
        .unwrap();
    test.success(&after).unwrap();
    assert!(foreign_action
        .verify_paired_success(
            &test.codec,
            &test.ack,
            test.guard.wire_observation().unwrap(),
            &after,
        )
        .is_err());
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_original_wire_binding_rejects_an_otherwise_equal_foreign_coin_session_plan(
) {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let Fixture {
        session,
        mut actor,
        mut peer,
        ..
    } = fixture(false).await;
    let foreign = observe_original(&mut actor, shape);
    assert_eq!(test.original.coin().cursor(), foreign.coin().cursor());
    assert_ne!(
        test.original.coin().session_nonce(),
        foreign.coin().session_nonce()
    );
    let original = test
        .original
        .donation()
        .retained_inspection(&test.codec)
        .unwrap();
    let planner = Planner::new(Rules::bundled().unwrap(), Some(&shape.options())).unwrap();
    let Next::Action(foreign_coin_plan) = planner.next(&original, Some(foreign.coin())).unwrap()
    else {
        panic!("same original native evidence and affordable foreign coin must make the control");
    };
    assert_eq!(foreign_coin_plan.action(), test.planned.action());
    assert!(test
        .guard
        .wire_observation()
        .unwrap()
        .check_planned(&foreign_coin_plan)
        .is_err());
    let after = test
        .post(vec![], shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    assert!(foreign_coin_plan
        .verify_paired_success(
            &test.codec,
            &test.ack,
            test.guard.wire_observation().unwrap(),
            &after,
        )
        .is_err());
    test.success(&after).unwrap();
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(Duration::from_secs(1), session.close())
        .await
        .unwrap();
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_a_foreign_actual_actor_pair_is_not_the_post_state_of_this_wire() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let after = test
        .post(vec![], shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    test.success(&after).unwrap();
    let Fixture {
        session,
        mut actor,
        mut peer,
        ..
    } = fixture(false).await;
    let foreign = observe_original(&mut actor, shape);
    assert!(test.success(&foreign).is_err());
    actor.stream.shutdown().await.unwrap();
    eof(&mut peer).await;
    drop(actor);
    tokio::time::timeout(Duration::from_secs(1), session.close())
        .await
        .unwrap();
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_wire_ack_post_cursors_must_be_strictly_ordered() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let after = test
        .post(vec![], shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    for sequence in [
        test.guard.wire_observation().unwrap().cursor(),
        after.cursor(),
        after.cursor() + 1,
    ] {
        let mut wrong = test.ack.clone();
        wrong.sequence = sequence;
        assert!(test
            .planned
            .verify_paired_success(
                &test.codec,
                &wrong,
                test.guard.wire_observation().unwrap(),
                &after,
            )
            .is_err());
    }
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_success_and_rejection_still_require_the_exact_business_ack_code() {
    let shape = Shape::Donation;
    for code in [0, 1] {
        let mut test = capture(shape, code).await;
        let completed = code == 0;
        let after = test
            .post(vec![], shape.state(completed), shape.coin(completed), true)
            .await
            .unwrap();
        if code == 0 {
            assert!(test.success(&after).is_err());
        } else {
            assert!(test.rejection(&after).is_err());
        }
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_a_donation_net_debit_cannot_mask_intervening_income_or_extra_changes() {
    for values in [vec![22056, 1056], vec![1056, 1057, 1056], vec![1000, 1056]] {
        let shape = Shape::Donation;
        let mut test = capture(shape, 1).await;
        let mut extra = vec![];
        for value in values {
            extra.extend(frame(10305, json!({"assets":[{"label":1,"val":value}]})));
        }
        let after = test
            .post(extra, shape.state(true), shape.coin(true), true)
            .await
            .unwrap();
        assert!(test.success(&after).is_err());
        test.still_attempted();
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_box_income_cannot_mask_a_coin_debit_that_later_recovers() {
    let shape = Shape::Box(1);
    let mut test = capture(shape, 1).await;
    let extra = frame(10305, json!({"assets":[{"label":1,"val":20000}]}));
    let after = test
        .post(extra, shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    assert!(test.success(&after).is_err());
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_rejection_coin_changes_and_healing_cannot_be_hidden_by_equal_endpoints()
{
    for shape in [Shape::Donation, Shape::Box(1)] {
        let mut test = capture(shape, 0).await;
        let mut extra = frame(10305, json!({"assets":[{"label":1,"val":20000}]}));
        extra.extend(frame(10305, json!({"assets":[{"label":1,"val":21056}]})));
        let after = test
            .post(extra, shape.state(false), shape.coin(false), true)
            .await
            .unwrap();
        assert!(test.rejection(&after).is_err());
        test.close().await;
    }
}

#[tokio::test]
async fn donation_postproof_coin_invalidation_then_a_valid_full_reply_stays_contaminated() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let extra = codec::frame(10305, &[0]).unwrap();
    let after = test
        .post(extra, shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    assert!(test.success(&after).is_err());
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_fresh_postack_full_coin_is_required_for_success_and_rejection() {
    for shape in [Shape::Donation, Shape::Box(1)] {
        for code in [0, 1] {
            let preack = full(shape.coin(code == 1));
            let mut test = capture_reply(shape, code, shape.activity(false), preack).await;
            let after = test
                .post(vec![], shape.state(code == 1), shape.coin(code == 1), false)
                .await
                .unwrap();
            if code == 0 {
                assert!(test.rejection(&after).is_err());
            } else {
                assert!(test.success(&after).is_err());
            }
            test.close().await;
        }
    }
}

#[tokio::test]
async fn donation_postproof_evicted_continuous_native_window_is_not_rebuilt_from_latest_facts() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    let mut extra = vec![];
    for _ in 0..130 {
        extra.extend(frame(1199, json!({"time":NOW})));
    }
    let after = test
        .post(extra, shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    assert!(test.success(&after).is_err());
    test.still_attempted();
    test.close().await;
}

#[tokio::test]
async fn donation_postproof_a_lost_receive_cursor_stays_invalid_after_complete_new_facts() {
    let shape = Shape::Donation;
    let mut test = capture(shape, 1).await;
    test.actor.sequence += 1;
    let mut extra = role_frame(7, 9);
    extra.extend(role_frame(7, 9));
    let after = test
        .post(extra, shape.state(true), shape.coin(true), true)
        .await
        .unwrap();
    assert!(test.success(&after).is_err());
    test.still_attempted();
    test.close().await;
}
