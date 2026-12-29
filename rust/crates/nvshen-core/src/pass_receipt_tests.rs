use super::*;
use crate::{
    assets::SessionNonce,
    battlepass::{Options, State},
    codec::Codec,
    inventory::battlepass::{BagPageInput, PacketBatch, ResourceInput, ResourceSnapshot},
    pass_receipt_model::{
        Frame, Identity, Intent, NativeCloseEvidence, NativeMoment, Recipe, StateFact, CONTRACT,
        RULES_SHA256,
    },
};
use std::collections::BTreeMap;

const NOW: i64 = 1794050000;
fn identity() -> String {
    crate::spending::identity("pass-fixture-account", "gjx", 7, "ns_300").unwrap()
}
fn scope(now: i64) -> Value {
    json!({
        "kind":"native-send-scope","rid":7,"server":"ns_300","name":"pass-fixture",
        "serviceDay":crate::spending::server_day(now).unwrap(),"sessionPinned":true,
        "roleSequence":2,"clockSequence":3,"roleBodySha256":"a".repeat(64),
        "startedServerTime":NOW,"serverTime":now,
    })
}
fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
    let body =
        crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}
fn fact(sequence: u64, query: u16, state: &Value, ms: u64) -> StateFact {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    StateFact {
        frame: Frame::capture(&codec, &packet(&codec, sequence, query, state.clone())).unwrap(),
        at_ms: ms,
        now: NOW + (ms / 1000) as i64,
        actor_cursor: sequence,
    }
}
fn assets_map() -> BTreeMap<u32, String> {
    serde_json::from_str(include_str!("../../../data/asset-labels.json")).unwrap()
}
fn resources(
    nonce: SessionNonce,
    start: u64,
    asset_cursor: u64,
    total: u64,
    items: &BTreeMap<u32, u64>,
) -> crate::inventory::battlepass::receipt_record::ResourceRecord {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let fields = assets_map();
    let mut assets =
        json!({"lev":100,"gold":total.saturating_sub(1000),"red_gold":total.min(1000)});
    let mut bags = Vec::new();
    for (&bid, &amount) in items {
        if bid == 3 {
            continue;
        }
        if let Some(field) = fields.get(&bid) {
            assets[field] = json!(amount);
        } else {
            bags.push(json!({"id":bags.len()+1,"base_id":bid,"quantity":amount}));
        }
    }
    let pages:Vec<Vec<Packet>>=(0..4).map(|index|vec![packet(
        &codec,start+index+1,10500+index as u16,
        json!({"volume":9999,"open_times":0,"item_list":if index==0{bags.clone()}else{vec![]}}),
    )]).collect();
    let inputs: Vec<_> = pages
        .iter()
        .enumerate()
        .map(|(index, packets)| BagPageInput {
            command: 10500 + index as u16,
            batch: PacketBatch {
                first_sequence: packets[0].sequence,
                last_sequence: packets[0].sequence,
                expected_packets: 1,
                buffered_bytes: 0,
                packets,
            },
        })
        .collect();
    let full = packet(&codec, asset_cursor, 10302, assets);
    let holiday = vec![packet(&codec, 1, 10350, json!({"holiday_assets":[]}))];
    let snapshot = ResourceSnapshot::parse(
        &codec,
        ResourceInput {
            session_nonce: nonce,
            resource_cursor: (start + 4).max(asset_cursor),
            inventory_epoch_before: 0,
            inventory_epoch_after: 0,
            pages: &inputs,
            assets: &full,
            holiday_history: PacketBatch {
                first_sequence: 1,
                last_sequence: 1,
                expected_packets: 1,
                buffered_bytes: 0,
                packets: &holiday,
            },
        },
    )
    .unwrap();
    crate::inventory::battlepass::receipt_record::ResourceRecord::capture(&snapshot)
}
fn managed_state(query: u16, unlocked: bool, senior: bool) -> Value {
    let mut value = json!({
        "end_time":100,"activity":if query==29331{120}else{80},
        "junior_status":u8::from(unlocked),"senior_status":u8::from(senior),"reward_list":[],
    });
    if query == 29331 {
        value["group_id"] = json!(44);
    }
    value
}
fn target(query: u16, unlocked: bool, senior: bool) -> (StoredTarget, SessionNonce) {
    let nonce = SessionNonce::generate();
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let (rules, _) = data::rules().unwrap();
    let raw = match query {
        29331 | 29620 => managed_state(query, unlocked, senior),
        24952 => json!({
            "period":1,"cur_day":1,"end_time":NOW+100,"lev":1,
            "rmb_status":0,"win_count":0,"list":[],
        }),
        25219 => json!({"recruit_list":[{
            "group_id":1,"free_times":0,"reset_time":0,"baodi_count":0,"lucky_holy_eqm":[],
            "all_award_count":40,"do_awards":[],"day_count":0,"is_open":1,
        }]}),
        _ => panic!("unsupported fixture"),
    };
    let state = State::parse(query, raw, &rules).unwrap();
    let options = Options::parse(Some(&json!({
        "claim":true,"meme_only":false,"unlock_profitable":!unlocked,
        "allow_meme_resources":!unlocked,"max_unlock_cost":200,
        "dry_run":false,"max_claim":50,
    })))
    .unwrap();
    let intent = if matches!(query, 29331 | 29620) && !unlocked {
        Intent::Unlock
    } else {
        Intent::Claim(Identity::from_target(
            &state.ready(&rules, NOW as u64).unwrap()[0],
        ))
    };
    let recipe = Recipe::derive(&state, &intent, &options, 50, NOW as u64).unwrap();
    let baseline: BTreeMap<_, _> = recipe
        .items
        .keys()
        .filter(|bid| **bid != 3)
        .map(|bid| (*bid, 10))
        .collect();
    let before = resources(nonce, 20, 19, 5000, &baseline);
    let mut initial = fact(10, query, state.value(), 0);
    initial.actor_cursor = 24;
    let options = data::option_value(&options);
    let settings = json!({
        "revision":"b".repeat(64),"sourceHashes":{
            "task_params.json":"c".repeat(64),"unattended_settings.json":"d".repeat(64),
        },"row":options,"options":options,
    });
    let original = json!({"settings":settings,"legacy":{
        "kind":"legacy-battlepass-file-fence","mode":"execute","entry":"battlepass",
        "role":{"rid":7,"server":"ns_300"},
        "receiptKey":crate::legacy_admission::battlepass::receipt_key(7,"ns_300").unwrap(),
        "caretakerSha256":null,"receiptSha256":null,"pending":null,"journals":[],
        "nativeAuthority":false,
    }});
    let stored = StoredTarget {
        contract: CONTRACT.into(),
        rules_sha256: RULES_SHA256.into(),
        identity: identity(),
        run_id: uuid::Uuid::new_v4().simple().to_string(),
        rid: 7,
        server: "ns_300".into(),
        name: "pass-fixture".into(),
        day: crate::spending::server_day(NOW).unwrap(),
        query,
        options,
        remaining: 50,
        intent,
        recipe: recipe.clone(),
        initial,
        before,
        origin: json!({"original":original,"scope":scope(NOW)}),
        policy: (recipe.cost > 0)
            .then(|| serde_json::to_value(crate::spending::Policy::default()).unwrap()),
        deadline: match query {
            24952 | 29331 | 29620 => Some((NOW + 100) as u64),
            _ => None,
        },
    };
    stored.validate().unwrap();
    stored.before.validate(&codec).unwrap();
    (stored, nonce)
}
fn progress(target: &StoredTarget, nonce: SessionNonce) -> Progress {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let (rules, _) = data::rules().unwrap();
    let mut output = Progress::reserved(target);
    let mut current =
        State::parse(target.query, target.initial.frame.data.clone(), &rules).unwrap();
    for index in 0..target.recipe.actions.len() {
        let offset = index as u64 * 200;
        if index > 0 {
            let mut raw = current.value().clone();
            if matches!(target.query, 29331 | 29620) {
                raw["end_time"] = json!(raw["end_time"].as_u64().unwrap() - 4);
            }
            current = State::parse(target.query, raw, &rules).unwrap();
            output.steps.push(Step {
                before: fact(
                    offset + 10,
                    target.query,
                    current.value(),
                    index as u64 * 5000,
                ),
                wire: None,
                ack: None,
                after: None,
                debit: None,
            });
        }
        let step = &mut output.steps[index];
        let wire = Wire {
            cursor: offset + 100,
            now: step.before.now,
            scope: scope(step.before.now),
        };
        let action = target.target_for(&step.before, index).unwrap();
        let ack = Frame::capture(
            &codec,
            &packet(
                &codec,
                offset + 101,
                action.command(),
                json!({"flag":1,"msg":"fixture"}),
            ),
        )
        .unwrap();
        current = current.expected_after(&action, &rules).unwrap();
        let mut raw = current.value().clone();
        if matches!(target.query, 29331 | 29620) {
            raw["end_time"] = json!(raw["end_time"].as_u64().unwrap() - 1);
        }
        current = State::parse(target.query, raw, &rules).unwrap();
        let after = fact(
            offset + 102,
            target.query,
            current.value(),
            index as u64 * 5000 + 1000,
        );
        step.wire = Some(wire);
        step.ack = Some(ack);
        step.after = Some(after);
        if index == 0 && target.recipe.cost > 0 {
            let baseline: BTreeMap<_, _> = target
                .recipe
                .items
                .keys()
                .filter(|bid| **bid != 3)
                .map(|bid| (*bid, 10))
                .collect();
            step.debit = Some(resources(
                nonce,
                offset + 110,
                offset + 109,
                5000 - u64::from(target.recipe.cost),
                &baseline,
            ));
        }
    }
    output.validate(target).unwrap();
    output
}
fn completed(target: &StoredTarget, nonce: SessionNonce) -> Progress {
    let mut result = progress(target, nonce);
    if matches!(target.query, 24952 | 25219) {
        result.terminal = Some(Terminal::NativeStateOnly {
            state_sequence: result
                .steps
                .last()
                .unwrap()
                .after
                .as_ref()
                .unwrap()
                .frame
                .sequence,
        });
    } else {
        let last = result.steps.last().unwrap();
        let mut raw = last.after.as_ref().unwrap().frame.data.clone();
        raw["end_time"] = json!(raw["end_time"].as_u64().unwrap() - 5);
        let sequence = last.wire.as_ref().unwrap().cursor + 50;
        let final_state = fact(
            sequence,
            target.query,
            &raw,
            last.after.as_ref().unwrap().at_ms + 5000,
        );
        let items = target
            .recipe
            .items
            .iter()
            .filter(|(bid, _)| **bid != 3)
            .map(|(&bid, &amount)| (bid, 10 + amount))
            .collect();
        let total = 5000 - u64::from(target.recipe.cost)
            + target.recipe.items.get(&3).copied().unwrap_or(0);
        let assets = if target.recipe.items.get(&3).copied().unwrap_or(0) > 0 {
            sequence + 9
        } else {
            result
                .debit()
                .map(|resource| resource.assets_cursor)
                .unwrap_or(19)
        };
        let resources = resources(nonce, sequence + 10, assets, total, &items);
        let published = NativeMoment {
            now: final_state.now,
            at_ms: final_state.at_ms,
            scope: scope(final_state.now),
        };
        result.terminal = Some(Terminal::ManagedDelivery {
            resources: Box::new(resources),
            final_state,
            published,
        });
    }
    result.awaiting_native_close = true;
    let (state_sequence, at_ms, now) = match result.terminal.as_ref().unwrap() {
        Terminal::ManagedDelivery {
            final_state,
            published,
            ..
        } => (final_state.frame.sequence, published.at_ms, published.now),
        Terminal::NativeStateOnly { state_sequence } => {
            let state = result.steps.last().unwrap().after.as_ref().unwrap();
            (*state_sequence, state.at_ms, state.now)
        }
        _ => unreachable!(),
    };
    let receipt = uuid::Uuid::new_v4().simple().to_string();
    result.native_close = Some(NativeCloseEvidence {
        receipt,
        progress_sha256: data::hash(encode(&result).unwrap().as_bytes()),
        state_sequence,
        moment: NativeMoment {
            now,
            at_ms,
            scope: scope(now),
        },
    });
    result.awaiting_native_close = false;
    result.validate(target).unwrap();
    result
}
fn journal(folder: &tempfile::TempDir) -> Journal {
    Journal::new(&folder.path().join("diamond_spending.sqlite3"), &identity()).unwrap()
}
fn gate(journal: &Journal, target: &StoredTarget) -> crate::spending::Gate {
    crate::spending::Gate::new(
        &journal.path,
        "pass-fixture-account",
        "gjx",
        7,
        "ns_300",
        serde_json::from_value(target.policy.clone().unwrap()).unwrap(),
    )
    .unwrap()
}
fn insert(journal: &Journal, target: &StoredTarget, progress: &Progress) -> String {
    let id = progress
        .native_close
        .as_ref()
        .map(|close| close.receipt.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    journal
        .database(|db| {
            if target.recipe.cost > 0 {
                let gate = gate(journal, target);
                gate.reserve_pass_in(db, &journal.path, &id, target)
                    .unwrap();
                if progress.debit().is_some() {
                    let mut pending = progress.clone();
                    pending.terminal = None;
                    pending.awaiting_native_close = false;
                    pending.native_close = None;
                    gate.confirm_pass_debit_in(db, &journal.path, &id, target, &pending)
                        .unwrap();
                }
                if progress.state() == "confirmed" {
                    gate.record_pass_refund_in(db, &journal.path, &id, target, progress)
                        .unwrap();
                }
            }
            create(db)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO battlepass_runs VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![
                    id,
                    target.identity,
                    role_key(target)?,
                    target.run_id,
                    target.day,
                    target.query,
                    target.canonical().unwrap(),
                    encode(target)?,
                    progress.state(),
                    progress.confirmed_claims(target),
                    encode(progress)?,
                    now,
                    now
                ],
            )
            .map_err(|_| Error::Storage)?;
            rows(db, &target.identity, Some(&role_key(target)?))?;
            Ok(())
        })
        .unwrap();
    id
}
fn read(journal: &Journal) -> Vec<Row> {
    let db = Connection::open_with_flags(&journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    rows(&db, &journal.identity, None).unwrap()
}

#[test]
fn all_four_families_own_real_zero_cost_actions_without_gate_zero_debits() {
    for query in [24952, 29331, 29620, 25219] {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let (target, nonce) = target(query, true, false);
        let state = completed(&target, nonce);
        insert(&journal, &target, &state);
        let db = Connection::open(&journal.path).unwrap();
        assert!(!Journal::exists(&db, "entries").unwrap());
        assert_eq!(
            read(&journal)[0].progress.confirmed_claims(&target),
            target.recipe.claims()
        );
    }
}
#[test]
fn one_native_combined_tier_counts_once_and_preserves_both_missing_tracks() {
    let (target, nonce) = target(29620, true, true);
    assert_eq!(target.recipe.tracks.len(), 1);
    assert!(target.recipe.tracks[0].junior && target.recipe.tracks[0].senior);
    let state = completed(&target, nonce);
    assert_eq!(state.confirmed_claims(&target), 1);
    assert_eq!(state.income(&target), 0);
}
#[test]
fn state_confirmed_claims_survive_later_resource_failure_and_restart() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29620, true, false);
    let state = progress(&target, nonce);
    insert(&journal, &target, &state);
    let reopened = read(&journal);
    assert_eq!(reopened[0].progress.state(), "state_confirmed");
    assert_eq!(reopened[0].progress.confirmed_claims(&target), 1);
    let mut failed = completed(&target, nonce);
    if let Some(Terminal::ManagedDelivery { resources, .. }) = &mut failed.terminal {
        **resources = target.before.clone();
    }
    assert!(failed.validate(&target).is_err());
    assert_eq!(read(&journal)[0].progress_raw, reopened[0].progress_raw);
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
}
#[test]
fn activation_reserves_configured_price_and_combined_gold_red_balance_atomically() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, _) = target(29620, false, false);
    let id = insert(&journal, &target, &Progress::reserved(&target));
    let db = Connection::open(&journal.path).unwrap();
    let row: (String, i64, Option<i64>, i64) = db
        .query_row(
            "SELECT category,reserved,spent,income FROM entries WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(row, ("pass".into(), 150, None, 0));
    assert_eq!(target.before.assets.total_diamonds().unwrap(), 5000);
}
#[test]
fn failed_action_insert_rolls_back_its_gate_reservation_in_the_same_transaction() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    journal
        .database(|db| {
            create(db)?;
            db.execute_batch(
                "CREATE TRIGGER fail_pass_insert BEFORE INSERT ON battlepass_runs
            BEGIN SELECT RAISE(ABORT,'fixture reserve failure'); END;",
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    let (target, _) = target(29620, false, false);
    let gate = gate(&journal, &target);
    let result = journal.database(|db| {
        gate.reserve_pass_in(db, &journal.path, "fixture", &target)
            .map_err(|_| Error::Changed)?;
        db.execute("INSERT INTO battlepass_runs(id) VALUES ('fixture')", [])
            .map_err(|_| Error::Storage)?;
        Ok(())
    });
    assert_eq!(result, Err(Error::Storage));
    let db = Connection::open(&journal.path).unwrap();
    let exists = Journal::exists(&db, "entries").unwrap();
    if exists {
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, u32>(0))
                .unwrap(),
            0
        );
    }
    assert_eq!(db.query_row("SELECT COUNT(*) FROM battlepass_runs", [], |r| r.get::<_, u32>(0)).unwrap(), 0);
    // The injected trigger remains an invalid production schema after rollback.
    assert!(matches!(rows(&db, &journal.identity, None), Err(Error::Storage)));
}
#[test]
fn confirmed_debit_is_durable_before_later_claims_and_never_clears_the_business_run() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29620, false, false);
    let mut state = progress(&target, nonce);
    state.steps.truncate(1);
    state.validate(&target).unwrap();
    let id = insert(&journal, &target, &state);
    let db = Connection::open(&journal.path).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT state,spent,income FROM entries WHERE id=?",
            [id],
            |r| Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        )
        .unwrap(),
        ("confirmed".into(), 150, 0)
    );
    assert!(read(&journal)[0].progress.pending());
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
}
#[test]
fn positive_refund_is_attributed_once_to_the_confirmed_activation_not_wallet_surplus() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29331, false, false);
    let state = completed(&target, nonce);
    assert_eq!(target.recipe.cost, 100);
    assert_eq!(state.income(&target), 100);
    let id = insert(&journal, &target, &state);
    let db = Connection::open(&journal.path).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT spent,income FROM entries WHERE id=?",
            [&id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        )
        .unwrap(),
        (100, 100)
    );
    let retry = journal.database(|db| {
        gate(&journal, &target)
            .record_pass_refund_in(db, &journal.path, &id, &target, &state)
            .map_err(|_| Error::Changed)
    });
    assert_eq!(retry, Err(Error::Changed));
}
#[test]
fn free_earned_diamond_delivery_does_not_fabricate_a_zero_price_debit_row() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29331, true, false);
    let state = completed(&target, nonce);
    assert_eq!(state.income(&target), 100);
    insert(&journal, &target, &state);
    let db = Connection::open(&journal.path).unwrap();
    assert!(!Journal::exists(&db, "entries").unwrap());
}
#[test]
fn old_pending_same_role_blocks_a_changed_account_identity_and_new_day() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, _) = target(29620, true, false);
    insert(&journal, &target, &Progress::reserved(&target));
    let other = Journal::new(
        &journal.path,
        &crate::spending::identity("different-fixture-account", "gjx", 7, "ns_300").unwrap(),
    )
    .unwrap();
    assert_eq!(other.pass_preflight(7, "ns_300"), Err(Error::Pending));
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
    let db = Connection::open(&journal.path).unwrap();
    assert!(
        rows(&db, &other.identity, Some(&role_key(&target).unwrap())).unwrap()[0]
            .progress
            .pending()
    );
}
#[test]
fn unrelated_role_does_not_acquire_another_roles_pending_receipt() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, _) = target(29620, true, false);
    insert(&journal, &target, &Progress::reserved(&target));
    let other = Journal::new(
        &journal.path,
        &crate::spending::identity("different-fixture-account", "gjx", 8, "ns_300").unwrap(),
    )
    .unwrap();
    assert!(other.pass_preflight(8, "ns_300").is_ok());
}
#[test]
fn accounted_budget_resolution_keeps_the_native_business_fence() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, _) = target(29620, false, false);
    let id = insert(&journal, &target, &Progress::reserved(&target));
    let db = Connection::open(&journal.path).unwrap();
    db.execute_batch("CREATE TABLE resolution_audit (
        entry_id TEXT PRIMARY KEY,identity TEXT NOT NULL,original_state TEXT NOT NULL,
        resolution TEXT NOT NULL,reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);").unwrap();
    db.execute(
        "INSERT INTO resolution_audit VALUES (?,?,'pending','accounted',150,'fixture audit',1)",
        params![id, target.identity],
    )
    .unwrap();
    db.execute(
        "UPDATE entries SET state='accounted',spent=150 WHERE id=?",
        [&id],
    )
    .unwrap();
    assert!(read(&journal)[0].progress.pending());
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
}
#[test]
fn ack_only_cannot_complete_a_claim_or_increase_confirmed_counts() {
    let (target, nonce) = target(29620, true, false);
    let mut state = progress(&target, nonce);
    state.steps[0].after = None;
    state.validate(&target).unwrap();
    assert_eq!(state.confirmed_claims(&target), 0);
    state.terminal = Some(Terminal::NativeStateOnly {
        state_sequence: 102,
    });
    assert!(state.validate(&target).is_err());
}
#[test]
fn negative_native_ack_is_retained_but_never_settles_an_attempt() {
    let (target, nonce) = target(29620, true, false);
    let mut state = progress(&target, nonce);
    state.steps[0].after = None;
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    state.steps[0].ack = Some(
        Frame::capture(
            &codec,
            &packet(
                &codec,
                101,
                29622,
                json!({"flag":0,"msg":"fixture rejected"}),
            ),
        )
        .unwrap(),
    );
    state.validate(&target).unwrap();
    assert!(state.pending());
    assert_eq!(state.confirmed_claims(&target), 0);
}
#[test]
fn before_after_packets_and_raw_bodies_cannot_be_substituted() {
    let (target, nonce) = target(29620, true, false);
    for mutation in 0..4 {
        let mut state = progress(&target, nonce);
        match mutation {
            0 => state.steps[0].ack.as_mut().unwrap().body.push(0),
            1 => state.steps[0].ack.as_mut().unwrap().data["flag"] = json!(0),
            2 => state.steps[0].after.as_mut().unwrap().frame.sequence = 99,
            _ => state.steps[0].before.frame.data["activity"] = json!(81),
        }
        assert!(state.validate(&target).is_err(), "{mutation}");
    }
}
#[test]
fn countdown_checks_include_the_intermediate_debit_inventory_interval() {
    let (target, nonce) = target(29620, false, false);
    let mut state = progress(&target, nonce);
    assert!(state.steps[1].before.at_ms >= 5000);
    state.validate(&target).unwrap();
    state.steps[1].before.at_ms = 1000;
    state.steps[1].after.as_mut().unwrap().at_ms = 1000;
    assert!(state.validate(&target).is_err());
}
#[test]
fn only_never_handed_live_reservation_can_become_not_sent() {
    let (target, nonce) = target(29620, true, false);
    let mut never = Progress::reserved(&target);
    never.terminal = Some(Terminal::NotSent {
        original_sha256: data::hash(encode(&target).unwrap().as_bytes()),
    });
    never.validate(&target).unwrap();
    let mut attempted = progress(&target, nonce);
    attempted.terminal = never.terminal;
    assert!(attempted.validate(&target).is_err());
}
#[test]
fn partial_claim_count_tampering_is_refused_without_rewriting_stored_rows() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29620, true, false);
    insert(&journal, &target, &progress(&target, nonce));
    let db = Connection::open(&journal.path).unwrap();
    db.execute("UPDATE battlepass_runs SET confirmed_claims=50", [])
        .unwrap();
    let before: String = db
        .query_row("SELECT progress_json FROM battlepass_runs", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(rows(&db, &identity(), None).is_err());
    assert_eq!(
        db.query_row("SELECT progress_json FROM battlepass_runs", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        before
    );
}
#[test]
fn canonical_duplicate_unknown_and_trailing_json_are_not_recovered_as_empty_records() {
    let (target, _) = target(29620, true, false);
    let raw = encode(&target).unwrap();
    assert!(data::decode::<StoredTarget>(&format!("{raw} ")).is_err());
    let mut object: Value = serde_json::from_str(&raw).unwrap();
    object["unexpected"] = json!(1);
    assert!(data::decode::<StoredTarget>(&serde_json::to_string(&object).unwrap()).is_err());
    let duplicate = raw.replacen("\"contract\":", "\"contract\":\"ignored\",\"contract\":", 1);
    assert!(data::decode::<StoredTarget>(&duplicate).is_err());
}
#[test]
fn schema_impostors_and_changed_native_column_types_refuse() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE VIEW battlepass_runs AS SELECT 1 AS id")
        .unwrap();
    assert_eq!(schema(&db), Err(Error::Storage));
    db.execute_batch(
        "DROP VIEW battlepass_runs; CREATE TABLE battlepass_runs(id INTEGER PRIMARY KEY)",
    )
    .unwrap();
    assert_eq!(schema(&db), Err(Error::Storage));
}
#[test]
fn managed_same_period_track_rollback_and_repurchase_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (old, nonce) = target(29620, false, false);
    insert(&journal, &old, &completed(&old, nonce));
    let (new, _) = target(29620, false, false);
    assert!(history(&new, &read(&journal)).is_err());
}
#[test]
fn elite_bulk_identity_contains_the_exact_missing_entitlement_set() {
    let (target, _) = target(24952, true, false);
    let canonical: Value = serde_json::from_str(&target.canonical().unwrap()).unwrap();
    assert_eq!(
        canonical[3]["covered"],
        json!([{"id":1,"free":true,"paid":false}])
    );
    assert_eq!(target.recipe.actions[0].command, 24953);
}
#[test]
fn prayer_count_is_a_run_identity_not_a_global_cross_cycle_dedup_key() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (old, nonce) = target(25219, true, false);
    insert(&journal, &old, &completed(&old, nonce));
    let (fresh, _) = target(25219, true, false);
    assert!(history(&fresh, &read(&journal)).is_ok());
    assert_eq!(fresh.recipe.actions[0].prayer_count, Some(40));
}
#[test]
fn native_state_only_completion_does_not_claim_managed_resource_verification() {
    for query in [24952, 25219] {
        let (target, nonce) = target(query, true, false);
        let result = completed(&target, nonce);
        assert_eq!(result.state(), "native_confirmed");
        assert_eq!(result.income(&target), 0);
        assert!(matches!(
            result.terminal,
            Some(Terminal::NativeStateOnly { .. })
        ));
    }
}
#[test]
fn managed_delivery_cannot_be_relabelled_native_state_only() {
    let (target, nonce) = target(29620, true, false);
    let mut state = completed(&target, nonce);
    state.terminal = Some(Terminal::NativeStateOnly {
        state_sequence: 102,
    });
    assert!(state.validate(&target).is_err());
}
#[test]
fn explicit_policy_and_saved_raw_missing_fields_remain_distinct_authorities() {
    let (mut target, _) = target(29620, false, false);
    target.policy = None;
    assert!(target.validate().is_err());
    let (mut target, _) = self::target(29620, false, false);
    target.origin["original"]["settings"]["row"] = Value::Null;
    assert!(target.validate().is_err());
}
#[test]
fn native_holiday_entry_cannot_expand_to_meme_or_paid_activation() {
    for query in [29331, 29620] {
        let (mut target, _) = target(query, false, false);
        target.origin["original"]["legacy"]["entry"] = json!("actclaim-native-holiday");
        assert!(target.validate().is_err());
    }
}
#[test]
fn maximum_claim_allowance_is_shared_by_every_family_in_the_same_native_run() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (old, nonce) = target(29620, true, false);
    insert(&journal, &old, &completed(&old, nonce));
    let (mut fresh, _) = target(24952, true, false);
    fresh.run_id = old.run_id.clone();
    assert_eq!(history(&fresh, &read(&journal)), Err(Error::Changed));
    fresh.remaining = 49;
    fresh.validate().unwrap();
    assert!(history(&fresh, &read(&journal)).is_ok());
}
#[test]
fn foreign_small_accounted_exceptions_match_the_existing_pass_budget_rule() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    journal
        .database(|db| {
            db.execute_batch(
                "CREATE TABLE entries (
            id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,category TEXT NOT NULL,
            reserved INTEGER NOT NULL,spent INTEGER,income INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL);",
            )
            .unwrap();
            db.execute(
                "INSERT INTO entries VALUES ('small',?,?,'quickbattle',50,50,0,'accounted',1,1)",
                params![identity(), crate::spending::server_day(NOW).unwrap()],
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    let db = Connection::open(&journal.path).unwrap();
    assert!(diamond_fence(&db, &identity(), None).is_ok());
    db.execute("UPDATE entries SET category='pass'", [])
        .unwrap();
    assert_eq!(diamond_fence(&db, &identity(), None), Err(Error::Pending));
}

#[test]
fn red_gold_can_cover_the_configured_price_when_gold_alone_is_insufficient() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (mut target, nonce) = target(29620, false, false);
    let baseline = target
        .recipe
        .items
        .keys()
        .filter(|bid| **bid != 3)
        .map(|bid| (*bid, 10))
        .collect();
    target.before = resources(nonce, 20, 19, 300, &baseline);
    let policy = crate::spending::Policy {
        reserve: 0,
        ..Default::default()
    };
    target.policy = Some(serde_json::to_value(policy).unwrap());
    target.validate().unwrap();
    let assets = serde_json::to_value(&target.before.assets).unwrap();
    assert_eq!(assets["gold"], 0);
    assert_eq!(assets["red_gold"], 300);
    insert(&journal, &target, &Progress::reserved(&target));
    assert!(read(&journal)[0].progress.pending());
}

#[test]
fn configured_pass_day_category_and_reserve_limits_are_not_bypassed() {
    for mode in 0..3 {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let (mut target, _) = target(29620, false, false);
        let mut policy = crate::spending::Policy::default();
        match mode {
            0 => policy.day_limit = 149,
            1 => {
                policy.categories.insert("pass".into(), 149);
            }
            _ => policy.reserve = 4900,
        }
        target.policy = Some(serde_json::to_value(policy).unwrap());
        let result = journal.database(|db| {
            gate(&journal, &target)
                .reserve_pass_in(db, &journal.path, "limited-fixture", &target)
                .map_err(|_| Error::Changed)
        });
        assert_eq!(result, Err(Error::Changed));
        let db = Connection::open(&journal.path).unwrap();
        if Journal::exists(&db, "entries").unwrap() {
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, u32>(0))
                    .unwrap(),
                0
            );
        }
    }
}

fn donation() -> Quote {
    Quote::donation(
        &crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "pass-fixture".into(),
            level: 100,
        },
        Guild::new(9, "ns_300").unwrap(),
        NOW,
        Revisions::new(&"e".repeat(64), None, None).unwrap(),
        &json!({"business":{"fixture":true},"resources":{"fixture":true}}),
    )
    .unwrap()
}

#[test]
fn old_economic_ownership_blocks_pass_and_pass_ownership_blocks_old_economic_actions() {
    let folder = tempfile::tempdir().unwrap();
    let journal = self::journal(&folder);
    drop(journal.reserve(donation()).unwrap());
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));

    let folder = tempfile::tempdir().unwrap();
    let journal = self::journal(&folder);
    let (target, _) = target(29620, true, false);
    insert(&journal, &target, &Progress::reserved(&target));
    assert!(journal.reserve(donation()).is_err());
    assert_eq!(
        journal.check_admission(Domain::Donation),
        Err(Error::Pending)
    );
}

#[test]
fn ordinary_gate_cannot_cross_a_zero_cost_pending_pass_owner() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, _) = target(29620, true, false);
    insert(&journal, &target, &Progress::reserved(&target));
    let ordinary = crate::spending::Gate::new(
        &journal.path,
        "pass-fixture-account",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    assert!(matches!(
        ordinary.begin("tower", 20, 5000, NOW, crate::spending::Options::default()),
        Err(crate::spending::Error::Pending)
    ));
}

fn awaiting_delivery(target: &StoredTarget, nonce: SessionNonce) -> Progress {
    let mut value = completed(target, nonce);
    value.awaiting_native_close = true;
    value.native_close = None;
    value.validate(target).unwrap();
    value
}

fn retarget(mut target: StoredTarget, nonce: SessionNonce, raw: Value) -> StoredTarget {
    let (rules, _) = data::rules().unwrap();
    let state = State::parse(target.query, raw, &rules).unwrap();
    let options = Options::parse(Some(&target.options)).unwrap();
    target.intent = if state.value()["junior_status"] == 0 && options.unlock_profitable {
        Intent::Unlock
    } else {
        Intent::Claim(Identity::from_target(
            &state.ready(&rules, NOW as u64).unwrap()[0],
        ))
    };
    target.recipe = Recipe::derive(
        &state,
        &target.intent,
        &options,
        target.remaining,
        NOW as u64,
    )
    .unwrap();
    target.initial.frame = Frame::capture(
        Codec::bundled().unwrap(),
        &packet(
            Codec::bundled().unwrap(),
            10,
            target.query,
            state.value().clone(),
        ),
    )
    .unwrap();
    target.deadline = Some(NOW as u64 + state.value()["end_time"].as_u64().unwrap());
    let items = target
        .recipe
        .items
        .keys()
        .filter(|bid| **bid != 3)
        .map(|bid| (*bid, 10))
        .collect();
    target.before = resources(nonce, 20, 19, 5000, &items);
    target.validate().unwrap();
    target
}

#[test]
fn verified_delivery_commit_keeps_both_native_old_family_and_gate_fences_after_restart() {
    for query in [24952, 29331, 29620, 25219] {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let (target, nonce) = target(query, true, false);
        let delivered = awaiting_delivery(&target, nonce);
        insert(&journal, &target, &delivered);
        let reopened = read(&journal);
        assert!(reopened[0].progress.awaiting_native_close);
        assert!(reopened[0].progress.pending());
        assert_eq!(
            reopened[0].progress.confirmed_claims(&target),
            target.recipe.claims()
        );
        assert_eq!(
            reopened[0].progress.income(&target),
            delivered.income(&target)
        );
        assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
        assert!(journal.reserve(donation()).is_err());
        let ordinary = crate::spending::Gate::new(
            &journal.path,
            "pass-fixture-account",
            "gjx",
            7,
            "ns_300",
            crate::spending::Policy::default(),
        )
        .unwrap();
        assert!(matches!(
            ordinary.begin("tower", 20, 5000, NOW, crate::spending::Options::default()),
            Err(crate::spending::Error::Pending)
        ));
    }
}

#[test]
fn failed_close_evidence_transaction_preserves_delivery_counts_debit_and_refund() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29331, false, false);
    let delivered = awaiting_delivery(&target, nonce);
    let id = insert(&journal, &target, &delivered);
    let before = read(&journal)[0].progress_raw.clone();
    let result = journal.database(|db| {
        db.execute(
            "UPDATE battlepass_runs SET progress_json='invalid' WHERE id=?",
            [&id],
        )
        .map_err(|_| Error::Storage)?;
        Err::<(), Error>(Error::Storage)
    });
    assert_eq!(result, Err(Error::Storage));
    let reopened = read(&journal);
    assert_eq!(reopened[0].progress_raw, before);
    assert!(reopened[0].progress.pending());
    assert_eq!(
        reopened[0].progress.confirmed_claims(&target),
        target.recipe.claims()
    );
    assert_eq!(reopened[0].progress.income(&target), 100);
    let db = Connection::open(&journal.path).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT spent,income FROM entries WHERE id=?",
            [&id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        )
        .unwrap(),
        (100, 100)
    );
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
}

#[test]
fn committed_native_close_evidence_does_not_release_its_fence_before_strict_reopen() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29620, true, false);
    let mut committed = completed(&target, nonce);
    committed.awaiting_native_close = true;
    let id = insert(&journal, &target, &committed);
    let reopened = read(&journal);
    assert!(reopened[0].progress.native_close.is_some());
    assert!(reopened[0].progress.pending());
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
    assert!(journal.reserve(donation()).is_err());
    let db = Connection::open(&journal.path).unwrap();
    let before: String = db
        .query_row(
            "SELECT progress_json FROM battlepass_runs WHERE id=?",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    let mut malformed = committed.clone();
    malformed.native_close.as_mut().unwrap().progress_sha256 = "0".repeat(64);
    assert!(malformed.validate(&target).is_err());
    assert_eq!(
        db.query_row(
            "SELECT progress_json FROM battlepass_runs WHERE id=?",
            [&id],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        before
    );
}

#[test]
fn terminal_without_waiting_or_sealed_close_evidence_cannot_release_pending() {
    let (target, nonce) = target(29620, true, false);
    let mut delivered = awaiting_delivery(&target, nonce);
    delivered.awaiting_native_close = false;
    assert!(delivered.validate(&target).is_err());
    let mut closed = completed(&target, nonce);
    closed.native_close.as_mut().unwrap().receipt = "invalid".into();
    assert!(closed.validate(&target).is_err());
}

#[test]
fn fixed_deadline_checks_current_native_and_original_monotonic_time_independently() {
    let (target, _) = target(29620, true, false);
    assert!(target.check_deadline(NOW + 99, 99_999).is_ok());
    assert!(target.check_deadline(NOW + 100, 99_999).is_err());
    assert!(target.check_deadline(NOW + 99, 100_000).is_err());
    assert!(target.check_deadline(NOW - 1, 0).is_err());
}

#[test]
fn expired_publication_retains_the_earlier_known_claim_without_minting_delivery() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (target, nonce) = target(29620, true, false);
    let known = progress(&target, nonce);
    insert(&journal, &target, &known);
    let mut late = awaiting_delivery(&target, nonce);
    if let Some(Terminal::ManagedDelivery { published, .. }) = &mut late.terminal {
        published.now = NOW + 100;
        published.at_ms = 100_000;
        published.scope = scope(NOW + 100);
    }
    assert!(late.validate(&target).is_err());
    assert_eq!(read(&journal)[0].progress.confirmed_claims(&target), 1);
    assert_eq!(read(&journal)[0].progress_raw, encode(&known).unwrap());
    assert_eq!(journal.pass_preflight(7, "ns_300"), Err(Error::Pending));
}

#[test]
fn senior_only_recipe_cannot_repurchase_preowned_junior_after_same_period_rollback() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (old, nonce) = target(29620, true, true);
    let mut raw = old.initial.frame.data.clone();
    raw["reward_list"] = json!([{"reward_id":1,"status1":1,"status2":0}]);
    let old = retarget(old, nonce, raw);
    assert!(!old.recipe.tracks[0].junior && old.recipe.tracks[0].senior);
    insert(&journal, &old, &completed(&old, nonce));
    let (fresh, fresh_nonce) = target(29620, false, true);
    let mut raw = fresh.initial.frame.data.clone();
    raw["reward_list"] = json!([{"reward_id":1,"status1":0,"status2":1}]);
    let fresh = retarget(fresh, fresh_nonce, raw);
    assert_eq!(history(&fresh, &read(&journal)), Err(Error::Changed));
}

#[test]
fn same_period_history_preserves_claimed_tiers_outside_the_old_recipe() {
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    let (old, nonce) = target(29331, true, false);
    let mut raw = old.initial.frame.data.clone();
    raw["reward_list"] = json!([{"reward_id":1,"status1":1,"status2":0}]);
    let old = retarget(old, nonce, raw);
    assert!(old.recipe.tracks.iter().all(|track| track.reward != 1));
    let terminal = completed(&old, nonce);
    insert(&journal, &old, &terminal);
    let mut current = match terminal.terminal.as_ref().unwrap() {
        Terminal::ManagedDelivery { final_state, .. } => final_state.frame.data.clone(),
        _ => unreachable!(),
    };
    current["reward_list"][0]["status1"] = json!(0);
    current["end_time"] = json!(100);
    let (fresh, fresh_nonce) = target(29331, true, false);
    let fresh = retarget(fresh, fresh_nonce, current);
    assert_eq!(history(&fresh, &read(&journal)), Err(Error::Changed));
}

#[test]
fn later_period_and_new_senior_entitlement_remain_eligible_but_earlier_deadline_refuses() {
    let folder = tempfile::tempdir().unwrap();
    let journal_new = journal(&folder);
    let (old, nonce) = target(29620, true, false);
    insert(&journal_new, &old, &completed(&old, nonce));
    let (fresh, fresh_nonce) = target(29620, true, true);
    let mut raw = fresh.initial.frame.data.clone();
    raw["reward_list"] = json!([{"reward_id":1,"status1":1,"status2":0}]);
    let fresh = retarget(fresh, fresh_nonce, raw);
    assert!(history(&fresh, &read(&journal_new)).is_ok());

    let folder = tempfile::tempdir().unwrap();
    let journal_junior = journal(&folder);
    let (old_senior, old_senior_nonce) = target(29620, true, true);
    let mut raw = old_senior.initial.frame.data.clone();
    raw["junior_status"] = json!(0);
    raw["reward_list"] = json!([{"reward_id":1,"status1":0,"status2":0}]);
    let old_senior = retarget(old_senior, old_senior_nonce, raw);
    assert_eq!(old_senior.recipe.cost, 0);
    insert(
        &journal_junior,
        &old_senior,
        &completed(&old_senior, old_senior_nonce),
    );
    let (fresh, fresh_nonce) = target(29620, false, true);
    let mut raw = fresh.initial.frame.data.clone();
    raw["reward_list"] = json!([{"reward_id":1,"status1":0,"status2":1}]);
    let fresh = retarget(fresh, fresh_nonce, raw);
    assert!(history(&fresh, &read(&journal_junior)).is_ok());

    let folder = tempfile::tempdir().unwrap();
    let journal_later = journal(&folder);
    let (old, nonce) = target(29620, true, false);
    insert(&journal_later, &old, &completed(&old, nonce));
    let (later, later_nonce) = target(29620, false, false);
    let mut raw = later.initial.frame.data.clone();
    raw["end_time"] = json!(200);
    let later = retarget(later, later_nonce, raw);
    assert!(history(&later, &read(&journal_later)).is_ok());

    let folder = tempfile::tempdir().unwrap();
    let journal_earlier = journal(&folder);
    let (old, nonce) = target(29620, true, false);
    insert(&journal_earlier, &old, &completed(&old, nonce));
    let (earlier, earlier_nonce) = target(29620, false, false);
    let mut raw = earlier.initial.frame.data.clone();
    raw["end_time"] = json!(50);
    let earlier = retarget(earlier, earlier_nonce, raw);
    assert_eq!(
        history(&earlier, &read(&journal_earlier)),
        Err(Error::Changed)
    );
}

#[test]
fn canonical_nested_original_evidence_malformation_is_refused_on_actual_storage_reopen() {
    for case in 0..18 {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let (target, _) = target(29620, true, false);
        let id = insert(&journal, &target, &Progress::reserved(&target));
        let mut bad = target.clone();
        let legacy = &mut bad.origin["original"]["legacy"];
        match case {
            0 => {
                legacy.as_object_mut().unwrap().remove("journals");
            }
            1 => legacy["journals"] = json!("not-an-array"),
            2 => legacy["journals"] = json!([{"file":"x.json"}]),
            3 => legacy["journals"] = json!([{"file":"x.json","sha256":"a".repeat(64),"extra":1}]),
            4 => legacy["journals"] = json!([{"file":null,"sha256":"a".repeat(64)}]),
            5 => legacy["journals"] = json!([{"file":"x.json","sha256":7}]),
            6 => legacy["caretakerSha256"] = json!(7),
            7 => legacy["receiptSha256"] = json!("short"),
            8 => {
                legacy.as_object_mut().unwrap().remove("pending");
            }
            9 => {
                legacy.as_object_mut().unwrap().remove("caretakerSha256");
            }
            10 => legacy["unknown"] = Value::Null,
            11 => {
                let saved = &mut bad.origin["original"]["settings"];
                saved.as_object_mut().unwrap().remove("revision");
                saved["unknown"] = Value::Null;
            }
            12 => {
                let saved = &mut bad.origin["original"]["settings"];
                saved.as_object_mut().unwrap().remove("row");
                saved["unknown"] = Value::Null;
            }
            13 => bad.origin["original"]["settings"]["revision"] = json!(false),
            14 => bad.origin["original"]["settings"]["sourceHashes"]["task_params.json"] = json!(1),
            15 => {
                legacy["journals"] = json!([
                    {"file":"same.json","sha256":"a".repeat(64)},
                    {"file":"same.json","sha256":"b".repeat(64)},
                ])
            }
            16 => bad.origin["original"]["settings"]["unknown"] = Value::Null,
            _ => {
                bad.origin["original"]["settings"]["sourceHashes"]["extra.json"] =
                    json!("a".repeat(64))
            }
        }
        let raw = encode(&bad).unwrap();
        let db = Connection::open(&journal.path).unwrap();
        db.execute(
            "UPDATE battlepass_runs SET target_json=? WHERE id=?",
            params![raw, id],
        )
        .unwrap();
        assert_eq!(
            rows(&db, &identity(), None).err(),
            Some(Error::Storage),
            "{case}"
        );
        assert_eq!(
            db.query_row(
                "SELECT target_json FROM battlepass_runs WHERE id=?",
                [&id],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            raw
        );
    }
}

fn nonempty_holiday(
    record: &crate::inventory::battlepass::receipt_record::ResourceRecord,
) -> crate::inventory::battlepass::receipt_record::ResourceRecord {
    use base64::Engine as _;
    let codec = Codec::bundled().unwrap();
    let native = packet(
        codec,
        1,
        10350,
        json!({"holiday_assets":[{"id":991001,"val":10}]}),
    );
    let mut value = serde_json::to_value(record).unwrap();
    value["holiday"] = json!({"991001":10});
    value["history"][0]["body_base64"] =
        json!(base64::engine::general_purpose::STANDARD.encode(&native.body));
    let value: crate::inventory::battlepass::receipt_record::ResourceRecord =
        serde_json::from_value(value).unwrap();
    value.validate(codec).unwrap();
    value
}

#[test]
fn nonempty_tagged_terminal_and_whole_progress_roundtrip_all_native_numeric_maps() {
    let (mut target, nonce) = target(29620, true, false);
    let mut delivered = awaiting_delivery(&target, nonce);
    target.before = nonempty_holiday(&target.before);
    if let Some(Terminal::ManagedDelivery { resources, .. }) = &mut delivered.terminal {
        **resources = nonempty_holiday(resources);
    } else {
        panic!("managed fixture required");
    }
    delivered.validate(&target).unwrap();
    let terminal = delivered.terminal.as_ref().unwrap();
    let serialized = encode(terminal).unwrap();
    assert!(serialized.contains("\"instances\":{\"1\":"));
    assert!(serialized.contains("\"bags\":{"));
    assert!(serialized.contains("\"holiday\":{\"991001\":10}"));
    let reopened: data::Terminal = data::decode(&serialized).unwrap();
    assert_eq!(&reopened, terminal);
    let serialized = encode(&delivered).unwrap();
    let reopened: Progress = data::decode(&serialized).unwrap();
    assert_eq!(reopened, delivered);
    reopened.validate(&target).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let journal = journal(&folder);
    insert(&journal, &target, &delivered);
    assert_eq!(read(&journal)[0].progress, delivered);
}

#[test]
fn terminal_heap_storage_preserves_flat_original_json() {
    let (target, nonce) = target(29620, true, false);
    let progress = awaiting_delivery(&target, nonce);
    let terminal = progress.terminal.as_ref().unwrap();
    let Terminal::ManagedDelivery {
        resources,
        final_state,
        published,
    } = terminal
    else {
        panic!("managed delivery required");
    };
    let original_shape = json!({
        "kind":"ManagedDelivery",
        "resources":resources.as_ref(),
        "final_state":final_state,
        "published":published,
    });
    assert_eq!(serde_json::to_value(terminal).unwrap(), original_shape);
    let reopened: Terminal = serde_json::from_value(original_shape).unwrap();
    assert_eq!(&reopened, terminal);
    assert!(
        std::mem::size_of::<Terminal>()
            < std::mem::size_of::<crate::inventory::battlepass::receipt_record::ResourceRecord>()
                + std::mem::size_of::<StateFact>()
    );
}

#[test]
fn tagged_resource_numeric_maps_refuse_noncanonical_zero_overflow_and_duplicate_keys() {
    let (target, nonce) = target(29620, true, false);
    let mut delivered = awaiting_delivery(&target, nonce);
    if let Some(Terminal::ManagedDelivery { resources, .. }) = &mut delivered.terminal {
        **resources = nonempty_holiday(resources);
    }
    let raw = encode(delivered.terminal.as_ref().unwrap()).unwrap();
    for key in ["0", "01", "+1", "-1", "4294967296", "1.0", " 1"] {
        let malformed = raw.replacen(
            "\"instances\":{\"1\":",
            &format!("\"instances\":{{\"{key}\":"),
            1,
        );
        assert_ne!(malformed, raw);
        assert!(
            serde_json::from_str::<Terminal>(&malformed).is_err(),
            "{key}"
        );
    }
    for field in ["bags", "holiday"] {
        let mut object: Value = serde_json::from_str(&raw).unwrap();
        object["resources"][field] = json!({"01":10});
        assert!(
            serde_json::from_value::<Terminal>(object).is_err(),
            "{field}"
        );
    }
    let value: Value = serde_json::from_str(&raw).unwrap();
    let instance =
        serde_json::to_string(&value["resources"]["pages"][0]["instances"]["1"]).unwrap();
    let single = format!("\"instances\":{{\"1\":{instance}");
    let duplicate = raw.replacen(&single, &format!("{single},\"1\":{instance}"), 1);
    assert_ne!(duplicate, raw);
    assert!(serde_json::from_str::<Terminal>(&duplicate).is_err());
}

#[test]
fn next_paid_step_accepts_equal_actor_cursor_but_refuses_earlier_and_state_regression() {
    let (target, nonce) = target(29620, false, false);
    let mut equal = progress(&target, nonce);
    assert_eq!(equal.steps.len(), 2);
    let debit = equal.steps[0].debit.as_ref().unwrap().clone();
    let wire = equal.steps[0].wire.as_ref().unwrap().clone();
    let after = equal.steps[0].after.as_ref().unwrap().clone();
    // The full observation can publish its state and debit at one Actor boundary.
    equal.steps[1].before = after.clone();
    equal.steps[1].before.actor_cursor = debit.cursor;
    assert!(equal.steps[1].before.frame.sequence < debit.cursor);
    equal.validate(&target).unwrap();

    let mut earlier = equal.clone();
    earlier.steps[1].before.actor_cursor = debit.cursor.checked_sub(1).unwrap();
    assert!(earlier.steps[1].before.actor_cursor >= earlier.steps[1].before.frame.sequence);
    assert!(earlier.validate(&target).is_err());

    let mut later = equal.clone();
    later.steps[1].before.actor_cursor = debit.cursor.checked_add(1).unwrap();
    later.validate(&target).unwrap();

    let mut regressed = equal.clone();
    regressed.steps[1].before.frame.sequence = after.frame.sequence.checked_sub(1).unwrap();
    assert!(regressed.validate(&target).is_err());
    debit.follows(&target.before, wire.cursor).unwrap();
    debit
        .debit(&target.before, wire.cursor, u64::from(target.recipe.cost))
        .unwrap();
    assert!(debit.follows(&target.before, debit.cursor).is_err());
    assert!(debit
        .debit(
            &target.before,
            debit.assets_cursor,
            u64::from(target.recipe.cost),
        )
        .is_err());
}
