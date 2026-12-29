use super::*;
use crate::{
    dispatch_execute::{tests::Fixture as NativeFixture, Next, OrderList},
    dispatch_plan::Entry,
    economic_callers::dispatch_plan::receipts::fixture::{self, Input},
    run_scope::{Constraints, NativeClock, RunScope},
};
use std::fs;

pub(super) struct Fixture {
    pub(super) input: Input,
    pub(super) native: NativeFixture,
    pub(super) selection: ReceiptSelection,
    pub(super) wire: WireBinding,
}
impl Fixture {
    pub(super) fn new(kind: ActionKind) -> Self {
        Self::entry(kind, Entry::Manual)
    }
    pub(super) fn entry(kind: ActionKind, entry: Entry) -> Self {
        let input = fixture::imported(
            json!({
                "max_orders":100,"auto_refresh":true,"stop_on_coin":false,"unlimited":true,
                "opaque":{"zero":0,"false":false,"null":null}
            }),
            entry,
        );
        let native = if kind == ActionKind::Assignment {
            NativeFixture::assignment(0)
        } else {
            NativeFixture::refresh(if kind == ActionKind::FreeRefresh {
                0
            } else {
                2
            })
        };
        let tickets = u32::from(kind == ActionKind::TicketRefresh);
        let plan = input.saved.plan();
        let Next::Action(draft) = Draft::next(
            plan,
            &plan.remaining(),
            &native.context,
            &native.rules,
            tickets,
        )
        .unwrap() else {
            panic!("Expected a saved-plan action fixture");
        };
        assert_eq!(draft.kind(), kind);
        let selection = input.saved.receipt_selection(&draft).unwrap();
        let scope = RunScope::synthetic(
            native.context.role(),
            native.context.native_time(),
            native.nonce,
        )
        .unwrap();
        let clock = NativeClock::from_packet(&native.codec, &native.cache[5]);
        let guard = scope
            .check(
                &native.codec,
                native.nonce,
                Some(&native.cache[0]),
                Some(&clock),
                0,
                &Constraints::role_day(),
            )
            .unwrap();
        let wire = WireBinding::capture(&draft, &guard).unwrap();
        Self {
            input,
            native,
            selection,
            wire,
        }
    }
    pub(super) fn prerequisite(&self) -> Prerequisite {
        Prerequisite::capture(&self.selection, &self.wire).unwrap()
    }
    // Test-only state-machine fixture, NOT an original actor admission.
    pub(super) fn execution_fixture(&self) -> Execution {
        Execution {
            original: Arc::new(self.prerequisite()),
        }
    }
    pub(super) fn journal(&self) -> Journal {
        Journal::new(self.selection.journal_path())
    }
    pub(super) fn reserve(&self) -> MutationPermit {
        self.journal()
            .reserve_dispatch_mutation(self.execution_fixture())
            .unwrap()
    }
    pub(super) fn no_money_or_statistics(&self) {
        assert!(!self
            .input
            .source
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
        assert!(!self
            .input
            .destination
            .path()
            .join("run-history-v1.sqlite3")
            .exists());
    }
}

pub(super) fn state(permit: &MutationPermit) -> (String, String, Option<String>) {
    storage::fixture_connection(&permit.receipt.journal.path)
        .query_row(
            "SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1 WHERE id=?",
            [&permit.receipt.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}
pub(super) fn old_claim(
    journal: &Journal,
    role: &str,
    identity: &str,
    state: &str,
    day: i64,
) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let native = day * 86400 - 28800 + 100;
    let order_end = u32::try_from(native - 1).unwrap();
    let before = json!({
        "kind":"dispatch-claim-original",
        "quote":{"command":23800,"sequence":5,"state":{
            "free_times":2,"coin_times":3,"order_list":[{
                "order_id":700,"order_bid":10205,"status":3,"end_time":order_end,
                "assign_ids":[{"partner_id":1}]
            }]
        }},
        "role":{"rid":7,"srv_id":"ns_300","name":"Old claim row fixture"},
        "identity":identity,
        "admission":{"settingsRevision":"a".repeat(64),"sourceSha256":"b".repeat(64),
            "entry":"DispatchOnly","originalRow":{"claim_only":true}},
        "scope":{"kind":"native-send-scope","sessionPinned":true,
            "rid":7,"server":"ns_300","name":"Old claim row fixture",
            "serviceDay":day,"serverTime":native,"startedServerTime":native,
            "roleSequence":1,"roleBodySha256":"c".repeat(64),"clockSequence":6,
            "activityEpoch":0,"checkedElapsedMillis":0,"remainingMillis":null}
    });
    let cycle = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(role, vec![(700u32, 10205u32, order_end)])).unwrap())
    );
    journal
        .database(|db| {
            storage::schema(db, true)?;
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO dispatch_claim_receipts_v1 VALUES (?,?,?,?,?,?,?,NULL,?,?)",
                params![
                    id,
                    role,
                    identity,
                    cycle,
                    day,
                    state,
                    serde_json::to_string(&before).unwrap(),
                    now,
                    now
                ],
            )
            .map_err(|error| error.to_string())?;
            Ok(())
        })
        .unwrap();
    id
}

#[test]
fn structural_prerequisite_never_grants_execution_or_creates_a_receipt_database() {
    for kind in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        let fixture = Fixture::new(kind);
        let prerequisite = fixture.prerequisite();
        let missing = prerequisite.missing();
        assert!(missing.contains(&MissingFact::FullDispatchActorAdmission));
        assert!(missing.contains(&MissingFact::CurrentGenerationLease));
        assert!(missing.contains(&MissingFact::ActorRequestedContextAndList));
        assert!(missing.contains(&MissingFact::ProtocolCompleteOrdinaryBag));
        assert_eq!(
            missing.contains(&MissingFact::OriginalPaidDispatchDebit),
            kind == ActionKind::DiamondRefresh30
        );
        assert_eq!(prerequisite.evidence()["grantsWireAuthority"], false);
        assert!(matches!(
            prerequisite.require_execution(),
            Err(ReceiptError::Prerequisite(_))
        ));
        assert!(!fixture.selection.journal_path().exists());
        fixture.no_money_or_statistics();
    }
}

#[test]
fn four_immutable_actions_use_the_same_original_claim_table_and_keep_whole_sources() {
    let mut kinds = std::collections::BTreeSet::new();
    for kind in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        let fixture = Fixture::new(kind);
        let permit = fixture.reserve();
        let (state, raw, after) = state(&permit);
        assert_eq!(state, "reserved");
        assert!(after.is_none());
        let before: Before = serde_json::from_str(&raw).unwrap();
        before.validate().unwrap();
        assert_eq!(
            before.selection.plan["row"]["opaque"],
            json!({"zero":0,"false":false,"null":null})
        );
        assert_eq!(
            before.selection.settings["originalRow"]["opaque"],
            json!({"zero":0,"false":false,"null":null})
        );
        assert!(kinds.insert(serde_json::to_string(&before.action).unwrap()));
        let db = storage::fixture_connection(fixture.selection.journal_path());
        let dispatch_tables: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
             WHERE type='table' AND name LIKE 'dispatch%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(dispatch_tables, 1);
        fixture.no_money_or_statistics();
    }
    assert_eq!(kinds.len(), 4);
}

#[test]
fn durable_before_keeps_exact_source_bytes_and_the_entire_original_archive() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let permit = fixture.reserve();
    let before: Before = serde_json::from_str(&state(&permit).1).unwrap();
    for name in ["task_params.json", "unattended_settings.json"] {
        let retained: Vec<u8> =
            serde_json::from_value(before.selection.settings["rawSources"][name].clone()).unwrap();
        assert_eq!(
            retained,
            fs::read(fixture.input.source.path().join(name)).unwrap()
        );
        let document: Value = serde_json::from_slice(&retained).unwrap();
        assert_eq!(document, before.selection.settings["wholeArchive"][name]);
    }
    crate::settings::dispatch_plan::receipt_snapshot::validate_stored_capture(
        &before.selection.settings,
    )
    .unwrap();
    assert_eq!(before.native.plan(), &before.selection.plan);
    fixture.no_money_or_statistics();
}

#[test]
fn changed_source_bytes_whole_archive_and_importer_default_markers_are_not_adopted() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let before = fixture.prerequisite().before;
    for field in ["bytes", "archive", "default", "whole-profile"] {
        let mut changed = before.selection.settings.clone();
        match field {
            "bytes" => changed["rawSources"]["task_params.json"][0] = json!(32),
            "archive" => {
                changed["wholeArchive"]["task_params.json"]["unrelated"] = json!({"hidden":true})
            }
            "default" => changed["protectedRowIsImporterDefault"] = json!(true),
            "whole-profile" => changed["careDocument"]["spending"]["reserve"] = json!(999999),
            _ => unreachable!(),
        }
        assert!(
            crate::settings::dispatch_plan::receipt_snapshot::validate_stored_capture(&changed)
                .is_err(),
            "{field}"
        );
    }
}

#[test]
fn saved_selection_owner_and_exact_draft_arc_cannot_be_substituted_by_equal_values() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let saved = fixture
        .input
        .execution
        .saved_dispatch_manual("account", "gjx", fixture.native.context.role())
        .unwrap();
    assert_eq!(saved.plan(), fixture.input.saved.plan());
    let selected_again = saved.receipt_selection(fixture.selection.draft()).unwrap();
    assert!(!fixture.selection.same(&selected_again));
    assert!(fixture.selection.same(&fixture.selection.clone()));
    let permit = fixture.reserve();
    assert!(permit.same_selection(&fixture.selection));
    assert!(!permit.same_selection(&selected_again));
    let plan = fixture.input.saved.plan();
    let Next::Action(twin) = Draft::next(
        plan,
        &plan.remaining(),
        &fixture.native.context,
        &fixture.native.rules,
        0,
    )
    .unwrap() else {
        panic!("Expected assignment");
    };
    assert!(!twin.same(fixture.selection.draft()));
    let twin = fixture.input.saved.receipt_selection(&twin).unwrap();
    assert!(Prerequisite::capture(&twin, &fixture.wire).is_err());
}

#[test]
fn changed_whole_source_even_whitespace_invalidates_selection_before_reservation() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let path = fixture.input.source.path().join("task_params.json");
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b' ');
    fs::write(&path, bytes).unwrap();
    assert!(fixture.selection.recheck().is_err());
    assert!(Prerequisite::capture(&fixture.selection, &fixture.wire).is_err());
    assert!(!fixture.selection.journal_path().exists());
}

#[test]
fn manual_daily_and_maintenance_keep_distinct_saved_owners_and_original_rows() {
    for entry in [Entry::Manual, Entry::Daily, Entry::Maintenance] {
        let fixture = Fixture::entry(ActionKind::Assignment, entry);
        let permit = fixture.reserve();
        let before: Before = serde_json::from_str(&state(&permit).1).unwrap();
        assert_eq!(
            before.selection.plan["entry"],
            serde_json::to_value(entry).unwrap()
        );
        assert_eq!(before.selection.plan["row"]["max_orders"], 100);
        if entry == Entry::Daily {
            assert_eq!(before.selection.plan["remaining"]["assignments"], 3);
        }
        assert!(fixture
            .journal()
            .reserve_dispatch_mutation(fixture.execution_fixture())
            .is_err());
    }
}

#[test]
fn new_reserved_and_attempted_rows_are_visible_to_the_unchanged_old_claim_fence() {
    for prepared in [false, true] {
        let fixture = Fixture::new(ActionKind::Assignment);
        let mut permit = fixture.reserve();
        if prepared {
            permit.prepare().unwrap();
        }
        let journal = Journal::new(fixture.selection.journal_path());
        assert!(journal
            .database(|db| super::super::clear(db, &permit.receipt.role_key))
            .is_err());
        let old_day = permit.receipt.day;
        let later_day =
            crate::spending::server_day(fixture.native.context.native_time() + 86400).unwrap();
        assert!(later_day > old_day);
        drop(permit);
        assert!(journal
            .database(|db| super::super::clear(db, &fixture.prerequisite().before.role_key()?))
            .is_err());
        let row: (i64, String) = storage::fixture_connection(fixture.selection.journal_path())
            .query_row(
                "SELECT day,state FROM dispatch_claim_receipts_v1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            row,
            (
                old_day,
                if prepared { "attempted" } else { "reserved" }.into()
            )
        );
    }
}

#[test]
fn old_claim_pending_blocks_every_new_kind_across_another_account_identity_and_old_day() {
    for state in ["reserved", "attempted"] {
        for kind in [
            ActionKind::Assignment,
            ActionKind::FreeRefresh,
            ActionKind::TicketRefresh,
            ActionKind::DiamondRefresh30,
        ] {
            let fixture = Fixture::new(kind);
            let before = fixture.prerequisite().before;
            let other_identity =
                crate::spending::identity("other-owned-account", "gjx", 7, "ns_300").unwrap();
            assert_ne!(other_identity, before.selection.identity);
            let old_id = old_claim(
                &fixture.journal(),
                &before.role_key().unwrap(),
                &other_identity,
                state,
                before.native.day() - 1,
            );
            assert!(fixture
                .journal()
                .reserve_dispatch_mutation(fixture.execution_fixture())
                .is_err());
            let count: i64 = storage::fixture_connection(fixture.selection.journal_path())
                .query_row(
                    "SELECT COUNT(*) FROM dispatch_claim_receipts_v1 WHERE id=?",
                    [old_id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1);
            fixture.no_money_or_statistics();
        }
    }
}

#[test]
fn unhanded_cancellation_keeps_original_before_and_terminal_audit() {
    for prepared in [false, true] {
        let fixture = Fixture::new(ActionKind::TicketRefresh);
        let mut permit = fixture.reserve();
        let raw = state(&permit).1;
        if prepared {
            permit.prepare().unwrap();
        }
        permit.cancel_unhanded().unwrap();
        assert_eq!(state(&permit).0, "not_sent");
        assert_eq!(state(&permit).1, raw);
        assert_eq!(
            serde_json::from_str::<Value>(&state(&permit).2.unwrap()).unwrap(),
            json!({"kind":"UnhandedV1"})
        );
        assert!(permit.cancel_unhanded().is_err());
        assert!(permit.handoff().is_err());
        assert!(fixture
            .journal()
            .reserve_dispatch_mutation(fixture.execution_fixture())
            .is_ok());
        fixture.no_money_or_statistics();
    }
}

#[test]
fn preparing_and_handing_are_one_use_and_drop_never_clears_an_attempt() {
    let fixture = Fixture::new(ActionKind::DiamondRefresh30);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    assert!(permit.prepare().is_err());
    let _handoff = permit.handoff().unwrap();
    assert!(permit.handoff().is_err());
    assert!(permit.cancel_unhanded().is_err());
    let original = state(&permit).1;
    drop(permit);
    let reopened = Journal::new(fixture.selection.journal_path());
    assert!(reopened
        .database(|db| storage::role_fence(db, &fixture.prerequisite().before.role_key()?, None))
        .is_err());
    let row: (String, String, Option<String>) =
        storage::fixture_connection(fixture.selection.journal_path())
            .query_row(
                "SELECT state,before_json,after_json FROM dispatch_claim_receipts_v1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
    assert_eq!(row, ("attempted".into(), original, None));
    fixture.no_money_or_statistics();
}

#[test]
fn typed_before_wire_result_is_bound_to_the_exact_attempt_and_wire_lineage() {
    let fixture = Fixture::new(ActionKind::FreeRefresh);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let handoff = permit.handoff().unwrap();
    let foreign = ActorBeforeWire {
        original: Arc::clone(&handoff.original),
        receipt_id: "f".repeat(32),
        wire: handoff.wire.clone(),
        reason: "fixture actor before-wire branch".into(),
    };
    assert!(permit.actor_not_sent(foreign).is_err());
    assert_eq!(state(&permit).0, "attempted");
    let original = state(&permit).1;
    permit
        .actor_not_sent(ActorBeforeWire {
            original: Arc::clone(&handoff.original),
            receipt_id: handoff.receipt.id.clone(),
            wire: handoff.wire.clone(),
            reason: "fixture actor before-wire branch".into(),
        })
        .unwrap();
    assert_eq!(state(&permit).0, "not_sent");
    assert_eq!(state(&permit).1, original);
    assert!(permit
        .actor_not_sent(ActorBeforeWire {
            original: Arc::clone(&handoff.original),
            receipt_id: handoff.receipt.id.clone(),
            wire: handoff.wire.clone(),
            reason: "fixture actor before-wire branch".into(),
        })
        .is_err());
}

#[test]
fn rejected_ack_is_not_a_not_sent_branch_and_does_not_unlock_the_attempt() {
    let mut fixture = Fixture::new(ActionKind::Assignment);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let _handoff = permit.handoff().unwrap();
    let draft = fixture.selection.draft().clone();
    let _structural = fixture.native.append_result(&draft);
    let rejected = crate::dispatch_execute::tests::packet(
        &fixture.native.codec,
        23802,
        json!({"flag":0,"msg":"rejected"}),
        7,
    );
    fixture.native.cache[6] = rejected.clone();
    let after = OrderList::observe(
        &fixture.native.codec,
        fixture.native.nonce,
        &fixture.native.cache[7],
    )
    .unwrap();
    assert!(ListTransition::recognize(
        &draft,
        &fixture.native.codec,
        fixture.native.nonce,
        6,
        &rejected,
        &after,
        &fixture.native.cache,
        fixture.native.context.native_time(),
        &fixture.native.rules
    )
    .is_err());
    assert_eq!(state(&permit).0, "attempted");
    assert!(permit.cancel_unhanded().is_err());
    assert!(fixture
        .journal()
        .reserve_dispatch_mutation(fixture.execution_fixture())
        .is_err());
}

#[test]
fn native_known_assignment_survives_a_later_resource_and_statistics_gap() {
    let mut fixture = Fixture::new(ActionKind::Assignment);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let handoff = permit.handoff().unwrap();
    let list = fixture.native.append_result(fixture.selection.draft());
    let fact = ActorNativeList {
        original: Arc::clone(&handoff.original),
        receipt_id: handoff.receipt.id.clone(),
        wire: handoff.wire.clone(),
        list: list.clone(),
    };
    permit.note_native_list(&fact).unwrap();
    let before_failure = permit.native_knowledge();
    assert_eq!(before_failure.assignment_count(), 1);
    assert!(matches!(
        permit.require_terminal_settlement(ActorResourceSettlement {
            original: Arc::clone(&handoff.original),
            receipt_id: handoff.receipt.id.clone(),
            wire: handoff.wire.clone(),
            list,
        }),
        Err(ReceiptError::Prerequisite(_))
    ));
    assert_eq!(permit.native_knowledge().assignment_count(), 1);
    assert_eq!(before_failure.evidence()["receiptConfirmed"], false);
    assert_eq!(before_failure.evidence()["statisticsCommitted"], false);
    assert_eq!(state(&permit).0, "attempted");
    assert!(permit.note_native_list(&fact).is_err());
    fixture.no_money_or_statistics();
}

#[test]
fn native_known_assignment_is_retained_even_when_the_original_row_reread_fails() {
    let mut fixture = Fixture::new(ActionKind::Assignment);
    let mut permit = fixture.reserve();
    permit.prepare().unwrap();
    let handoff = permit.handoff().unwrap();
    let list = fixture.native.append_result(fixture.selection.draft());
    storage::fixture_connection(fixture.selection.journal_path())
        .execute(
            "UPDATE dispatch_claim_receipts_v1 SET state='broken' WHERE id=?",
            [&permit.receipt.id],
        )
        .unwrap();
    assert!(permit
        .note_native_list(&ActorNativeList {
            original: Arc::clone(&handoff.original),
            receipt_id: handoff.receipt.id.clone(),
            wire: handoff.wire.clone(),
            list,
        })
        .is_err());
    assert_eq!(permit.native_knowledge().assignment_count(), 1);
    assert_eq!(state(&permit).0, "broken");
    assert!(fixture
        .journal()
        .reserve_dispatch_mutation(fixture.execution_fixture())
        .is_err());
}

#[test]
fn semantic_cycle_does_not_reset_when_only_settings_or_selection_owners_change() {
    let fixture = Fixture::new(ActionKind::Assignment);
    let first = fixture.prerequisite().before;
    let mut second = first.clone();
    second.selection.plan["row"]["opaque"]["zero"] = json!(1);
    second.selection.settings["originalRow"]["opaque"]["zero"] = json!(1);
    // Only cycle comparison is made: this altered object is NOT a live admission.
    assert_eq!(first.cycle().unwrap(), second.cycle().unwrap());
    assert_ne!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
}

#[test]
fn no_rejected_or_confirmed_state_can_be_smuggled_in_as_a_resource_confirmation() {
    for terminal_state in ["confirmed", "rejected", "cancelled", "accounted"] {
        let fixture = Fixture::new(ActionKind::DiamondRefresh30);
        let permit = fixture.reserve();
        storage::fixture_connection(fixture.selection.journal_path())
            .execute(
                "UPDATE dispatch_claim_receipts_v1 SET state=?,after_json='{\"kind\":\"guessed\"}'",
                [terminal_state],
            )
            .unwrap();
        assert!(fixture
            .journal()
            .database(|db| storage::role_fence(db, &permit.receipt.role_key, None))
            .is_err());
        assert_eq!(state(&permit).0, terminal_state);
        fixture.no_money_or_statistics();
    }
}
