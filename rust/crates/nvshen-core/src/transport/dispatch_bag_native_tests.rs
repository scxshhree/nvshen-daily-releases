use super::*;
use crate::{
    assets::diamond_history::{dispatch_execute_diamonds::DispatchDiamonds, DiamondTracker},
    codec,
    dispatch_execute::{
        bag::{BagError, DispatchBagObservation, MissingFact},
        tests::{assets, Fixture, NOW},
        Context, OrderList,
    },
    free_rewards::dispatch_claim_native::Assigned,
    run_scope::{Constraints, NativeClock, RunScope},
};
use serde_json::json;
use std::time::{Duration, Instant};

fn row(id: u32, bid: u32, quantity: u32) -> Value {
    json!({
        "id":id,"base_id":bid,"bind":1,"quantity":quantity,"pos":12,
        "expire_type":0,"expire_time":0,"main_attr":[{"attr_id":4,"attr_val":9}],
        "enchant":7,"attr":[{"attr_id":2,"attr_val":5}],
        "extra_attr":[{"attr_id":8,"attr_val":3}],"score":51,"all_score":67,
        "extra":[{"extra_k":4,"extra_v":6}]
    })
}

fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence, command, body: body.into(), data: Some(decoded.data), tail: decoded.tail.into(),
    }
}

fn base(codec: &Codec, sequence: u64, rows: Vec<Value>) -> Packet {
    packet(codec,sequence,10500,json!({"volume":999,"open_times":0,"item_list":rows}))
}

fn update(codec: &Codec, sequence: u64, value: Value) -> Packet {
    let mut value = value.as_object().unwrap().clone();
    value.insert("storage".into(),json!(1));
    value.insert("gemstones".into(),json!([]));
    value.insert("holy_eqm_attr".into(),json!([]));
    packet(codec,sequence,10512,json!({"item_list":[Value::Object(value)]}))
}

struct Case {
    fixture: Fixture,
    state: OrdinaryBagState,
    currency: DiamondTracker,
    epoch: u64,
    started: Instant,
}

impl Case {
    fn new(assignment: bool, free: u8, tickets: u32) -> Self {
        Self::with_nonce(assignment,free,tickets,None)
    }

    fn with_nonce(
        assignment: bool, free: u8, tickets: u32, nonce: Option<crate::assets::SessionNonce>,
    ) -> Self {
        let mut fixture = if assignment { Fixture::assignment(0) } else { Fixture::refresh(free) };
        if let Some(nonce) = nonce { fixture.nonce = nonce; }
        let old = std::mem::take(&mut fixture.cache);
        let role = fixture.context.role().clone();
        let nonce = fixture.nonce;
        let mut case = Self {
            fixture, state: OrdinaryBagState::new(nonce), currency: DiamondTracker::new(nonce),
            epoch: 0, started: Instant::now(),
        };
        let request = case.state.begin_before(0).unwrap();
        case.state.mark_sent(&request).unwrap();
        let rows = if tickets == 0 { vec![] } else { vec![row(60,10002,tickets)] };
        case.feed(base(&case.fixture.codec,1,rows));
        case.feed(packet(&case.fixture.codec,2,10504,
            json!({"item_list":[row(61,10004,9)]})));
        case.finish(request);
        for mut packet in old {
            packet.sequence += 2;
            case.feed(packet);
        }
        let cache = &case.fixture.cache;
        case.fixture.context = Context::observe(
            &case.fixture.codec,nonce,"account","gjx",&role,NOW,
            &cache[2],&cache[3],&cache[4],&cache[5],&cache[6],&case.fixture.rules,
        ).unwrap();
        case
    }

    fn at(&self, sequence: u64) -> Instant {
        self.started + Duration::from_secs(sequence)
    }

    fn feed(&mut self, packet: Packet) {
        if matches!(packet.command,10510..=10512) {
            self.epoch += 1;
        }
        let at = self.at(packet.sequence);
        self.currency.remember(&self.fixture.codec,&packet,at);
        self.state.remember(&self.fixture.codec,&packet,at,self.epoch).unwrap();
        self.fixture.cache.push_back(packet);
    }

    fn next_sequence(&self) -> u64 {
        self.fixture.cache.back().unwrap().sequence + 1
    }

    fn finish(&mut self, request: BagRequest) {
        let at = self.at(self.fixture.cache.back().unwrap().sequence) + QUIET;
        self.state.finish_quiet(request,at,self.epoch,true).unwrap();
    }

    fn bind(&self, draft: &Draft) -> BagWire {
        let role = self.fixture.context.role();
        let scope = RunScope::synthetic(role,NOW,self.fixture.nonce).unwrap();
        let clock = NativeClock::from_packet(&self.fixture.codec,&self.fixture.cache[7]);
        let guard = scope.check(
            &self.fixture.codec,self.fixture.nonce,Some(&self.fixture.cache[2]),
            Some(&clock),0,&Constraints::role_day(),
        ).unwrap();
        let binding = WireBinding::capture(draft,&guard).unwrap();
        let bag = self.state.bind_before_wire(
            &self.fixture.codec,draft,&binding,self.currency.snapshot(),
        ).unwrap();
        guard.record_wire_assets(self.state.cursor,Some(self.fixture.context.assets())).unwrap();
        bag
    }

    fn result(&mut self, draft: &Draft, ticket_update: bool) -> ListTransition {
        let wire_cursor = self.state.cursor;
        let mut after = self.fixture.context.orders().state().clone();
        if let Some(selected) = draft.selection() {
            let order = after.order_list.iter_mut()
                .find(|order|order.order_id == selected.order_id()).unwrap();
            order.status = 2;
            order.end_time = NOW as u32 + 3600;
            order.assign_ids = selected.partner_ids().iter()
                .map(|id|Assigned { partner_id:*id }).collect();
        } else {
            if draft.kind() == ActionKind::FreeRefresh { after.free_times += 1; }
            else { after.coin_times += 1; }
            for order in after.order_list.iter_mut().filter(|order|order.status == 1) {
                order.order_id += 1000;
            }
        }
        let ack = packet(&self.fixture.codec,self.next_sequence(),draft.kind().command(),
            json!({"flag":1,"msg":""}));
        self.feed(ack.clone());
        if ticket_update {
            let quantity = self.state.last.as_ref().unwrap().page.instances()[&60].quantity();
            self.feed(update(&self.fixture.codec,self.next_sequence(),row(60,10002,quantity-1)));
        }
        let list = packet(&self.fixture.codec,self.next_sequence(),23800,json!(after));
        self.feed(list.clone());
        let after = OrderList::observe(&self.fixture.codec,self.fixture.nonce,&list).unwrap();
        ListTransition::recognize(draft,&self.fixture.codec,self.fixture.nonce,wire_cursor,&ack,
            &after,&self.fixture.cache,NOW,&self.fixture.rules).unwrap()
    }

    fn post_query(
        &mut self, wire: &BagWire, transition: &ListTransition, tickets: u32, gold: u32,
    ) -> BagObservation {
        let request = self.state.begin_after(wire,transition,self.epoch).unwrap();
        self.state.mark_sent(&request).unwrap();
        let rows = if tickets == 0 { vec![] } else { vec![row(60,10002,tickets)] };
        self.feed(base(&self.fixture.codec,self.next_sequence(),rows));
        self.feed(packet(&self.fixture.codec,self.next_sequence(),10504,
            json!({"item_list":[row(61,10004,9)]})));
        self.finish(request);
        let energy = 10_000-transition.draft().intelligence_cost();
        self.feed(packet(&self.fixture.codec,self.next_sequence(),10302,
            assets(&self.fixture.codec,gold,0,energy)));
        self.state.current(self.currency.snapshot()).unwrap()
    }

    fn proof(
        &self, wire: &BagWire, transition: &ListTransition, after: &BagObservation,
    ) -> BagResult<DispatchBagObservation> {
        let currency = DispatchDiamonds::observe(transition,wire.currency(),after.currency())
            .map_err(|_| BagError::Currency)?;
        DispatchBagObservation::observe(transition,wire,after,&self.fixture.codec,&currency)
    }
}

#[test]
fn native_ticket_transition_requires_exact_origin_and_keeps_completion_missing() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(531);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,true);
    let after = case.post_query(&wire,&transition,2,5000);
    let proof = case.proof(&wire,&transition,&after).unwrap();
    assert_eq!(proof.observed_tickets_used(),1);
    assert!(proof.belongs_to(&transition));
    assert_eq!(proof.require_confirmation(),
        Err(BagError::Prerequisite(MissingFact::ProtocolCompleteOrdinaryBag)));
    assert_eq!(proof.evidence()["observedDiamonds"],0);
    assert_eq!(proof.evidence()["completeResourceConfirmation"],false);
    assert_eq!(proof.missing_facts().len(),3);
}

#[test]
fn native_free_paid_and_assignment_have_zero_ticket_delta_with_original_currency() {
    for kind in [ActionKind::FreeRefresh,ActionKind::DiamondRefresh30,ActionKind::Assignment] {
        let tickets = if kind == ActionKind::DiamondRefresh30 {0} else {3};
        let free = if kind == ActionKind::FreeRefresh {0} else {2};
        let mut case = Case::new(kind == ActionKind::Assignment,free,tickets);
        let draft = case.fixture.draft(tickets);
        assert_eq!(draft.kind(),kind);
        let wire = case.bind(&draft);
        let transition = case.result(&draft,false);
        let after = case.post_query(&wire,&transition,tickets,5000-draft.configured_diamonds());
        let proof = case.proof(&wire,&transition,&after).unwrap();
        assert_eq!(proof.observed_tickets_used(),0);
        assert_eq!(proof.evidence()["observedDiamonds"],draft.configured_diamonds());
        assert!(proof.require_confirmation().is_err());
    }
}

#[test]
fn diamond30_or_offsetting_currency_cannot_explain_a_ticket_refresh() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,true);
    let after = case.post_query(&wire,&transition,2,4970);
    assert_eq!(case.proof(&wire,&transition,&after).err(),Some(BagError::Currency));
}

#[test]
fn original_currency_proof_cannot_end_before_the_independent_bag_query() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,true);
    case.feed(packet(&case.fixture.codec,case.next_sequence(),10302,
        assets(&case.fixture.codec,5000,0,10_000)));
    let early = case.currency.snapshot();
    let request = case.state.begin_after(&wire,&transition,case.epoch).unwrap();
    case.state.mark_sent(&request).unwrap();
    case.feed(base(&case.fixture.codec,case.next_sequence(),
        vec![row(60,10002,2),row(61,10004,9)]));
    case.finish(request);
    let after = case.state.current(case.currency.snapshot()).unwrap();
    let proof = DispatchDiamonds::observe(&transition,wire.currency(),&early).unwrap();
    assert_eq!(DispatchBagObservation::observe(&transition,&wire,&after,
        &case.fixture.codec,&proof).err(),Some(BagError::Currency));
    assert!(case.proof(&wire,&transition,&after).is_err());
}

#[test]
fn foreign_equal_value_currency_tracker_is_not_the_original_actor_capture() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,true);
    let after = case.post_query(&wire,&transition,2,5000);
    let mut other = DiamondTracker::new(case.fixture.nonce);
    let mut before = None;
    for packet in &case.fixture.cache {
        other.remember(&case.fixture.codec,packet,case.at(packet.sequence));
        if packet.sequence == wire.cursor() { before = Some(other.snapshot()); }
    }
    let foreign = DispatchDiamonds::observe(&transition,&before.unwrap(),&other.snapshot()).unwrap();
    assert_eq!(DispatchBagObservation::observe(&transition,&wire,&after,
        &case.fixture.codec,&foreign).err(),Some(BagError::Currency));
}

#[test]
fn same_numbers_reencoded_list_or_ack_are_not_native_body_custody() {
    for target in [23800,23804] {
        let mut case = Case::new(false,2,3);
        let draft = case.fixture.draft(3);
        let wire = case.bind(&draft);
        let transition = case.result(&draft,true);
        let after = case.post_query(&wire,&transition,2,5000);
        let mut forged = case.fixture.cache.clone();
        let selected = forged.iter_mut().find(|packet|
            packet.command == target && packet.sequence > wire.cursor()).unwrap();
        *selected = packet(&case.fixture.codec,selected.sequence,target,
            selected.data.clone().unwrap());
        let ack = forged.iter().find(|packet|packet.sequence == transition.ack_cursor()).unwrap();
        let list = forged.iter().find(|packet|packet.sequence == transition.after_cursor()).unwrap();
        let observed = OrderList::observe(&case.fixture.codec,case.fixture.nonce,list).unwrap();
        let reconstructed = ListTransition::recognize(&draft,&case.fixture.codec,case.fixture.nonce,
            wire.cursor(),ack,&observed,&forged,NOW,&case.fixture.rules).unwrap();
        assert!(case.proof(&wire,&reconstructed,&after).is_err(), "{target}");
    }
}

#[test]
fn equal_draft_reconstruction_and_foreign_same_nonce_tracker_cannot_bind() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,true);
    let after = case.post_query(&wire,&transition,2,5000);
    let mut other = Case::with_nonce(false,2,3,Some(case.fixture.nonce));
    let other_draft = other.fixture.draft(3);
    let other_wire = other.bind(&other_draft);
    let other_transition = other.result(&other_draft,true);
    let other_after = other.post_query(&other_wire,&other_transition,2,5000);
    assert!(case.proof(&wire,&transition,&other_after).is_err());
    let mut same = transition.clone();
    let equal_draft = case.fixture.draft(3);
    assert!(!same.belongs_to(&equal_draft));
    assert!(after.check_same_action(&other_wire,&same).is_err());
    same = other_transition;
    assert!(wire.check_transition(&same).is_err());
}

#[test]
fn endpoint_decrease_without_the_native_instance_update_remains_unknown() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,false);
    let after = case.post_query(&wire,&transition,2,5000);
    assert_eq!(case.proof(&wire,&transition,&after).err(),Some(BagError::Delta));
}

#[test]
fn unrelated_loss_in_full_supplement_refuses_without_erasing_known_list_count() {
    let mut case = Case::new(true,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,false);
    let request = case.state.begin_after(&wire,&transition,case.epoch).unwrap();
    case.state.mark_sent(&request).unwrap();
    case.feed(base(&case.fixture.codec,case.next_sequence(),vec![row(60,10002,3)]));
    case.feed(packet(&case.fixture.codec,case.next_sequence(),10504,
        json!({"item_list":[row(61,10004,8)]})));
    case.finish(request);
    case.feed(packet(&case.fixture.codec,case.next_sequence(),10302,
        assets(&case.fixture.codec,5000,0,8000)));
    let after = case.state.current(case.currency.snapshot()).unwrap();
    assert!(case.proof(&wire,&transition,&after).is_err());
    assert_eq!(transition.assignment_count(),1);
}

#[test]
fn missing_send_mark_partial_tcp_and_short_quiet_window_are_sticky() {
    for fault in ["notSent","partial","short"] {
        let codec = Codec::bundled().unwrap();
        let mut state = OrdinaryBagState::new(crate::assets::SessionNonce::generate());
        let request = state.begin_before(0).unwrap();
        let started = Instant::now();
        if fault != "notSent" { state.mark_sent(&request).unwrap(); }
        let result = state.remember(codec,&base(codec,1,vec![]),started,0);
        if fault == "notSent" {
            assert_eq!(result,Err(BagError::QueryNotSent));
            assert!(state.mark_sent(&request).is_err());
        } else {
            result.unwrap();
            let at = started + if fault == "short" {Duration::from_millis(249)} else {QUIET};
            let expected = if fault == "partial" {BagError::PartialBuffer} else {BagError::QuietWindow};
            assert_eq!(state.finish_quiet(request,at,0,fault != "partial"),Err(expected));
            assert!(state.begin_before(0).is_err());
        }
    }
}

#[test]
fn sequence_time_epoch_and_partial_native_packet_failures_cannot_heal() {
    let codec = Codec::bundled().unwrap();
    for fault in ["sequence","time","epoch","body"] {
        let mut state = OrdinaryBagState::new(crate::assets::SessionNonce::generate());
        let at = Instant::now();
        state.remember(codec,&packet(codec,1,1199,json!({"time":NOW})),at,0).unwrap();
        let mut next = packet(codec,if fault == "sequence" {3} else {2},1199,json!({"time":NOW}));
        if fault == "body" { next.body = vec![0].into(); }
        assert!(state.remember(codec,&next,
            if fault == "time" {at-Duration::from_millis(1)} else {at},
            u64::from(fault == "epoch")).is_err(), "{fault}");
        assert!(state.remember(codec,&packet(codec,3,1199,json!({"time":NOW})),at,0).is_err());
        assert!(state.begin_before(0).is_err());
    }
}

#[test]
fn retained_eviction_late_supplements_and_new_packets_refuse_old_captures() {
    let mut case = Case::new(false,2,3);
    let draft = case.fixture.draft(3);
    let wire = case.bind(&draft);
    let transition = case.result(&draft,true);
    let after = case.post_query(&wire,&transition,2,5000);
    case.feed(packet(&case.fixture.codec,case.next_sequence(),1199,json!({"time":NOW})));
    assert!(!after.is_current());
    assert!(case.proof(&wire,&transition,&after).is_err());
    case.feed(packet(&case.fixture.codec,case.next_sequence(),10504,
        json!({"item_list":[row(62,10004,1)]})));
    let current = case.state.current(case.currency.snapshot()).unwrap();
    assert!(case.proof(&wire,&transition,&current).is_err());
    for _ in 0..HISTORY_LIMIT {
        case.feed(packet(&case.fixture.codec,case.next_sequence(),1199,json!({"time":NOW})));
    }
    assert!(case.state.current(case.currency.snapshot()).is_err());
}

#[test]
fn inventory_during_query_and_foreign_query_token_refuse_without_partial_publish() {
    let codec = Codec::bundled().unwrap();
    let nonce = crate::assets::SessionNonce::generate();
    let mut state = OrdinaryBagState::new(nonce);
    let mut other = OrdinaryBagState::new(nonce);
    let request = state.begin_before(0).unwrap();
    let foreign = other.begin_before(0).unwrap();
    assert!(state.mark_sent(&foreign).is_err());
    assert!(state.mark_sent(&request).is_err());
    let mut state = OrdinaryBagState::new(nonce);
    let request = state.begin_before(0).unwrap();
    state.mark_sent(&request).unwrap();
    let at = Instant::now();
    state.remember(codec,&base(codec,1,vec![row(60,10002,3)]),at,0).unwrap();
    assert!(state.remember(codec,&update(codec,2,row(60,10002,2)),
        at+Duration::from_millis(1),1).is_err());
    assert!(state.finish_quiet(request,at+QUIET,1,true).is_err());
}

#[test]
fn original_ticket_priority_blocks_hint_based_paid_or_ticket_misclassification() {
    for (observed,hint) in [(3,0),(0,3)] {
        let case = Case::new(false,2,observed);
        let draft = case.fixture.draft(hint);
        let scope = RunScope::synthetic(case.fixture.context.role(),NOW,case.fixture.nonce).unwrap();
        let clock = NativeClock::from_packet(&case.fixture.codec,&case.fixture.cache[7]);
        let guard = scope.check(&case.fixture.codec,case.fixture.nonce,
            Some(&case.fixture.cache[2]),Some(&clock),0,&Constraints::role_day()).unwrap();
        let binding = WireBinding::capture(&draft,&guard).unwrap();
        assert!(case.state.bind_before_wire(&case.fixture.codec,&draft,&binding,
            case.currency.snapshot()).is_err());
    }
}

#[test]
fn later_dispatch_mutation_or_inventory_input_stops_publication() {
    for command in [23804,1199] {
        let mut case = Case::new(false,2,3);
        let draft = case.fixture.draft(3);
        let wire = case.bind(&draft);
        let transition = case.result(&draft,true);
        let _ = case.post_query(&wire,&transition,2,5000);
        let value = if command == 1199 {json!({"time":NOW+86_400})}
            else {json!({"flag":1,"msg":""})};
        case.feed(packet(&case.fixture.codec,case.next_sequence(),command,value));
        let after = case.state.current(case.currency.snapshot()).unwrap();
        assert!(case.proof(&wire,&transition,&after).is_err());
        assert_eq!(transition.assignment_count(),0);
    }
}
