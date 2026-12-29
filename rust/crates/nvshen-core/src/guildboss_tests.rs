use super::*;
use crate::codec::{self, Field};
fn defaults(fields: &[Field]) -> Value {
    fields
        .iter()
        .map(|f| {
            (
                f.name.clone(),
                match f.kind.as_str() {
                    "array" => json!([]),
                    "string" => json!(""),
                    _ => json!(0),
                },
            )
        })
        .collect()
}
fn p(sequence: u64, command: u16, patch: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let mut value = defaults(fields);
    value
        .as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    let body = codec::encode_fields(fields, &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        tail: Vec::new().into(),
        data: Some(decoded.data),
    }
}
fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}
fn daily(value: u32) -> Value {
    json!({"quest_list":[{"id":90013,"finish":u32::from(value==3),
    "progress":[{"id":1,"finish":u32::from(value==3),"value":value,"target_val":3}]}]})
}
fn observed(base: u64, value: u32, count: u32, bought: u32, gold: u32) -> Before {
    let rows = vec![
        p(base + 1, 1199, json!({"time":1794560400u32})),
        p(base + 2, 10400, daily(value)),
        p(
            base + 3,
            21300,
            json!({"fid":92,"count":count,"buy_count":bought,"info":[{"boss_id":9301,"hp":100}],"combat_info":[{"boss_id":9301,"dps":100}]}),
        ),
        p(base + 4, 20030, json!({"is_in_combat":0})),
        p(
            base + 5,
            10301,
            json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
        ),
        p(base + 6, 10302, json!({"gold":gold,"red_gold":0})),
        p(base + 7, 1199, json!({"time":1794560400u32})),
    ];
    Before::observe(Codec::bundled().unwrap(), &role(), &rows).unwrap()
}
fn hero(id: u32, bid: u32, power: u32) -> Value {
    json!({"partner_id":id,"bid":bid,"power":power,"star":1,"lev":1})
}
fn checked_settle(
    codec: &Codec,
    before: &Before,
    plan: &Plan,
    events: &[Packet],
    after: &Before,
) -> Result<Value> {
    let base = events.last().map(|p| p.sequence).unwrap_or(before.cursor);
    let mut all = events.to_vec();
    all.extend([p(base+1,1199,json!({"time":after.now})),p(base+2,10400,json!({"quest_list":[after.daily.row.clone()]})),
        p(base+3,21300,after.quota.clone()),p(base+4,20030,json!({"is_in_combat":0})),
        p(base+5,10301,json!({"rid":after.role.rid,"srv_id":after.role.server_id,"name":after.role.name,"lev":after.role.level})),
        p(base+6,10302,after.wallet.clone()),p(base+7,1199,json!({"time":after.now}))]);
    let mut after = after.clone();
    after.cursor = base + 7;
    super::settle(codec, before, plan, &all, &after)
}
#[test]
fn original_registered_options_keep_explicit_zero_false_and_ignore_historical_race_fields() {
    let raw = json!({"want":0,"buy_limit":0,"dry_run":false,"times":6,"formation_type":30,"race_sweep":true});
    let copy = raw.clone();
    let o = Options::parse(&raw).unwrap();
    assert_eq!((o.want, o.buy_limit, o.dry), (0, 0, false));
    assert_eq!(raw, copy);
    for raw in [
        json!({"want":true}),
        json!({"want":21}),
        json!({"buy_limit":2}),
        json!({"dry_run":0}),
    ] {
        assert!(Options::parse(&raw).is_err());
    }
    assert_eq!(
        Options::parse(&json!({})).unwrap(),
        Options {
            want: 3,
            buy_limit: 1,
            dry: false
        }
    );
    assert_eq!(
        Options::daily(&json!({"buy_limit":9,"want":true,"dry_run":7})).unwrap(),
        Options {
            want: 3,
            buy_limit: 1,
            dry: false
        }
    );
}
#[test]
fn submitted_empty_daily_is_complete_and_conflicting_or_duplicate_identity_is_rejected() {
    let d = Daily::read(&json!({"quest_list":[{"id":90013,"finish":2,"progress":[]}]})).unwrap();
    assert_eq!(d.value, 3);
    assert!(d.complete);
    for d in [
        json!({"quest_list":[{"id":90013,"finish":0,"progress":[]}]}),
        json!({"quest_list":[{"id":90013,"finish":1,"progress":[{"target_val":3,"value":2}]}]}),
        json!({"quest_list":[{"id":90013,"finish":2,"progress":[]},{"id":90013,"finish":2,"progress":[]}]}),
    ] {
        assert!(Daily::read(&d).is_err());
    }
}
#[test]
fn saved_legacy_wire_formation_keeps_sixth_slot_hallows_and_rejects_invalid_nonempty_squad() {
    let heroes = (1..=6).map(|id| hero(id, id, 100 - id)).collect::<Vec<_>>();
    let saved = json!({"type":4,"formation_type":1,"hallows_id":7,"pos_info":(1..=6).map(|id|json!({"pos":id,"id":id})).collect::<Vec<_>>()});
    let s = squad(&saved, &heroes).unwrap();
    assert_eq!(s.formation_type, 1);
    assert_eq!(s.pos_info.len(), 6);
    assert_eq!(s.hallows_id, 7);
    let mut wrong = saved.clone();
    wrong["pos_info"][5]["pos"] = json!(7);
    assert!(squad(&wrong, &heroes).is_err());
    let mut wrong = saved.clone();
    wrong["type"] = json!(7);
    assert!(squad(&wrong, &heroes).is_err());
    let mut heroes = heroes;
    heroes[5]["bid"] = heroes[0]["bid"].clone();
    assert!(squad(&saved, &heroes).is_err());
}
#[test]
fn empty_squad_selects_six_owned_distinct_bids_with_python_power_star_level_ties() {
    let heroes = vec![
        hero(7, 1, 200),
        hero(1, 1, 100),
        hero(2, 2, 99),
        hero(3, 3, 98),
        hero(4, 4, 97),
        hero(5, 5, 96),
        hero(6, 6, 95),
    ];
    let s = squad(
        &json!({"type":4,"formation_type":0,"hallows_id":9,"pos_info":[]}),
        &heroes,
    )
    .unwrap();
    assert_eq!(s.formation_type, 11);
    assert_eq!(s.hallows_id, 9);
    assert_eq!(
        s.pos_info.iter().map(|p| p.id).collect::<Vec<_>>(),
        [7, 2, 3, 4, 5, 6]
    );
    assert!(squad(
        &json!({"type":4,"formation_type":0,"hallows_id":9,"pos_info":[]}),
        &heroes[..5]
    )
    .is_err());
}
#[test]
fn paid_preflight_allows_only_bounded_countdown_and_other_members_hp_decrease() {
    let mut before = observed(0, 2, 0, 0, 1000);
    before.quota["ref_time"] = json!(100);
    let mut after = before.clone();
    after.quota["ref_time"] = json!(98);
    after.quota["info"][0]["hp"] = json!(90);
    assert!(before
        .paid_compatible(&after, std::time::Duration::from_secs(1), 9301)
        .is_ok());
    for (key, value) in [("ref_time", 101), ("buy_count", 1), ("count", 1)] {
        let mut changed = after.clone();
        changed.quota[key] = json!(value);
        assert!(before
            .paid_compatible(&changed, std::time::Duration::from_secs(1), 9301)
            .is_err());
    }
    let mut changed = after.clone();
    changed.quota["info"][0]["hp"] = json!(101);
    assert!(before
        .paid_compatible(&changed, std::time::Duration::from_secs(1), 9301)
        .is_err());
}
#[test]
fn native_data_body_tail_and_sequence_cannot_be_substituted_for_canonical_fact() {
    let codec = Codec::bundled().unwrap();
    let original = p(1, 21317, json!({"code":1,"do_count":1}));
    let mut changed = original.clone();
    changed.data.as_mut().unwrap()["do_count"] = json!(2);
    assert!(native(codec, &changed).is_err());
    let mut changed = original.clone();
    changed.tail = vec![0].into();
    assert!(native(codec, &changed).is_err());
    assert!(history(codec, &[original.clone(), original], Some(0)).is_err());
}
#[test]
fn inline_purchase_cannot_use_free_authority_or_later_price_tier() {
    let before = observed(0, 2, 0, 0, 1000);
    let free = Plan {
        action: Action::FreeSweep,
        boss: 9301,
        squad: None,
    };
    assert!(free
        .allowed(
            &before,
            &Options::parse(&json!({"buy_limit":0})).unwrap(),
            0
        )
        .is_err());
    let paid = Plan {
        action: Action::PaidSweep,
        boss: 9301,
        squad: None,
    };
    let o = Options::parse(&json!({})).unwrap();
    assert!(paid.allowed(&before, &o, 0).is_ok());
    assert!(paid.allowed(&before, &o, 1).is_err());
    assert!(paid.allowed(&observed(0, 2, 0, 1, 1000), &o, 0).is_err());
}
#[test]
fn ack_one_and_damage_awards_without_independent_daily_and_count_never_settle() {
    let before = observed(0, 0, 2, 0, 1000);
    let plan = Plan {
        action: Action::FreeSweep,
        boss: 9301,
        squad: None,
    };
    let events = vec![p(
        8,
        21317,
        json!({"code":1,"do_count":1,"all_dps":123,"award_list":[{"bid":1,"num":5}]}),
    )];
    assert!(checked_settle(
        Codec::bundled().unwrap(),
        &before,
        &plan,
        &events,
        &observed(8, 0, 1, 0, 1000)
    )
    .is_err());
    assert!(checked_settle(
        Codec::bundled().unwrap(),
        &before,
        &plan,
        &events,
        &observed(8, 1, 2, 0, 1000)
    )
    .is_err());
    let facts = checked_settle(
        Codec::bundled().unwrap(),
        &before,
        &plan,
        &events,
        &observed(8, 1, 1, 0, 1000),
    )
    .unwrap();
    assert_eq!(facts["damageReported"], 123);
    assert_eq!(facts["killConfirmed"], false);
    assert_eq!(facts["separateGuildRewardsClaimed"], false);
}
#[test]
fn paid_confirmation_keeps_original_twenty_diamond_ceiling_and_red_currency_fence() {
    let before = observed(0, 2, 0, 0, 1000);
    let plan = Plan {
        action: Action::PaidSweep,
        boss: 9301,
        squad: None,
    };
    let events = vec![p(8, 21317, json!({"code":1,"do_count":1}))];
    for spent in [0, 20] {
        let after = observed(8, 3, 0, 1, 1000 - spent);
        let f = checked_settle(Codec::bundled().unwrap(), &before, &plan, &events, &after).unwrap();
        assert_eq!(f["goldSpent"], spent);
    }
    assert!(checked_settle(
        Codec::bundled().unwrap(),
        &before,
        &plan,
        &events,
        &observed(8, 3, 0, 1, 979)
    )
    .is_err());
    let mut after = observed(8, 3, 0, 1, 980);
    after.wallet["red_gold"] = json!(1);
    assert!(checked_settle(Codec::bundled().unwrap(), &before, &plan, &events, &after).is_err());
}
#[test]
fn current_type9_battle_requires_initialized_matching_ready_ack_and_result() {
    let before = observed(0, 0, 2, 0, 1000);
    let plan = Plan {
        action: Action::Fight,
        boss: 9301,
        squad: Some(Squad {
            formation_type: 1,
            hallows_id: 7,
            pos_info: vec![Position { pos: 6, id: 6 }],
        }),
    };
    let codec = Codec::bundled().unwrap();
    let after = observed(12, 1, 1, 0, 1000);
    let events = vec![
        p(8, 21308, json!({"code":1})),
        p(9, 20027, json!({"combat_type":9})),
        p(10, 20001, json!({"code":1})),
        p(11, 20006, json!({"combat_type":9,"result":0})),
    ];
    assert!(checked_settle(codec, &before, &plan, &events, &after).is_ok());
    let mut wrong = events.clone();
    wrong[2] = p(10, 20028, json!({"code":1}));
    assert!(checked_settle(codec, &before, &plan, &wrong, &after).is_err());
    let mut wrong = events;
    wrong[3] = p(11, 20006, json!({"combat_type":2,"result":1}));
    assert!(checked_settle(codec, &before, &plan, &wrong, &after).is_err());
}

#[test]
fn free_action_rejects_native_diamond_dip_and_restore_even_when_final_wallet_matches() {
    let before = observed(0, 0, 2, 0, 1000);
    let plan = Plan {
        action: Action::FreeSweep,
        boss: 9301,
        squad: None,
    };
    let events = vec![
        p(8, 21317, json!({"code":1,"do_count":1})),
        p(9, 10305, json!({"assets":[{"label":3,"val":980}]})),
        p(10, 10305, json!({"assets":[{"label":3,"val":1000}]})),
    ];
    assert!(checked_settle(
        Codec::bundled().unwrap(),
        &before,
        &plan,
        &events,
        &observed(10, 1, 1, 0, 1000)
    )
    .is_err());
}

#[test]
fn paid_trace_rejects_larger_debit_hidden_by_reward_before_final_net_balance() {
    let before = observed(0, 2, 0, 0, 1000);
    let plan = Plan {
        action: Action::PaidSweep,
        boss: 9301,
        squad: None,
    };
    let events = vec![
        p(8, 21317, json!({"code":1,"do_count":1})),
        p(9, 10305, json!({"assets":[{"label":3,"val":970}]})),
        p(10, 10305, json!({"assets":[{"label":3,"val":990}]})),
    ];
    assert!(checked_settle(
        Codec::bundled().unwrap(),
        &before,
        &plan,
        &events,
        &observed(10, 3, 0, 1, 990)
    )
    .is_err());
}
