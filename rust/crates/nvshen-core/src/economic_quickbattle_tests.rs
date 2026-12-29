use super::*;
use crate::assets::diamond_history::quickbattle::StoredCost;
use crate::quickbattle::{Options, State, StoredObservation, Vouchers, Wallet, CONTRACT};

const NOW: i64 = 1793621877;
fn scope() -> Value {
    json!({"kind":"native-send-scope","rid":7,"server":"ns_300","name":"Fixture",
        "startedServerTime":NOW,"serviceDay":crate::spending::server_day(NOW).unwrap(),
        "roleSequence":1,"roleBodySha256":"b".repeat(64),"clockSequence":2,
        "serverTime":NOW,"sessionPinned":true})
}
fn target(mode: Mode) -> StoredTarget {
    let options = Options {
        times: 1,
        stop_on_empty: true,
        buy_50: mode == Mode::Paid50,
        dry: false,
    };
    let state = State {
        fast_combat_num: 0,
        fast_combat_max: 3,
        auto_num: 0,
        auto_num_max: 3,
        is_auto_combat: 0,
        fast_combat_add_time: 0,
        fast_combat_w_num: 0,
        fast_combat_p_num: 0,
        fast_combat_free_num: u8::from(mode == Mode::Free),
        is_holiday: 0,
    };
    let row = json!({"times":1,"stop_on_empty":true,"buy_50":mode==Mode::Paid50,"dry_run":false});
    let vouchers = Vouchers::from_rows(
        if mode == Mode::Voucher {
            vec![json!({"id":42,"base_id":10004,"quantity":1})]
        } else {
            vec![]
        }
        .iter(),
    )
    .unwrap();
    let revision = Some("c".repeat(64));
    StoredTarget {
        contract: CONTRACT.into(),
        identity: "a".repeat(64),
        run_id: "d".repeat(32),
        index: 0,
        rid: 7,
        server: "ns_300".into(),
        day: crate::spending::server_day(NOW).unwrap(),
        revision: revision.clone(),
        options: options.clone(),
        mode,
        before: StoredObservation {
            state,
            vouchers,
            wallet: Some(Wallet {
                gold: 5000,
                red_gold: 0,
            }),
            floor: 2,
            state_sequence: 3,
            bag_sequence: 4,
            bag_end: 4,
            asset_sequence: Some(5),
            cursor: 6,
            inventory_epoch: 0,
            now: NOW,
            scope: scope(),
        },
        origin: json!({"revision":revision,"options":options,"row":row,"sourceHashes":{}}),
    }
}
fn proof(target: &StoredTarget) -> StoredSettlement {
    let mut after = target.before.clone();
    match target.mode {
        Mode::Free => after.state.fast_combat_free_num = 0,
        Mode::Voucher => after.vouchers = Vouchers::default(),
        Mode::Paid50 => after.state.fast_combat_num = 1,
    }
    after.floor = 7;
    after.state_sequence = 8;
    after.bag_sequence = 9;
    after.bag_end = 9;
    after.asset_sequence = Some(10);
    after.cursor = 11;
    after.wallet.as_mut().unwrap().gold -= target.mode.cost();
    StoredSettlement {
        target_sha256: fingerprint(target).unwrap(),
        ack_sequence: 7,
        wire_sequence: 6,
        ack: json!({"code":1,"msg":"ok"}),
        after: after.clone(),
        cost: StoredCost {
            before: target.before.wallet.clone().unwrap(),
            after: after.wallet.unwrap(),
            before_cursor: 6,
            wire_cursor: 6,
            ack_cursor: 7,
            after_cursor: 11,
            before_full: 5,
            after_full: 10,
            gold_decrease: u64::from(target.mode.cost()),
            gold_increase: 0,
            red_decrease: 0,
            red_increase: 0,
        },
        reward_pushes: vec![],
    }
}
fn journal() -> (tempfile::TempDir, Journal) {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(
        &folder.path().join("diamond_spending.sqlite3"),
        &"a".repeat(64),
    )
    .unwrap();
    (folder, journal)
}
fn insert(journal: &Journal, target: &StoredTarget, state: &str) -> Result<(), Error> {
    let id = "e".repeat(32);
    journal.database(|db| {
        create(db)?;
        if target.mode == Mode::Paid50 {
            db.execute_batch(
                "CREATE TABLE entries (
                id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,
                category TEXT NOT NULL,reserved INTEGER NOT NULL,spent INTEGER,
                income INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL,
                created INTEGER NOT NULL,updated INTEGER NOT NULL);",
            )
            .unwrap();
            let (budget_state, spent) = match state {
                "confirmed" => ("confirmed", Some(50)),
                "not_sent" => ("cancelled", None),
                _ => ("pending", None),
            };
            db.execute(
                "INSERT INTO entries VALUES (?,?,?,?,?,?,0,?,?,?)",
                params![
                    id,
                    target.identity,
                    target.day,
                    "quickbattle",
                    50,
                    spent,
                    budget_state,
                    NOW,
                    NOW
                ],
            )
            .unwrap();
        }
        let wire = if ["attempted", "confirmed"].contains(&state) {
            Some(encode(&Wire {
                cursor: 6,
                now: NOW,
                scope: scope(),
            })?)
        } else {
            None
        };
        let terminal = match state {
            "confirmed" => Some(encode(&Terminal::Confirmed {
                proof: Box::new(proof(target)),
            })?),
            "not_sent" => Some(encode(&Terminal::NotSent {
                original_sha256: fingerprint(target).unwrap(),
            })?),
            _ => None,
        };
        db.execute(
            "INSERT INTO quickbattle_actions VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            params![
                id,
                target.identity,
                target.day,
                target.run_id,
                target.index,
                encode(target)?,
                state,
                wire,
                terminal,
                NOW,
                NOW
            ],
        )
        .map_err(|_| Error::Storage)?;
        rows(db, &journal.identity)?;
        Ok(())
    })
}

#[test]
fn receipt_preflight_without_a_database_is_read_only() {
    let (folder, journal) = journal();
    journal.quickbattle_preflight().unwrap();
    assert!(!folder.path().join("diamond_spending.sqlite3").exists());
}

#[test]
fn every_resource_mode_retains_unknown_across_reopen_without_day_reset() {
    for mode in [Mode::Free, Mode::Voucher, Mode::Paid50] {
        let (_folder, journal) = journal();
        insert(&journal, &target(mode), "attempted").unwrap();
        assert!(journal.quickbattle_pending().unwrap());
        assert_eq!(journal.quickbattle_preflight(), Err(Error::Pending));
        let reopened = Journal::new(&journal.path, &journal.identity).unwrap();
        assert_eq!(reopened.quickbattle_preflight(), Err(Error::Pending));
    }
}

#[test]
fn unknown_quickbattle_fences_every_existing_economic_domain() {
    for mode in [Mode::Free, Mode::Voucher, Mode::Paid50] {
        let (_folder, journal) = journal();
        insert(&journal, &target(mode), "attempted").unwrap();
        for domain in [Domain::Donation, Domain::EquipmentDaily, Domain::TowerDaily] {
            assert_eq!(journal.check_admission(domain), Err(Error::Pending));
        }
        let db = Connection::open(&journal.path).unwrap();
        assert_eq!(
            crate::economic::tower::sweep::check_spending_reservation(&db, &journal.identity,),
            Err(Error::Pending)
        );
    }
}

#[test]
fn only_exact_typed_counter_bag_and_currency_settlement_reopens_confirmed() {
    for mode in [Mode::Free, Mode::Voucher, Mode::Paid50] {
        let (_folder, journal) = journal();
        let target = target(mode);
        proof(&target).validate(&target).unwrap();
        insert(&journal, &target, "confirmed").unwrap();
        assert!(!journal.quickbattle_pending().unwrap());
        journal.quickbattle_preflight().unwrap();
    }
}

#[test]
fn nonempty_remaining_vouchers_roundtrip_inside_tagged_settlement() {
    let mut original = target(Mode::Voucher);
    original.before.vouchers =
        Vouchers::from_rows([json!({"id":42,"base_id":10004,"quantity":2})].iter()).unwrap();
    let mut settled = proof(&original);
    settled.after.vouchers =
        Vouchers::from_rows([json!({"id":42,"base_id":10004,"quantity":1})].iter()).unwrap();
    settled.validate(&original).unwrap();
    let raw = encode(&Terminal::Confirmed {
        proof: Box::new(settled),
    })
    .unwrap();
    match decode::<Terminal>(&raw).unwrap() {
        Terminal::Confirmed { proof } => {
            proof.validate(&original).unwrap();
            assert_eq!(proof.after.vouchers.total().unwrap(), 1);
        }
        Terminal::NotSent { .. } => panic!("confirmed voucher settlement changed kind"),
    }
    for invalid in [
        r#"{"0":1}"#,
        r#"{"042":1}"#,
        r#"{"-1":1}"#,
        r#"{"4294967296":1}"#,
        r#"{"42":1,"42":2}"#,
        r#"{"42":-1}"#,
        r#"{"42":"1"}"#,
        r#"[]"#,
    ] {
        assert!(
            serde_json::from_str::<Vouchers>(invalid).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn code_one_alone_does_not_validate_a_settlement() {
    let target = target(Mode::Free);
    let mut settlement = proof(&target);
    settlement.after.state = target.before.state.clone();
    assert!(settlement.validate(&target).is_err());
    settlement = proof(&target);
    settlement.ack_sequence = target.before.cursor;
    assert!(settlement.validate(&target).is_err());
    settlement = proof(&target);
    settlement.ack = json!({"code":1});
    assert!(settlement.validate(&target).is_err());
}

#[test]
fn a_confirmed_paid_receipt_cannot_hide_a_changed_budget_amount() {
    let (_folder, journal) = journal();
    insert(&journal, &target(Mode::Paid50), "confirmed").unwrap();
    let db = Connection::open(&journal.path).unwrap();
    db.execute("UPDATE entries SET spent=0", []).unwrap();
    assert!(journal.quickbattle_preflight().is_err());
}

#[test]
fn stored_role_revision_and_origin_must_still_match_the_original_target() {
    let original = target(Mode::Free);
    for edit in ["role", "revision", "options", "day"] {
        let mut changed = original.clone();
        match edit {
            "role" => changed.rid = 8,
            "revision" => changed.revision = Some("f".repeat(64)),
            "options" => changed.options.buy_50 = true,
            "day" => changed.day += 1,
            _ => unreachable!(),
        }
        assert!(changed.validate().is_err());
    }
}

#[test]
fn malformed_table_or_missing_attempt_wire_is_not_treated_as_empty_history() {
    let (_folder, journal) = journal();
    insert(&journal, &target(Mode::Free), "attempted").unwrap();
    let db = Connection::open(&journal.path).unwrap();
    db.execute("UPDATE quickbattle_actions SET wire_json=NULL", [])
        .unwrap();
    assert!(journal.quickbattle_preflight().is_err());
    let (_folder, journal) = self::journal();
    let db = Connection::open(&journal.path).unwrap();
    db.execute("CREATE TABLE quickbattle_actions(id TEXT)", [])
        .unwrap();
    assert!(journal.quickbattle_preflight().is_err());
}

#[test]
fn not_sent_receipts_are_distinct_from_attempted_and_do_not_claim_income() {
    for mode in [Mode::Free, Mode::Voucher, Mode::Paid50] {
        let (_folder, journal) = journal();
        insert(&journal, &target(mode), "not_sent").unwrap();
        assert!(!journal.quickbattle_pending().unwrap());
        journal.quickbattle_preflight().unwrap();
    }
}
