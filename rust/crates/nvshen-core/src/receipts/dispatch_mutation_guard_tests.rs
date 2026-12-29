use super::tests::{old_claim, state, Fixture};
use super::*;
use std::{fs, sync::mpsc, thread, time::Duration};

#[test]
fn same_value_foreign_guard_has_no_original_once_lock_lineage() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let handoff = permit.handoff().unwrap();
    let scope = crate::run_scope::RunScope::synthetic(
        fixture.native.context.role(),
        fixture.native.context.native_time(),
        fixture.native.nonce,
    )
    .unwrap();
    let clock =
        crate::run_scope::NativeClock::from_packet(&fixture.native.codec, &fixture.native.cache[5]);
    let guard = scope
        .check(
            &fixture.native.codec,
            fixture.native.nonce,
            Some(&fixture.native.cache[0]),
            Some(&clock),
            0,
            &crate::run_scope::Constraints::role_day(),
        )
        .unwrap();
    let foreign = WireBinding::capture(fixture.selection.draft(), &guard).unwrap();
    assert_eq!(
        foreign.receipt_scope(fixture.selection.draft()).unwrap(),
        fixture
            .wire
            .receipt_scope(fixture.selection.draft())
            .unwrap()
    );
    assert!(!foreign.receipt_same_lineage(&fixture.wire));
    assert!(permit
        .actor_not_sent(ActorBeforeWire {
            original: Arc::clone(&handoff.original),
            receipt_id: handoff.receipt.id.clone(),
            wire: foreign,
            reason: "foreign equal-valued guard".into(),
        })
        .is_err());
    assert_eq!(state(&permit).0, "attempted");
}

#[test]
fn final_handoff_reopens_original_attempt_and_is_consumed_even_if_the_row_changed() {
    for mutation in [
        "UPDATE dispatch_claim_receipts_v1 SET state='not_sent',after_json='{}'",
        "DELETE FROM dispatch_claim_receipts_v1",
        "UPDATE dispatch_claim_receipts_v1 SET before_json='{}'",
        "UPDATE dispatch_claim_receipts_v1 SET identity='bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb'",
    ] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        permit.prepare().unwrap();
        let mut handoff = permit.handoff().unwrap();
        storage::fixture_connection(fixture.selection.journal_path())
            .execute_batch(mutation).unwrap();
        assert!(handoff.recheck_attempted_after_queue().is_err(),"{mutation}");
        assert!(handoff.recheck_attempted_after_queue().is_err());
        assert!(permit.handoff().is_err());
        assert!(permit.cancel_unhanded().is_err());
    }
}

#[test]
fn deleting_original_database_after_handoff_does_not_create_a_replacement() {
    let fixture = Fixture::new(ActionKind::TicketRefresh);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let mut handoff = permit.handoff().unwrap();
    fs::remove_file(fixture.selection.journal_path()).unwrap();
    assert!(handoff.recheck_attempted_after_queue().is_err());
    assert!(!fixture.selection.journal_path().exists());
    assert!(permit.handoff().is_err());
}

#[test]
fn an_additional_live_row_cannot_share_the_original_row_exemption() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let mut handoff = permit.handoff().unwrap();
    old_claim(
        &fixture.journal(),
        &permit.receipt.role_key,
        &"f".repeat(64),
        "attempted",
        permit.receipt.day - 1,
    );
    assert!(handoff.recheck_attempted_after_queue().is_err());
    assert_eq!(state(&permit).0, "attempted");
    assert!(permit.cancel_unhanded().is_err());
    assert!(fixture
        .journal()
        .reserve_dispatch_mutation(fixture.execution_fixture())
        .is_err());
}

#[test]
fn immutable_action_source_cycle_role_and_before_fields_are_rechecked_from_sql() {
    for field in [
        "action", "source", "plan", "scope", "cycle", "role", "before", "day", "identity",
    ] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        permit.prepare().unwrap();
        let mut handoff = permit.handoff().unwrap();
        let db = storage::fixture_connection(fixture.selection.journal_path());
        match field {
            "cycle" => {
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET cycle=?",
                    ["f".repeat(64)],
                )
                .unwrap();
            }
            "role" => {
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET role_key=?",
                    ["f".repeat(64)],
                )
                .unwrap();
            }
            "identity" => {
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET identity=?",
                    ["f".repeat(64)],
                )
                .unwrap();
            }
            "day" => {
                db.execute("UPDATE dispatch_claim_receipts_v1 SET day=day+1", [])
                    .unwrap();
            }
            "before" => {
                db.execute("UPDATE dispatch_claim_receipts_v1 SET before_json='[]'", [])
                    .unwrap();
            }
            _ => {
                let mut before: Value = serde_json::from_str(&state(&permit).1).unwrap();
                match field {
                    "action" => before["action"] = json!({"kind":"FreeRefresh23804"}),
                    "source" => {
                        before["selection"]["settings"]["sourceHashes"]["task_params.json"] =
                            json!("f".repeat(64))
                    }
                    "plan" => before["selection"]["plan"]["row"]["opaque"]["false"] = json!(true),
                    "scope" => before["scope"]["activity_epoch"] = json!(999),
                    _ => unreachable!(),
                }
                db.execute(
                    "UPDATE dispatch_claim_receipts_v1 SET before_json=?",
                    [serde_json::to_string(&before).unwrap()],
                )
                .unwrap();
            }
        }
        let raw_before = state(&permit);
        assert!(handoff.recheck_attempted_after_queue().is_err(), "{field}");
        assert_eq!(state(&permit), raw_before);
        assert!(fixture
            .journal()
            .reserve_dispatch_mutation(fixture.execution_fixture())
            .is_err());
    }
}

#[test]
fn malformed_terminal_pairing_and_before_json_are_refused_without_reset_or_ignored_insert() {
    for statement in [
        "UPDATE dispatch_claim_receipts_v1 SET state='unknown'",
        "UPDATE dispatch_claim_receipts_v1 SET before_json='broken'",
        "UPDATE dispatch_claim_receipts_v1 SET before_json='{}'",
        "UPDATE dispatch_claim_receipts_v1 SET after_json='{}'",
        "UPDATE dispatch_claim_receipts_v1 SET state='not_sent'",
        "UPDATE dispatch_claim_receipts_v1 SET state='not_sent',after_json='{}'",
        "UPDATE dispatch_claim_receipts_v1 SET created=-1",
        "UPDATE dispatch_claim_receipts_v1 SET updated=created-1",
    ] {
        let fixture = Fixture::new(ActionKind::FreeRefresh);
        let permit = fixture.reserve();
        let db = storage::fixture_connection(fixture.selection.journal_path());
        db.execute_batch(statement).unwrap();
        let original = state(&permit);
        assert!(
            fixture
                .journal()
                .reserve_dispatch_mutation(fixture.execution_fixture())
                .is_err(),
            "{statement}"
        );
        assert_eq!(state(&permit), original);
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM dispatch_claim_receipts_v1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }
}

#[test]
fn malformed_table_index_extra_constraint_or_trigger_is_not_repaired() {
    for statement in [
        "DROP INDEX dispatch_claim_role_v1",
        "DROP INDEX dispatch_claim_role_v1;
         CREATE UNIQUE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key)",
        "CREATE INDEX unexpected_dispatch_index ON dispatch_claim_receipts_v1(identity)",
        "ALTER TABLE dispatch_claim_receipts_v1 ADD COLUMN hidden TEXT",
        "CREATE TRIGGER unexpected_dispatch_trigger AFTER INSERT ON dispatch_claim_receipts_v1
         BEGIN SELECT 1; END",
    ] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let permit = fixture.reserve();
        let db = storage::fixture_connection(fixture.selection.journal_path());
        db.execute_batch(statement).unwrap();
        let schema_before: Vec<(String, String, Option<String>)> = db
            .prepare("SELECT type,name,sql FROM sqlite_master ORDER BY name")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            fixture
                .journal()
                .reserve_dispatch_mutation(fixture.execution_fixture())
                .is_err(),
            "{statement}"
        );
        let schema_after: Vec<(String, String, Option<String>)> = db
            .prepare("SELECT type,name,sql FROM sqlite_master ORDER BY name")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(schema_after, schema_before);
        assert_eq!(state(&permit).0, "reserved");
    }
}

#[test]
fn a_view_or_an_incompatible_table_is_not_treated_as_a_fresh_empty_schema() {
    for schema in [
        "CREATE VIEW dispatch_claim_receipts_v1 AS SELECT 1 AS id",
        "CREATE TABLE dispatch_claim_receipts_v1(id TEXT PRIMARY KEY,role_key TEXT)",
        "CREATE TABLE dispatch_claim_receipts_v1 (
         id TEXT PRIMARY KEY,role_key TEXT NOT NULL,identity TEXT NOT NULL,
         cycle TEXT NOT NULL,day INTEGER NOT NULL,state TEXT NOT NULL,
         before_json TEXT NOT NULL,after_json TEXT,created INTEGER NOT NULL,
         updated INTEGER NOT NULL,CHECK(day>0));
         CREATE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key)",
    ] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let db = storage::fixture_connection(fixture.selection.journal_path());
        db.execute_batch(schema).unwrap();
        assert!(fixture
            .journal()
            .reserve_dispatch_mutation(fixture.execution_fixture())
            .is_err());
        let row_count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM dispatch_claim_receipts_v1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(row_count, i64::from(schema.contains("CREATE VIEW")));
    }
}

#[test]
fn settings_and_original_attempt_are_reread_after_waiting_for_sql_write_lock() {
    for change in ["source-bytes", "row-before", "extra-live-row"] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        permit.prepare().unwrap();
        let mut handoff = permit.handoff().unwrap();
        let mut db = storage::fixture_connection(fixture.selection.journal_path());
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let (started, ready) = mpsc::channel();
        let worker = thread::spawn(move || {
            started.send(()).unwrap();
            let first = handoff.recheck_attempted_after_queue().is_err();
            let repeated = handoff.recheck_attempted_after_queue().is_err();
            (first, repeated)
        });
        ready.recv().unwrap();
        thread::sleep(Duration::from_millis(75));
        match change {
            "source-bytes" => {
                let path = fixture.input.source.path().join("task_params.json");
                let mut raw = fs::read(&path).unwrap();
                raw.push(b' ');
                fs::write(path, raw).unwrap();
            }
            "row-before" => {
                tx.execute("UPDATE dispatch_claim_receipts_v1 SET before_json='{}'", [])
                    .unwrap();
            }
            "extra-live-row" => {
                let stamp = chrono::Utc::now().timestamp();
                tx.execute(
                    "INSERT INTO dispatch_claim_receipts_v1
                     SELECT ?,role_key,identity,?,day-1,'attempted',before_json,NULL,?,?
                     FROM dispatch_claim_receipts_v1 WHERE id=?",
                    params![
                        uuid::Uuid::new_v4().simple().to_string(),
                        "f".repeat(64),
                        stamp,
                        stamp,
                        permit.receipt.id
                    ],
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        tx.commit().unwrap();
        let (first, repeated) = worker.join().unwrap();
        assert!(first, "{change}");
        assert!(repeated);
        assert_eq!(state(&permit).0, "attempted");
        assert!(permit.handoff().is_err());
    }
}

#[test]
fn native_nonce_day_and_receive_window_are_checked_after_original_row_validation() {
    for fault in ["nonce", "day", "list", "history", "inventory"] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        permit.prepare().unwrap();
        let mut handoff = permit.handoff().unwrap();
        let mut cache = fixture.native.cache.clone();
        let mut cursor = 6;
        let mut now = fixture.native.context.native_time();
        let nonce = if fault == "nonce" {
            SessionNonce::generate()
        } else {
            fixture.native.nonce
        };
        match fault {
            "day" => now += 86400,
            "history" => {
                cache.pop_front();
            }
            "list" => {
                let mut value = fixture.native.cache[4].data.clone().unwrap();
                value["coin_times"] = json!(999);
                cache.push_back(crate::dispatch_execute::tests::packet(
                    &fixture.native.codec,
                    23800,
                    value,
                    7,
                ));
                cursor = 7;
            }
            "inventory" => {
                cache.push_back(crate::dispatch_execute::tests::packet(
                    &fixture.native.codec,
                    10504,
                    json!({"item_list":[]}),
                    7,
                ));
                cursor = 7;
            }
            _ => {}
        }
        let mut checked = handoff.recheck_attempted_after_queue().unwrap();
        assert!(
            checked
                .observe_structural_window(&fixture.native.codec, nonce, &cache, cursor, now)
                .is_err(),
            "{fault}"
        );
        assert_eq!(state(&permit).0, "attempted");
    }
}

#[test]
fn source_role_or_action_tampering_on_another_role_cannot_hide_a_new_receipt_row() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let permit = fixture.reserve();
    let db = storage::fixture_connection(fixture.selection.journal_path());
    db.execute(
        "UPDATE dispatch_claim_receipts_v1 SET role_key=?",
        ["a".repeat(64)],
    )
    .unwrap();
    assert!(fixture
        .journal()
        .database(|db| storage::role_fence(db, &permit.receipt.role_key, None))
        .is_err());
    assert!(fixture
        .journal()
        .reserve_dispatch_mutation(fixture.execution_fixture())
        .is_err());
}

#[test]
fn downgrading_kind_and_role_together_does_not_bypass_the_future_old_claim_hook() {
    for replacement in [
        json!({"kind":"dispatch-claim-original"}),
        json!({"kind":"dispatch-claim-original","quote":{},"role":{},
            "identity":"a".repeat(64),"admission":{},"scope":{}}),
    ] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let permit = fixture.reserve();
        let db = storage::fixture_connection(fixture.selection.journal_path());
        db.execute(
            "UPDATE dispatch_claim_receipts_v1 SET role_key=?,before_json=?",
            ["a".repeat(64), serde_json::to_string(&replacement).unwrap()],
        )
        .unwrap();
        let unchanged = state(&permit);
        assert!(fixture
            .journal()
            .database(|db| {
                super::super::clear(db, &permit.receipt.role_key)?;
                validate_existing_mutations(db, &permit.receipt.role_key, None)
            })
            .is_err());
        assert!(fixture
            .journal()
            .reserve_dispatch_mutation(fixture.execution_fixture())
            .is_err());
        assert_eq!(state(&permit), unchanged);
    }
}

#[test]
fn after_sql_window_is_only_structural_and_cannot_fabricate_an_actor_drain() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let mut handoff = permit.handoff().unwrap();
    let mut checked = handoff.recheck_attempted_after_queue().unwrap();
    assert!(handoff.recheck_attempted_after_queue().is_err());
    let observed = checked
        .observe_structural_window(
            &fixture.native.codec,
            fixture.native.nonce,
            &fixture.native.cache,
            6,
            fixture.native.context.native_time(),
        )
        .unwrap();
    assert_eq!(observed.evidence()["originalActorDrainEstablished"], false);
    assert_eq!(observed.evidence()["grantsWireAuthority"], false);
    assert!(matches!(observed.require_actor_drain(),
        Err(ReceiptError::Prerequisite(missing))
            if missing == [MissingFact::OriginalActorPostSqlDrain]));
    assert!(checked
        .observe_structural_window(
            &fixture.native.codec,
            fixture.native.nonce,
            &fixture.native.cache,
            6,
            fixture.native.context.native_time()
        )
        .is_err());
    assert_eq!(state(&permit).0, "attempted");
}

#[test]
fn input_arriving_during_sql_wait_must_be_observed_after_the_sql_stage_not_before_it() {
    for changed in ["role", "inventory", "day"] {
        let mut fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        permit.prepare().unwrap();
        let mut handoff = permit.handoff().unwrap();
        let mut db = storage::fixture_connection(fixture.selection.journal_path());
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let (started, ready) = mpsc::channel();
        let worker = thread::spawn(move || {
            started.send(()).unwrap();
            handoff.recheck_attempted_after_queue()
        });
        ready.recv().unwrap();
        thread::sleep(Duration::from_millis(75));
        let mut native_time = fixture.native.context.native_time();
        match changed {
            "role" => {
                let mut role = fixture.native.cache[0].data.clone().unwrap();
                role["rid"] = json!(8);
                fixture
                    .native
                    .cache
                    .push_back(crate::dispatch_execute::tests::packet(
                        &fixture.native.codec,
                        10301,
                        role,
                        7,
                    ));
            }
            "inventory" => {
                fixture
                    .native
                    .cache
                    .push_back(crate::dispatch_execute::tests::packet(
                        &fixture.native.codec,
                        10504,
                        json!({"item_list":[]}),
                        7,
                    ));
            }
            "day" => native_time += 86400,
            _ => unreachable!(),
        }
        tx.commit().unwrap();
        let mut checked = worker.join().unwrap().unwrap();
        // This models fresh input AFTER SQL, not a real original-Actor/socket drain proof.
        let cursor = fixture.native.cache.back().unwrap().sequence;
        assert!(
            checked
                .observe_structural_window(
                    &fixture.native.codec,
                    fixture.native.nonce,
                    &fixture.native.cache,
                    cursor,
                    native_time
                )
                .is_err(),
            "{changed}"
        );
        assert_eq!(state(&permit).0, "attempted");
    }
}

#[test]
fn raw_full_plan_copy_and_ticket_hint_do_not_supply_actor_money_or_inventory_proof() {
    for kind in [ActionKind::TicketRefresh, ActionKind::DiamondRefresh30] {
        let fixture = Fixture::new(kind);
        let mut value = fixture.prerequisite().evidence();
        value["missing"] = json!([]);
        value["grantsWireAuthority"] = json!(true);
        value["before"]["native"]["ticket_count_hint"] = json!(999999);
        assert!(fixture
            .prerequisite()
            .missing()
            .contains(&MissingFact::ProtocolCompleteOrdinaryBag));
        assert!(fixture.prerequisite().require_execution().is_err());
        assert!(!fixture.selection.journal_path().exists());
    }
}
