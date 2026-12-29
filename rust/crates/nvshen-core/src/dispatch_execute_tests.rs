use super::*;
use crate::{
    codec::{self, Field},
    dispatch_plan::{Entry, Provenance, RoleBinding},
    run_scope::{dispatch_execute_wire::WireBinding, Constraints, NativeClock, RunScope, SendGuard},
};
use std::collections::{BTreeMap, VecDeque};

pub(crate) const NOW: i64 = 1_793_621_877;
const CONFIG: &[u8] = include_bytes!("../../../bot/dispatch_cfg.json");

fn blank(fields: &[Field]) -> Value {
    fields.iter().map(|field| {
        let value = match field.kind.as_str() {
            "string" => json!(""),
            "array" => json!([]),
            _ => json!(0),
        };
        (field.name.clone(), value)
    }).collect()
}
pub(crate) fn packet(codec: &Codec, command: u16, value: Value, sequence: u64) -> Packet {
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    Packet { sequence, command, body: body.into(), data: Some(value), tail: vec![].into() }
}
fn role() -> Role {
    Role { rid:7, server_id:"ns_300".into(), name:"Dispatch execution fixture".into(), level:30 }
}
pub(crate) fn assets(codec: &Codec, gold: u32, red: u32, energy: u32) -> Value {
    let mut value = blank(&codec.schema.recv["10302"]);
    value["lev"] = json!(30);
    value["gold"] = json!(gold);
    value["red_gold"] = json!(red);
    value["energy"] = json!(energy);
    value["energy_max"] = json!(30_000);
    value
}
fn order(id: u32, bid: u32, status: u8, assigned: &[u32]) -> Value {
    json!({"order_id":id,"order_bid":bid,"status":status,
        "end_time":if status == 1 {0} else if status == 3 {NOW as u32 - 1} else {NOW as u32 + 3600},
        "assign_ids":assigned.iter().map(|id|json!({"partner_id":id})).collect::<Vec<_>>()})
}
fn state(rows: Vec<Value>, free: u8, nonfree: u32) -> Value {
    json!({"order_list":rows,"free_times":free,"coin_times":nonfree})
}
pub(crate) fn plan(row: Value) -> Plan {
    let origin = Provenance::new(
        "a".repeat(64), "b".repeat(64),
        BTreeMap::from([("task_params.json".into(),Some("c".repeat(64))),
            ("unattended_settings.json".into(),Some("d".repeat(64)))]),
        RoleBinding::new("account","gjx",7,"ns_300").unwrap(),
    ).unwrap();
    Plan::capture(Some(&row), &crate::care::defaults(), origin, Entry::Manual, None).unwrap()
}
pub(crate) fn runnable_plan() -> Plan {
    plan(json!({"max_orders":100,"auto_refresh":true,"stop_on_coin":false,"unlimited":true}))
}
pub(crate) struct Fixture {
    pub(crate) codec: Codec,
    pub(crate) nonce: SessionNonce,
    pub(crate) rules: Rules,
    pub(crate) context: Context,
    pub(crate) cache: VecDeque<Packet>,
}
impl Fixture {
    pub(crate) fn new(rows: Vec<Value>, free: u8, nonfree: u32, activity: u8) -> Self {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let nonce = SessionNonce::generate();
        let rules = Rules::from_pinned(CONFIG).unwrap();
        let selected = role();
        let mut role_value = blank(&codec.schema.recv["10301"]);
        role_value["rid"] = json!(selected.rid);
        role_value["srv_id"] = json!(selected.server_id);
        role_value["name"] = json!(selected.name);
        role_value["lev"] = json!(30);
        role_value["vip_lev"] = json!(1);
        let configuration: Value = serde_json::from_slice(CONFIG).unwrap();
        let bids = (1..=5).map(|camp| {
            configuration["partners"].as_object().unwrap().iter()
                .filter(|(_, value)| value.as_u64() == Some(camp))
                .map(|(key, _)| key.parse::<u32>().unwrap()).min().unwrap()
        }).collect::<Vec<_>>();
        let partner_fields = &codec.schema.recv["11000"].iter()
            .find(|field| field.name == "partners").unwrap().fields;
        let mut roster = blank(&codec.schema.recv["11000"]);
        roster["num"] = json!(90);
        roster["partners"] = json!((1u32..=90).map(|id| {
            let mut value = blank(partner_fields);
            value["partner_id"] = json!(id);
            value["bid"] = json!(bids[(id as usize - 1) % 5]);
            value["star"] = json!(10);
            value["power"] = json!(id * 100);
            value
        }).collect::<Vec<_>>());
        let packets = VecDeque::from([
            packet(&codec,10301,role_value,1),
            packet(&codec,10302,assets(&codec,5000,0,10_000),2),
            packet(&codec,11000,roster,3),
            packet(&codec,23805,json!({"flag":activity}),4),
            packet(&codec,23800,state(rows,free,nonfree),5),
            packet(&codec,1199,json!({"time":NOW}),6),
        ]);
        let context = Context::observe(
            &codec,nonce,"account","gjx",&selected,NOW,
            &packets[0],&packets[1],&packets[2],&packets[3],&packets[4],&rules,
        ).unwrap();
        Self { codec,nonce,rules,context,cache:packets }
    }
    pub(crate) fn assignment(activity: u8) -> Self {
        Self::new(vec![order(100,10205,1,&[])],2,3,activity)
    }
    pub(crate) fn refresh(free: u8) -> Self {
        Self::new(vec![order(100,10001,1,&[])],free,3,0)
    }
    fn recapture(&self) -> Result<Context> {
        Context::observe(&self.codec,self.nonce,"account","gjx",&role(),NOW,
            &self.cache[0],&self.cache[1],&self.cache[2],&self.cache[3],&self.cache[4],&self.rules)
    }
    pub(crate) fn draft(&self, tickets: u32) -> Draft {
        let plan = runnable_plan();
        match Draft::next(&plan,&plan.remaining(),&self.context,&self.rules,tickets).unwrap() {
            Next::Action(value) => value,
            _ => panic!("Expected an execution draft"),
        }
    }
    pub(crate) fn append_result(&mut self, draft: &Draft) -> ListTransition {
        let mut after = self.context.orders.state().clone();
        if let Some(selected) = draft.selection() {
            let row = after.order_list.iter_mut().find(|row|row.order_id == selected.order_id()).unwrap();
            row.status = 2;
            row.end_time = NOW as u32 + 3600;
            row.assign_ids = selected.partner_ids().iter()
                .map(|id|crate::free_rewards::dispatch_claim_native::Assigned {partner_id:*id}).collect();
        } else {
            let expected = draft.origin.refresh.as_ref().unwrap();
            after.free_times = expected.free_used;
            after.coin_times = expected.nonfree_used;
            for row in after.order_list.iter_mut().filter(|row|row.status == 1) {
                row.order_id += 1000;
            }
        }
        self.cache.push_back(packet(&self.codec,draft.kind().command(),json!({"flag":1,"msg":""}),7));
        self.cache.push_back(packet(&self.codec,23800,json!(after),8));
        let after = OrderList::observe(&self.codec,self.nonce,&self.cache[7]).unwrap();
        ListTransition::recognize(draft,&self.codec,self.nonce,6,&self.cache[6],&after,
            &self.cache,NOW,&self.rules).unwrap()
    }
    fn guard_for(&self, nonce: SessionNonce) -> SendGuard {
        let scope = RunScope::synthetic(&role(),NOW,nonce).unwrap();
        let clock = NativeClock::from_packet(&self.codec,&self.cache[5]);
        scope.check(&self.codec,nonce,Some(&self.cache[0]),Some(&clock),0,
            &Constraints::role_day()).unwrap()
    }
    pub(crate) fn guard(&self, draft: &Draft) -> WireBinding {
        let guard = self.guard_for(self.nonce);
        let binding = WireBinding::capture(draft,&guard).unwrap();
        guard.record_wire_assets(6,Some(&self.context.assets)).unwrap();
        binding
    }
    pub(crate) fn append_assets(&mut self, gold: u32, red: u32, energy: u32) -> Packet {
        let sequence = self.cache.back().unwrap().sequence + 1;
        let value = packet(&self.codec,10302,assets(&self.codec,gold,red,energy),sequence);
        self.cache.push_back(value.clone());
        value
    }
    fn recognize(&self, draft: &Draft) -> Result<ListTransition> {
        let after = OrderList::observe(&self.codec,self.nonce,&self.cache[7])?;
        ListTransition::recognize(draft,&self.codec,self.nonce,6,&self.cache[6],&after,
            &self.cache,NOW,&self.rules)
    }
}

#[test]
fn draft_has_no_wire_or_finance_authority_and_binds_one_original_capture() {
    let fixture = Fixture::assignment(0);
    let first = fixture.draft(531);
    let second = fixture.draft(531);
    assert!(first.same(&first.clone()));
    assert!(!first.same(&second));
    assert_eq!(first.kind(),ActionKind::Assignment);
    assert_eq!(first.intelligence_cost(),2000);
    assert_eq!(first.configured_diamonds(),0);
    assert_eq!(first.evidence()["grantsWireAuthority"],false);
    assert_eq!(first.evidence()["financialAdmissionProven"],false);
}
#[test]
fn current_role_identity_level_vip_and_packet_tails_are_not_defaulted() {
    for (key, value) in [("rid",json!(8)),("srv_id",json!("ns_301")),
        ("name",json!("Foreign")),("lev",json!(11)),("vip_lev",json!(99))] {
        let mut fixture = Fixture::assignment(0);
        let mut role = fixture.cache[0].data.clone().unwrap();
        role[key] = value;
        fixture.cache[0] = packet(&fixture.codec,10301,role,1);
        assert!(fixture.recapture().is_err());
    }
    let mut fixture = Fixture::assignment(0);
    fixture.cache[1].tail = vec![0].into();
    assert!(fixture.recapture().is_err());
}
#[test]
fn plan_role_binding_uses_the_existing_exact_spending_identity() {
    let fixture = Fixture::assignment(0);
    assert_eq!(fixture.context.evidence()["identity"],
        crate::spending::identity("account","gjx",7,"ns_300").unwrap());
    let mut different = fixture.context.clone();
    different.identity = crate::spending::identity("account","gjx",7,"ns_301").unwrap();
    let plan = runnable_plan();
    assert!(Draft::next(&plan,&plan.remaining(),&different,&fixture.rules,0).is_err());
}
#[test]
fn dispatch_old_orders_can_outlive_partners_but_new_teams_are_owned_and_idle() {
    for status in [2,3] {
        let mut fixture=Fixture::new(vec![order(1,10205,status,&[1,2,3]),order(2,10205,1,&[])],2,3,0);
        let mut roster=fixture.cache[2].data.clone().unwrap();
        roster["partners"].as_array_mut().unwrap().retain(|row|row["partner_id"]!=3);
        roster["num"]=json!(89);
        fixture.cache[2]=packet(&fixture.codec,11000,roster,3);
        fixture.context=fixture.recapture().unwrap();
        let draft=fixture.draft(0);
        let team=draft.selection().unwrap();
        assert_eq!(team.order_id(),2);
        assert!(team.partner_ids().iter().all(|id|(4..=90).contains(id)));
        fixture.append_result(&draft);
    }
}
#[test]
fn native_activity_selects_exact_2000_or_1800_intelligence() {
    for (activity, cost) in [(0,2000),(1,1800)] {
        let fixture = Fixture::assignment(activity);
        assert_eq!(fixture.draft(0).intelligence_cost(),cost);
    }
    let mut fixture = Fixture::assignment(0);
    fixture.cache[3] = packet(&fixture.codec,23805,json!({"flag":2}),4);
    assert!(fixture.recapture().is_err());
}
#[test]
fn free_ticket_and_paid_priority_never_prices_the_nonfree_counter_alone() {
    let free = Fixture::refresh(0).draft(531);
    assert_eq!(free.kind(),ActionKind::FreeRefresh);
    let ticket = Fixture::refresh(2).draft(531);
    assert_eq!(ticket.kind(),ActionKind::TicketRefresh);
    assert_eq!(ticket.configured_diamonds(),0);
    assert_eq!(ticket.origin.refresh.as_ref().unwrap().nonfree_used,4);
    assert_eq!(ticket.origin.refresh.as_ref().unwrap().tickets_consumed,1);
    let paid = Fixture::refresh(2).draft(0);
    assert_eq!(paid.kind(),ActionKind::DiamondRefresh30);
    assert_eq!(paid.configured_diamonds(),30);
}
#[test]
fn saved_paid_false_zero_refresh_and_reserve_block_paid_drafts() {
    let fixture = Fixture::refresh(2);
    for row in [json!({"auto_refresh":true,"stop_on_coin":true}),
        json!({"auto_refresh":true,"stop_on_coin":false,"refresh_max":0})] {
        let plan = plan(row);
        assert!(matches!(Draft::next(&plan,&plan.remaining(),&fixture.context,&fixture.rules,0).unwrap(),
            Next::RefreshBlocked(_)));
    }
    let mut context = fixture.context.clone();
    context.assets.data.as_mut().unwrap()["gold"] = json!(1029);
    let plan = runnable_plan();
    assert!(matches!(Draft::next(&plan,&plan.remaining(),&context,&fixture.rules,0).unwrap(),
        Next::RefreshBlocked(_)));
}
#[test]
fn dry_zero_claim_only_and_no_team_never_become_refresh_drafts() {
    let fixture = Fixture::assignment(0);
    let dry = plan(json!({"dry_run":true}));
    assert!(Draft::next(&dry,&dry.remaining(),&fixture.context,&fixture.rules,0).is_err());
    for row in [json!({"max_orders":0}),json!({"claim_only":true,"auto_refresh":true})] {
        let plan = plan(row);
        assert!(matches!(Draft::next(&plan,&plan.remaining(),&fixture.context,&fixture.rules,0).unwrap(),
            Next::NoAction(Decision::Disabled)));
    }
    let mut fixture = Fixture::new(vec![order(100,10501,1,&[])],2,3,0);
    let mut roster = fixture.cache[2].data.clone().unwrap();
    for row in roster["partners"].as_array_mut().unwrap() { row["star"] = json!(1); }
    fixture.cache[2] = packet(&fixture.codec,11000,roster,3);
    fixture.context = fixture.recapture().unwrap();
    let plan = runnable_plan();
    assert!(matches!(Draft::next(&plan,&plan.remaining(),&fixture.context,&fixture.rules,0).unwrap(),
        Next::NoAction(Decision::NoFeasibleTeam)));
}
#[test]
fn more_than_six_busy_orders_are_preserved_before_and_after_another_assignment() {
    let mut rows = (1..=13).map(|id|order(id,10205,2,&[id*3-2,id*3-1,id*3])).collect::<Vec<_>>();
    rows.push(order(100,10205,1,&[]));
    let mut fixture = Fixture::new(rows,2,3,0);
    let draft = fixture.draft(0);
    assert!(draft.selection().unwrap().partner_ids().iter().all(|id|*id > 39));
    let fact = fixture.append_result(&draft);
    assert_eq!(fact.assignment_count(),1);
    assert_eq!(fact.after_state().order_list.len(),14);
    assert_eq!(fact.after_state().order_list.iter().filter(|row|row.status == 2).count(),14);
}
#[test]
fn retained_prefix_changes_after_an_earlier_anchor_are_not_hidden_by_a_later_list() {
    let fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    let mut cache = fixture.cache.clone();
    for packet in cache.iter_mut().skip(3) { packet.sequence += 1; }
    cache.insert(3,packet(&fixture.codec,11000,
        blank(&fixture.codec.schema.recv["11000"]),4));
    let mut context = fixture.context.clone();
    context.activity_packet = cache[4].clone();
    context.orders = OrderList::observe(&fixture.codec,fixture.nonce,&cache[5]).unwrap();
    let mut changed = draft.origin.context.clone();
    changed.activity_packet = context.activity_packet;
    changed.orders = context.orders;
    let plan = runnable_plan();
    let draft = match Draft::next(&plan,&plan.remaining(),&changed,&fixture.rules,0).unwrap() {
        Next::Action(value) => value, _ => panic!("Expected draft"),
    };
    assert!(draft.check_before_wire(&fixture.codec,fixture.nonce,&cache,7,NOW).is_err());
}
#[test]
fn before_wire_mutations_counter_activity_roster_assets_and_schema_drift_refuse() {
    for command in [23801,23802,23803,23804,23806,23805,10302,11000] {
        let mut fixture = Fixture::assignment(0);
        let draft = fixture.draft(0);
        let value = match command {
            23801 => order(999,10205,1,&[]),
            23802 | 23804 => json!({"flag":1,"msg":""}),
            23803 => json!({"flag":1,"msg":"","order_id":100}),
            23806 => json!({"flag":1,"msg":"","order_list":[]}),
            23805 => json!({"flag":1}),
            10302 => assets(&fixture.codec,5000,0,9999),
            _ => blank(&fixture.codec.schema.recv["11000"]),
        };
        fixture.cache.push_back(packet(&fixture.codec,command,value,7));
        assert!(draft.check_before_wire(&fixture.codec,fixture.nonce,&fixture.cache,7,NOW).is_err());
    }
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    fixture.codec.schema.send.get_mut("23802").unwrap().clear();
    assert!(draft.check_before_wire(&fixture.codec,fixture.nonce,&fixture.cache,6,NOW).is_err());
}
#[test]
fn eviction_gaps_repeated_sequence_foreign_actor_and_cross_day_refuse() {
    let fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    let mut evicted = fixture.cache.clone();
    evicted.pop_front();
    assert!(draft.check_before_wire(&fixture.codec,fixture.nonce,&evicted,6,NOW).is_err());
    let mut repeated = fixture.cache.clone();
    repeated[3].sequence = 3;
    assert!(draft.check_before_wire(&fixture.codec,fixture.nonce,&repeated,6,NOW).is_err());
    assert!(draft.check_before_wire(&fixture.codec,SessionNonce::generate(),&fixture.cache,6,NOW).is_err());
    assert!(draft.check_before_wire(&fixture.codec,fixture.nonce,&fixture.cache,6,NOW+86_400).is_err());
}
#[test]
fn assignment_requires_success_ack_and_exact_independent_target_team() {
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    assert_eq!(fact.assignment_count(),1);
    assert!(fact.belongs_to(&draft));
    assert!(!fact.belongs_to(&fixture.draft(0)));
    assert_eq!(fact.proof()["resourceConfirmed"],false);
    assert_eq!(fact.proof()["durableReceiptConfirmed"],false);
    for value in [
        json!({"flag":0,"msg":""}),
        json!({"flag":1,"msg":"","injected":true}),
    ] {
        let mut changed = fixture.cache.clone();
        let mut ack = packet(&fixture.codec,23802,json!({"flag":0,"msg":""}),7);
        if value.get("injected").is_some() { ack.data = Some(value); }
        changed[6] = ack;
        let after = OrderList::observe(&fixture.codec,fixture.nonce,&changed[7]).unwrap();
        assert!(ListTransition::recognize(&draft,&fixture.codec,fixture.nonce,6,&changed[6],
            &after,&changed,NOW,&fixture.rules).is_err());
    }
}
#[test]
fn wrong_assignment_team_bid_status_endtime_or_counters_never_settles() {
    for change in ["team","bid","status","end","counter","disappear"] {
        let mut fixture = Fixture::assignment(0);
        let draft = fixture.draft(0);
        fixture.append_result(&draft);
        let mut value = fixture.cache[7].data.clone().unwrap();
        match change {
            "team" => value["order_list"][0]["assign_ids"] = json!([{"partner_id":90}]),
            "bid" => value["order_list"][0]["order_bid"] = json!(10310),
            "status" => value["order_list"][0]["status"] = json!(1),
            "end" => value["order_list"][0]["end_time"] = json!(NOW),
            "counter" => value["coin_times"] = json!(4),
            _ => value["order_list"] = json!([]),
        }
        fixture.cache[7] = packet(&fixture.codec,23800,value,8);
        assert!(fixture.recognize(&draft).is_err());
    }
}
#[test]
fn missing_ack_tail_extra_action_and_unrelated_order_push_refuse() {
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    fixture.append_result(&draft);
    fixture.cache[6].tail = vec![0].into();
    assert!(fixture.recognize(&draft).is_err());
    fixture.cache[6] = packet(&fixture.codec,23804,json!({"flag":1,"msg":""}),7);
    assert!(fixture.recognize(&draft).is_err());
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    fixture.append_result(&draft);
    fixture.cache[7].sequence = 9;
    fixture.cache.insert(7,packet(&fixture.codec,23801,order(999,10205,1,&[]),8));
    let after = OrderList::observe(&fixture.codec,fixture.nonce,&fixture.cache[8]).unwrap();
    assert!(ListTransition::recognize(&draft,&fixture.codec,fixture.nonce,6,&fixture.cache[6],
        &after,&fixture.cache,NOW,&fixture.rules).is_err());
}
#[test]
fn matching_target_push_is_only_supplementary_to_a_later_full_list() {
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    fixture.append_result(&draft);
    let row = fixture.cache[7].data.as_ref().unwrap()["order_list"][0].clone();
    fixture.cache[7].sequence = 9;
    fixture.cache.insert(7,packet(&fixture.codec,23801,row,8));
    let after = OrderList::observe(&fixture.codec,fixture.nonce,&fixture.cache[8]).unwrap();
    let fact = ListTransition::recognize(&draft,&fixture.codec,fixture.nonce,6,&fixture.cache[6],
        &after,&fixture.cache,NOW,&fixture.rules).unwrap();
    assert_eq!(fact.assignment_count(),1);
    fixture.cache.pop_back();
    assert!(ListTransition::recognize(&draft,&fixture.codec,fixture.nonce,6,&fixture.cache[6],
        &after,&fixture.cache,NOW,&fixture.rules).is_err());
}
#[test]
fn refresh_counters_separate_free_ticket_and_paid_without_debit_claims() {
    for (free,tickets,kind) in [(0,531,ActionKind::FreeRefresh),
        (2,531,ActionKind::TicketRefresh),(2,0,ActionKind::DiamondRefresh30)] {
        let mut fixture = Fixture::refresh(free);
        let draft = fixture.draft(tickets);
        let fact = fixture.append_result(&draft);
        assert_eq!(draft.kind(),kind);
        assert_eq!(fact.assignment_count(),0);
        assert_eq!(fact.proof()["financialDebitConfirmed"],false);
        assert_eq!(fact.proof()["resourceConfirmed"],false);
        if kind == ActionKind::TicketRefresh {
            assert_eq!(fact.after_state().coin_times,4);
            assert_eq!(draft.configured_diamonds(),0);
        }
    }
}
#[test]
fn ticket_counter_unchanged_is_refused_and_ticket_cannot_turn_into_paid() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(531);
    fixture.append_result(&draft);
    let mut value = fixture.cache[7].data.clone().unwrap();
    value["coin_times"] = json!(3);
    fixture.cache[7] = packet(&fixture.codec,23800,value,8);
    assert!(fixture.recognize(&draft).is_err());
    assert_eq!(draft.kind(),ActionKind::TicketRefresh);
    assert_eq!(draft.configured_diamonds(),0);
}
#[test]
fn refresh_preserves_all_underway_and_finished_orders_and_rejects_unknown_bids() {
    for change in ["underway","finished","unknown"] {
        let mut fixture = Fixture::new(vec![order(1,10205,2,&[1,2,3]),
            order(2,10205,3,&[4,5,6]),order(100,10001,1,&[])],2,3,0);
        let draft = fixture.draft(531);
        fixture.append_result(&draft);
        let mut value = fixture.cache[7].data.clone().unwrap();
        match change {
            "underway" => value["order_list"][0]["end_time"] = json!(NOW as u32+4000),
            "finished" => value["order_list"][1]["assign_ids"] = json!([{"partner_id":7}]),
            _ => value["order_list"][2]["order_bid"] = json!(999999),
        }
        fixture.cache[7] = packet(&fixture.codec,23800,value,8);
        assert!(fixture.recognize(&draft).is_err());
    }
}
#[test]
fn known_list_assignment_survives_a_missing_or_wrong_energy_observation() {
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let guard = fixture.guard(&draft);
    let post = fixture.append_assets(5000,0,8001);
    assert!(EnergyObservation::observe(&fact,&guard,&fixture.codec,&fixture.cache,&post).is_err());
    assert_eq!(fact.assignment_count(),1);
    assert_eq!(fact.proof()["resourceConfirmed"],false);
}
#[test]
fn energy_chain_uses_original_wire_assets_and_exact_discounted_native_cost() {
    for (activity,energy) in [(0,8000),(1,8200)] {
        let mut fixture = Fixture::assignment(activity);
        let draft = fixture.draft(0);
        let fact = fixture.append_result(&draft);
        let guard = fixture.guard(&draft);
        let post = fixture.append_assets(5000,0,energy);
        let proof = EnergyObservation::observe(&fact,&guard,&fixture.codec,&fixture.cache,&post).unwrap();
        assert_eq!(proof.amount(),10_000-energy);
        assert!(proof.belongs_to(&fact));
    }
}
#[test]
fn energy_refuses_multiple_debits_offsetting_income_capacity_change_or_later_mutation() {
    for change in ["multiple","offset","capacity","later"] {
        let mut fixture = Fixture::assignment(0);
        let draft = fixture.draft(0);
        let fact = fixture.append_result(&draft);
        let guard = fixture.guard(&draft);
        let post = match change {
            "multiple" => {
                fixture.append_assets(5000,0,9000);
                fixture.append_assets(5000,0,8000)
            }
            "offset" => {
                fixture.append_assets(5000,0,7000);
                fixture.append_assets(5000,0,8000)
            }
            "capacity" => {
                let mut value = assets(&fixture.codec,5000,0,8000);
                value["energy_max"] = json!(40_000);
                let post = packet(&fixture.codec,10302,value,9);
                fixture.cache.push_back(post.clone());
                post
            }
            _ => {
                fixture.cache.push_back(packet(&fixture.codec,23804,json!({"flag":1,"msg":""}),9));
                fixture.append_assets(5000,0,8000)
            }
        };
        assert!(EnergyObservation::observe(&fact,&guard,&fixture.codec,&fixture.cache,&post).is_err());
        assert_eq!(fact.assignment_count(),1);
    }
}
#[test]
fn refresh_energy_is_unchanged_not_an_assignment_cost_or_ticket_proof() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(531);
    let fact = fixture.append_result(&draft);
    let guard = fixture.guard(&draft);
    let post = fixture.append_assets(5000,0,10_000);
    let proof = EnergyObservation::observe(&fact,&guard,&fixture.codec,&fixture.cache,&post).unwrap();
    assert_eq!(proof.amount(),0);
    assert_eq!(draft.evidence()["ticketOwnershipProven"],false);
}
#[test]
fn energy_full_endpoint_before_the_list_cannot_hide_a_second_native_debit() {
    let mut fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let guard = fixture.guard(&draft);
    let mut earlier = packet(&fixture.codec,10302,assets(&fixture.codec,5000,0,8000),8);
    fixture.cache[7].sequence = 10;
    fixture.cache.insert(7,earlier.clone());
    fixture.cache.insert(8,packet(&fixture.codec,10302,assets(&fixture.codec,5000,0,7000),9));
    let after = OrderList::observe(&fixture.codec,fixture.nonce,&fixture.cache[9]).unwrap();
    let list_known = ListTransition::recognize(&draft,&fixture.codec,fixture.nonce,6,
        &fixture.cache[6],&after,&fixture.cache,NOW,&fixture.rules).unwrap();
    assert!(EnergyObservation::observe(&list_known,&guard,&fixture.codec,&fixture.cache,&earlier).is_err());
    assert_eq!(list_known.assignment_count(),1);
    earlier.sequence = 11;
    fixture.cache.push_back(earlier.clone());
    assert!(EnergyObservation::observe(&list_known,&guard,&fixture.codec,&fixture.cache,&earlier).is_err());
    assert_eq!(fact.assignment_count(),1);
}
#[test]
fn energy_rechecks_every_later_complete_list_through_its_final_full_assets() {
    for change in ["target","counter","extra"] {
        let mut fixture = Fixture::assignment(0);
        let draft = fixture.draft(0);
        let fact = fixture.append_result(&draft);
        let guard = fixture.guard(&draft);
        let mut value = json!(fact.after_state());
        match change {
            "target" => value["order_list"][0]["assign_ids"] = json!([{"partner_id":90}]),
            "counter" => value["coin_times"] = json!(4),
            _ => value["order_list"].as_array_mut().unwrap().push(order(200,10205,1,&[])),
        }
        fixture.cache.push_back(packet(&fixture.codec,23800,value,9));
        let post = fixture.append_assets(5000,0,8000);
        assert!(EnergyObservation::observe(&fact,&guard,&fixture.codec,&fixture.cache,&post).is_err());
        assert_eq!(fact.assignment_count(),1);
    }
}
#[test]
fn original_private_guard_nonce_and_draft_lineage_refuse_foreign_equal_bytes() {
    let fixture = Fixture::assignment(0);
    let draft = fixture.draft(0);
    let foreign = fixture.guard_for(SessionNonce::generate());
    assert!(WireBinding::capture(&draft,&foreign).is_err());
    let own = fixture.guard(&draft);
    let equal_numbers = fixture.draft(0);
    let mut second = Fixture::assignment(0);
    let second_draft = second.draft(0);
    let second_transition = second.append_result(&second_draft);
    assert!(own.wire_assets(&second_transition).is_err());
    assert!(!draft.same(&equal_numbers));
    assert!(WireBinding::capture(&draft,own.guard()).is_err());
}
