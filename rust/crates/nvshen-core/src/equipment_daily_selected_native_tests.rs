use super::*;

const NOW: i64 = 1_793_621_877;

pub(super) fn frame(sequence: u64, command: u16, data: Value) -> Frame {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body =
        crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &data, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Frame::capture(
        &codec,
        &Packet {
            sequence,
            command,
            body: body.into(),
            data: Some(decoded.data),
            tail: decoded.tail.into(),
        },
    )
    .unwrap()
}

pub(super) fn daily(value: u32) -> Value {
    json!({"quest_list":[{
        "id":QUEST,"finish":u8::from(value == 1),"accept_time":NOW,
        "progress":[{"id":-7,"finish":u8::from(value == 1),
            "target":0,"target_val":1,"value":value,"ext_data":[]}]
    }]})
}

pub(super) fn quote(root_index: usize) -> StoredQuote {
    let options = json!({"dry_run":false});
    let mut frames = vec![
        frame(2, 10400, daily(0)),
        frame(
            3,
            10302,
            json!({"lev":80,"coin":50000,"gold":100,"red_gold":7}),
        ),
        frame(4, 1199, json!({"time":NOW})),
    ];
    let mut reads = vec![
        ReadStamp {
            command: 10400,
            expected: 10400,
            issued_after: 1,
            reply: 2,
            root: None,
        },
        ReadStamp {
            command: 10300,
            expected: 10302,
            issued_after: 2,
            reply: 3,
            root: None,
        },
        ReadStamp {
            command: 1199,
            expected: 1199,
            issued_after: 3,
            reply: 4,
            root: None,
        },
    ];
    for (index, root) in ROOTS.iter().enumerate().take(root_index + 1) {
        let sequence = 5 + index as u64;
        frames.push(frame(
            sequence,
            11079,
            json!({
                "type":if index == root_index {0}else{1},"coin":10560,
                "list":[{"bid":root,"num":10}]
            }),
        ));
        reads.push(ReadStamp {
            command: 11079,
            expected: 11079,
            issued_after: sequence - 1,
            reply: sequence,
            root: Some(*root),
        });
    }
    StoredQuote {
        role: Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        },
        day: crate::spending::server_day(NOW).unwrap(),
        started: NOW,
        time: NOW,
        revision: Options::parse(Some(&options)).unwrap().revision().into(),
        settings: Some("b".repeat(64)),
        source: Some("a".repeat(64)),
        options: Some(options),complete_daily_v8:None,
        root: ROOTS[root_index],
        start_cursor: 1,
        before_cursor: 4 + root_index as u64 + 1,inventory_v8:None,
        role_frame: frame(
            1,
            10301,
            json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
        ),
        frames,
        reads,
    }
}

pub(super) fn terminal(quote: &StoredQuote, before_ack: Vec<(u16, Value)>) -> StoredTerminal {
    let mut rows = before_ack;
    rows.extend([
        (11080, json!({"result":1,"msg":""})),
        (10400, daily(1)),
        (
            10302,
            json!({"lev":80,"coin":48944,"gold":100,"red_gold":7}),
        ),
        (1199, json!({"time":NOW})),
    ]);
    let events: Vec<_> = rows
        .into_iter()
        .enumerate()
        .map(|(index, (command, data))| {
            frame(quote.before_cursor + index as u64 + 1, command, data)
        })
        .collect();
    let ack = events
        .iter()
        .find(|event| event.command == 11080)
        .unwrap()
        .clone();
    let reads = [(10400, 10400), (10300, 10302), (1199, 1199)]
        .into_iter()
        .enumerate()
        .map(|(index, (command, expected))| ReadStamp {
            command,
            expected,
            issued_after: ack.sequence + index as u64,
            reply: ack.sequence + index as u64 + 1,
            root: None,
        })
        .collect();
    StoredTerminal {
        wire_cursor: quote.before_cursor,inventory_v8:None,
        after_cursor: events.last().unwrap().sequence,
        ack,
        events,
        reads,
    }
}

fn positive(quote: &StoredQuote) -> StoredTerminal {
    terminal(
        quote,
        vec![(10305, json!({"assets":[{"label":1,"val":48944}]}))],
    )
}

fn replace(terminal: &mut StoredTerminal, command: u16, change: impl FnOnce(&mut Value)) {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let target = terminal
        .events
        .iter_mut()
        .find(|event| event.command == command)
        .unwrap();
    let mut data = target.data(&codec).unwrap();
    change(&mut data);
    *target = frame(target.sequence, command, data);
    if command == 11080 {
        terminal.ack = target.clone();
    }
}

#[test]
fn selected_daily_native_exact_cost_objective_and_ack_confirm_without_a_bag() {
    let quote = quote(0);
    assert!(quote
        .frames
        .iter()
        .all(|value| ![10501, 10505].contains(&value.command)));
    let evidence = positive(&quote).validate(&quote).unwrap();
    assert_eq!(evidence["confirmedCompositions"], 1);
    assert_eq!(evidence["confirmedItems"], 0);
    assert_eq!(evidence["confirmedCoinDebit"], 1056);
    assert_eq!(evidence["allocationPolicy"], "server-selected");
    assert_eq!(evidence["materialInstanceAllocationConfirmed"], false);
    assert_eq!(evidence["outputItemIncrementConfirmed"], false);
    assert_eq!(evidence["anotherAttemptAuthorized"], false);
}

#[test]
fn selected_daily_native_optional_hidden_or_first_seen_items_never_become_plus_one_proof() {
    let quote = quote(0);
    for command in [10510, 10512] {
        let terminal = terminal(
            &quote,
            vec![
                (
                    command,
                    json!({"item_list":[{"id":999,"base_id":40102,"quantity":47}]}),
                ),
                (10305, json!({"assets":[{"label":1,"val":48944}]})),
            ],
        );
        let evidence = terminal.validate(&quote).unwrap();
        assert_eq!(evidence["confirmedItems"], 0);
        assert_eq!(evidence["confirmedCompositions"], 1);
        assert_eq!(evidence["inventoryCompleteness"], "QuietWindowOnly");
    }
}

#[test]
fn selected_daily_native_ordered_prefix_retains_earlier_nonready_and_batch_price() {
    for root in 0..4 {
        let quote = quote(root);
        assert_eq!(
            quote
                .reads
                .iter()
                .filter_map(|value| value.root)
                .collect::<Vec<_>>(),
            ROOTS[..=root]
        );
        assert_eq!(
            positive(&quote).validate(&quote).unwrap()["root"],
            ROOTS[root]
        );
    }
    let mut skipped = quote(2);
    skipped.reads[3].root = Some(ROOTS[1]);
    assert!(positive(&skipped).validate(&skipped).is_err());
}

#[test]
fn selected_daily_native_original_default_zero_single_and_daily_only_boundaries() {
    assert!(Options::parse(None).unwrap().dry_run());
    assert!(Options::parse(Some(&json!({}))).unwrap().dry_run());
    for value in [
        json!({"num":0}),
        json!({"times":0}),
        json!({"num":0,"base_id":99999}),
    ] {
        assert!(Options::parse(Some(&value)).unwrap().disabled());
    }
    for value in [
        json!({"daily_only":false}),
        json!({"daily_only":0}),
        json!({"daily_only":"true"}),
        json!({"one_key":true}),
        json!({"num":2}),
        json!({"times":2}),
        json!({"base_id":40103}),
    ] {
        assert!(Options::parse(Some(&value)).is_err(), "{value}");
    }
    assert_eq!(
        Options::parse(Some(&json!({"base_id":40302,"daily_only":true})))
            .unwrap()
            .roots(),
        &[40302]
    );
}

#[test]
fn selected_daily_native_exact1056_boundary_and1055_refusal() {
    for (before, after, accepted) in [(1056, 0, true), (1055, 0, false), (1057, 1, true)] {
        let mut quote = quote(0);
        quote.frames[1] = frame(
            3,
            10302,
            json!({"lev":80,"coin":before,"gold":100,"red_gold":7}),
        );
        let mut terminal = terminal(
            &quote,
            vec![(10305, json!({"assets":[{"label":1,"val":after}]}))],
        );
        replace(&mut terminal, 10302, |value| value["coin"] = json!(after));
        assert_eq!(terminal.validate(&quote).is_ok(), accepted);
    }
}

#[test]
fn selected_daily_native_ack_only_coin_only_objective_only_and_negative_ack_refuse() {
    let quote = quote(0);
    for mode in ["daily", "coin", "ack0", "ack2", "ack-missing"] {
        let mut terminal = positive(&quote);
        match mode {
            "daily" => replace(&mut terminal, 10400, |value| *value = daily(0)),
            "coin" => replace(&mut terminal, 10302, |value| value["coin"] = json!(50000)),
            "ack0" => replace(&mut terminal, 11080, |value| value["result"] = json!(0)),
            "ack2" => replace(&mut terminal, 11080, |value| value["result"] = json!(2)),
            _ => {
                terminal.events.retain(|event| event.command != 11080);
            }
        }
        assert!(terminal.validate(&quote).is_err(), "{mode}");
    }
}

#[test]
fn selected_daily_native_objective_metadata_submission_and_value_drift_refuse() {
    let quote = quote(0);
    for field in [
        "accept_time",
        "id",
        "target",
        "target_val",
        "ext_data",
        "finish2",
        "value2",
        "missing",
    ] {
        let mut terminal = positive(&quote);
        replace(&mut terminal, 10400, |value| {
            let row = &mut value["quest_list"][0];
            match field {
                "accept_time" => row["accept_time"] = json!(NOW + 1),
                "id" => row["progress"][0]["id"] = json!(8),
                "target" => row["progress"][0]["target"] = json!(1),
                "target_val" => row["progress"][0]["target_val"] = json!(2),
                "ext_data" => row["progress"][0]["ext_data"] = json!([{"key":1,"value":1}]),
                "finish2" => row["finish"] = json!(2),
                "value2" => row["progress"][0]["value"] = json!(2),
                _ => row["progress"] = json!([]),
            }
        });
        assert!(terminal.validate(&quote).is_err(), "{field}");
    }
}

#[test]
fn selected_daily_native_net1056_is_not_gross_cost_and_diamonds_cannot_change_restore() {
    let quote = quote(0);
    for updates in [
        vec![
            (10305, json!({"assets":[{"label":1,"val":48000}]})),
            (10305, json!({"assets":[{"label":1,"val":48944}]})),
        ],
        vec![
            (10305, json!({"assets":[{"label":3,"val":99}]})),
            (
                10305,
                json!({"assets":[{"label":3,"val":100},{"label":1,"val":48944}]}),
            ),
        ],
        vec![
            (10305, json!({"assets":[{"label":4,"val":8}]})),
            (
                10305,
                json!({"assets":[{"label":4,"val":7},{"label":1,"val":48944}]}),
            ),
        ],
    ] {
        assert!(terminal(&quote, updates).validate(&quote).is_err());
    }
}

#[test]
fn selected_daily_native_unsolicited_progress_never_substitutes_owned_post10400() {
    let quote = quote(0);
    let mut terminal = positive(&quote);
    replace(&mut terminal, 10400, |value| *value = daily(0));
    let position = terminal
        .events
        .iter()
        .position(|event| event.command == 10400)
        .unwrap();
    terminal.events[position] = frame(terminal.events[position].sequence, 10409, daily(1));
    assert!(terminal.validate(&quote).is_err());
}

#[test]
fn selected_daily_native_stale_tickets_duplicate_ack_raw_tail_and_history_gaps_refuse() {
    let quote = quote(0);
    for mode in ["ticket", "duplicate", "tail", "gap", "overflow", "wire"] {
        let mut terminal = positive(&quote);
        match mode {
            "ticket" => terminal.reads[0].issued_after = 0,
            "duplicate" => {
                terminal.events[0] = frame(
                    terminal.events[0].sequence,
                    11080,
                    json!({"result":1,"msg":""}),
                )
            }
            "tail" => {
                terminal.ack.body.push(7);
                terminal.events[1] = terminal.ack.clone();
            }
            "gap" => {
                terminal.events.remove(0);
            }
            "overflow" => terminal
                .events
                .extend((0..129).map(|index| frame(100 + index, 12741, json!({"msg":""})))),
            _ => terminal.wire_cursor = terminal.ack.sequence,
        }
        assert!(terminal.validate(&quote).is_err(), "{mode}");
    }
}

#[test]
fn selected_daily_native_role_level_day_native_clock_rollback_and_rejected_clock_refuse() {
    let quote = quote(0);
    for mode in ["role", "level", "day", "clock", "rejected"] {
        let mut candidate = quote.clone();
        let mut terminal = positive(&candidate);
        match mode {
            "role" => candidate.role.rid += 1,
            "level" => {
                candidate.role_frame = frame(
                    1,
                    10301,
                    json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":29}),
                )
            }
            "day" => candidate.day += 1,
            "clock" => replace(&mut terminal, 1199, |value| value["time"] = json!(NOW - 1)),
            _ => {
                terminal.events[0] = frame(
                    terminal.events[0].sequence,
                    10102,
                    json!({"code":0,"timestamp":NOW+1}),
                )
            }
        }
        assert!(terminal.validate(&candidate).is_err(), "{mode}");
    }
}

#[test]
fn selected_daily_native_persisted_unknown_fields_or_changed_raw_frames_do_not_validate() {
    let quote = quote(0);
    let mut stored = serde_json::to_value(positive(&quote)).unwrap();
    stored["callerConfirmed"] = json!(true);
    assert!(serde_json::from_value::<StoredTerminal>(stored).is_err());
    let mut stored = positive(&quote);
    stored.ack.body[0] ^= 1;
    assert!(stored.validate(&quote).is_err());
    let encoded = serde_json::to_vec(&quote).unwrap();
    let decoded: StoredQuote = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded.hash().unwrap(), quote.hash().unwrap());
    assert!(positive(&decoded).validate(&decoded).is_ok());
}

#[test]
fn selected_daily_native_missing_duplicate_or_unknown_before_objective_and_partial_baseline_refuse()
{
    for mode in [
        "missing",
        "duplicate",
        "expired",
        "value",
        "metadata",
        "baseline",
    ] {
        let mut quote = quote(0);
        let mut value = daily(0);
        match mode {
            "missing" => value["quest_list"] = json!([]),
            "duplicate" => {
                let row = value["quest_list"][0].clone();
                value["quest_list"].as_array_mut().unwrap().push(row);
            }
            "expired" => value["quest_list"][0]["finish"] = json!(3),
            "value" => value["quest_list"][0]["progress"][0]["value"] = json!(2),
            "metadata" => value["quest_list"][0]["progress"][0]["target"] = json!(99),
            _ => {}
        }
        quote.frames[0] = frame(2, 10400, value);
        if mode == "baseline" {
            quote.frames[1] = frame(3, 10305, json!({"assets":[{"label":1,"val":50000}]}));
        }
        assert!(positive(&quote).validate(&quote).is_err(), "{mode}");
    }
}
