use super::*;
use crate::care::planner::finish::tests::{fixture_completion, fixture_plan, fixtures};

thread_local! {
    static DECODED_EVENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
pub(super) fn event_decoded() {
    DECODED_EVENTS.with(|count| count.set(count.get() + 1));
}
fn decoded_events() -> usize {
    DECODED_EVENTS.with(|count| count.replace(0))
}

fn target(folder: &tempfile::TempDir) -> Store {
    Store::new(folder.path().join("caretaker.protected")).unwrap()
}
fn seed(store: &Store, document: &Document) -> Vec<u8> {
    let raw = protect(document).unwrap().into_bytes();
    fs::write(&store.path, &raw).unwrap();
    raw
}
fn bytes(store: &Store) -> Vec<(String, Vec<u8>)> {
    [store.path.clone(), database_path(store), anchor_path(store)]
        .into_iter()
        .filter_map(|path| {
            fs::read(&path)
                .ok()
                .map(|raw| (path.file_name().unwrap().to_str().unwrap().into(), raw))
        })
        .collect()
}
fn event_rows(store: &Store) -> Vec<(u64, String)> {
    let db = open(store, false).unwrap();
    let mut query = db
        .prepare("SELECT sequence,protected FROM caretaker_events ORDER BY sequence")
        .unwrap();
    query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap()
}
pub(in crate::care::runtime_store) fn rewrite_recovery_event(store: &Store, fault: &str) {
    let mut db = open(store, true).unwrap();
    let tx = db.transaction().unwrap();
    let encoded: String = tx
        .query_row(
            "SELECT protected FROM caretaker_head WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut head: Head = unprotect(&encoded).unwrap();
    let encoded: String = tx
        .query_row(
            "SELECT protected FROM caretaker_events WHERE sequence=?",
            [head.sequence],
            |row| row.get(0),
        )
        .unwrap();
    let event: Event = unprotect(&encoded).unwrap();
    let mut raw = json!(event);
    assert_eq!(raw["payload"]["value"]["kind"], "read_recovered");
    let proof = &mut raw["payload"]["value"]["value"];
    match fault {
        "null" => proof["monitor"] = Value::Null,
        "energy" => proof["observed"]["energy"] = json!(700),
        "time" => proof["observed"]["server_now"] = json!(0),
        "command" => proof["monitor"]["queries"][1]["command"] = json!(23802),
        "role" => proof["monitor"]["role"]["rid"] = json!(999),
        "queries" => proof["monitor"]["queries"][1]["responses"] = json!([]),
        "pool" => proof["monitor"]["pendingEnergy"] = json!(123456),
        "disabled" => {
            let stop = Event {
                identity: head.identity.clone(),
                sequence: head.sequence,
                previous: event.previous.clone(),
                payload: Payload::Change(Change::Enabled(false)),
            };
            let encoded = protect(&stop).unwrap();
            let hash = event_hash(head.sequence, &stop.previous, &encoded);
            tx.execute(
                "UPDATE caretaker_events SET hash=?,protected=? WHERE sequence=?",
                params![hash, encoded, head.sequence],
            )
            .unwrap();
            head.sequence += 1;
            raw["sequence"] = json!(head.sequence);
            raw["previous"] = json!(hash);
        }
        _ => panic!("unknown recovery corruption"),
    }
    let encoded = protect(&raw).unwrap();
    let previous = raw["previous"].as_str().unwrap();
    head.hash = event_hash(head.sequence, previous, &encoded);
    tx.execute(
        "INSERT OR REPLACE INTO caretaker_events VALUES (?,?,?,?)",
        params![head.sequence, previous, head.hash, encoded],
    )
    .unwrap();
    tx.execute(
        "UPDATE caretaker_head SET protected=?",
        [protect(&head).unwrap()],
    )
    .unwrap();
    tx.commit().unwrap();
}
pub(in crate::care::runtime_store) fn legacy_history(store: &Store) -> Value {
    let mut current = load(store).unwrap().document;
    let mut settled = Vec::new();
    let mut state = None;
    for (_, encoded) in event_rows(store) {
        let event: Event = unprotect(&encoded).unwrap();
        match event.payload {
            Payload::Original => {
                let raw = store.read().unwrap();
                let original = Store::decode(raw.as_deref().map(Vec::as_slice)).unwrap();
                settled.extend(original.history.clone());
                settled.extend(original.settled.clone());
                state = Some(original);
            }
            Payload::Change(change) => {
                let finish = matches!(change, Change::Finish(_));
                let after = change.apply(state.as_ref().unwrap()).unwrap();
                if finish {
                    settled.push(after.settled.as_ref().unwrap().clone());
                }
                state = Some(after);
            }
        }
    }
    if current.settled.is_some() {
        settled.pop();
    }
    current.history = settled;
    current.checked().unwrap();
    serde_json::to_value(current).unwrap()
}
fn original_case() -> (Value, Document, Plan) {
    let all = fixtures();
    let case = all["cases"][0].clone();
    let (before, plan, _) = fixture_plan(&case);
    let doc = Document {
        state: before.value().clone(),
        ..Document::empty()
    };
    (case, doc, plan)
}

#[test]
fn caretaker_history_reads_legacy_and_all_verified_events_without_writing() {
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    let mut query = history::Query {
        offset: 0, limit: 20, search: String::new(), issues_only: false, date_from: None, date_to: None,
    };
    assert_eq!(store.history(&query).unwrap().total, 0);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);

    let cases = fixtures();
    let case = cases["cases"].as_array().unwrap().iter()
        .find(|case| case["name"] == "maintenance-confirmed").unwrap();
    let (before, first, _) = fixture_plan(case);
    let witness = first.witness().unwrap().clone();
    let legacy = Pending {
        id: uuid::Uuid::new_v4().to_string(),
        before: before.value().clone(),
        witness: witness.clone(),
    };
    let initial = Document { state: before.value().clone(), ..Document::empty() };
    let reserved = Change::Reserve(legacy.clone()).apply(&initial).unwrap();
    let report = |plan: &Plan, at| fixture_completion(
        plan, &json!({"maintenance":{"ok":true,"gold":0},"detail":"confirmed fixture; Authorization: Bearer fixture-private-value"}), at,
    );
    let settled = Change::Finish(report(&first, witness.at)).apply(&reserved).unwrap();
    let original = seed(&store, &settled);
    assert_eq!(store.history(&query).unwrap().rows[0].reservation_id, legacy.id);
    assert!(!database_path(&store).exists());

    let state = store.snapshot().unwrap();
    let at = witness.at + 900;
    let plan = state.plan(&witness.accounts, &witness.settings, at).unwrap().unwrap();
    let run = store.reserve(state.revision.as_deref(), &plan).unwrap();
    let state = store.finish_tracked(
        Some(run.revision()), &run, report(&plan, at), &"a".repeat(64),
    ).unwrap();
    let next = at + 900;
    let plan = state.plan(&witness.accounts, &witness.settings, next).unwrap().unwrap();
    let pending = store.reserve(state.revision.as_deref(), &plan).unwrap();
    let artifacts = bytes(&store);
    let page = store.history(&query).unwrap();
    let roles = witness.accounts.len();
    assert_eq!(roles, 2);
    assert_eq!(page.total, 3 * roles);
    assert_eq!(page.rows[0].reservation_id, pending.id());
    assert_eq!(page.rows[0].state, "pending");
    assert_eq!(page.rows[roles].reservation_id, run.id());
    assert_eq!(page.rows[roles].state, "confirmed");
    assert!(page.rows[roles].reason.contains("confirmed fixture"));
    assert!(!page.rows[roles].reason.contains("fixture-private-value"));
    assert_eq!(page.rows[2 * roles].reservation_id, legacy.id);
    assert_eq!(&page.rows[0].account, &witness.accounts[0].account);
    assert_eq!(page.rows[0].role, *witness.accounts[0].primary_role.as_ref().unwrap());
    assert_ne!(page.rows[0].role, page.rows[1].role);

    query.offset = roles;
    query.limit = 1;
    assert_eq!(store.history(&query).unwrap().rows[0].reservation_id, run.id());
    query.offset = 0;
    query.issues_only = true;
    query.search = pending.id().to_uppercase();
    assert_eq!(store.history(&query).unwrap().total, roles);
    query.date_to = Some("2000-01-01".into());
    assert_eq!(store.history(&query).unwrap().total, 0);
    query.date_from = Some("not a date".into());
    assert!(store.history(&query).is_err());
    assert_eq!(bytes(&store), artifacts);
    assert_eq!(fs::read(&store.path).unwrap(), original);

    let db = open(&store, true).unwrap();
    db.execute("UPDATE caretaker_events SET hash='broken' WHERE sequence=1", []).unwrap();
    drop(db);
    query.date_from = None;
    assert!(store.history(&query).is_err());
}

#[test]
fn journal23_migration_preserves_exact_original_bytes_and_pending_across_restart() {
    let (_, original, plan) = original_case();
    for reserved in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let store = target(&folder);
        let document = if reserved {
            Change::Reserve(Pending {
                id: uuid::Uuid::new_v4().to_string(),
                before: original.state.clone(),
                witness: plan.witness().unwrap().clone(),
            })
            .apply(&original)
            .unwrap()
        } else {
            original.clone()
        };
        let raw = seed(&store, &document);
        let loaded = store.snapshot().unwrap();
        assert!(!database_path(&store).exists());
        let migrated = store
            .set_enabled(loaded.revision.as_deref(), false)
            .unwrap();
        assert!(database_path(&store).exists() && anchor_path(&store).exists());
        assert_eq!(fs::read(&store.path).unwrap(), raw);
        assert_eq!(migrated.pending_id.is_some(), reserved);
        let before = bytes(&store);
        let reopened = target(&folder).snapshot().unwrap();
        assert_eq!(reopened.revision, migrated.revision);
        assert_eq!(
            bytes(&store),
            before,
            "ordinary reads cannot alter the journal"
        );
        fs::write(&store.path, b"changed original").unwrap();
        assert!(store.snapshot().is_err());
        assert!(store
            .set_enabled(migrated.revision.as_deref(), true)
            .is_err());
        assert_eq!(fs::read(&store.path).unwrap(), b"changed original");
    }
}

#[test]
fn journal23_near_limit_legacy_migrates_without_reencrypting_the_entire_original() {
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    let mut original = Document::empty();
    let mut padding = MAX_BYTES * 3 / 4;
    let encoded = loop {
        original.state["opaque"] = json!("x".repeat(padding));
        let encoded = crate::credentials::protect(&serde_json::to_vec(&original).unwrap()).unwrap();
        if encoded.len() <= MAX_BYTES {
            assert!(encoded.len() > MAX_BYTES - 96);
            break encoded;
        }
        padding -= (encoded.len() - (MAX_BYTES - 32)).div_ceil(4) * 3;
    };
    fs::write(&store.path, &encoded).unwrap();
    let state = store.snapshot().unwrap();
    let migrated = store.set_enabled(state.revision.as_deref(), true).unwrap();
    assert_eq!(migrated.ledger.value()["opaque"], original.state["opaque"]);
    assert_eq!(fs::read(&store.path).unwrap(), encoded.as_bytes());
    assert!(event_rows(&store)
        .iter()
        .all(|(_, encoded)| encoded.len() < 2048));
    assert_eq!(
        target(&folder).snapshot().unwrap().revision,
        migrated.revision
    );
}

#[test]
fn journal23_verified_prefix_still_hashes_history_but_only_decodes_new_events() {
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    let state = store.set_enabled(None, true).unwrap();
    decoded_events();
    assert_eq!(store.snapshot().unwrap().revision, state.revision);
    assert_eq!(decoded_events(), 2);
    store.clone().snapshot().unwrap();
    assert_eq!(decoded_events(), 0);
    let external = target(&folder);
    let state = external.snapshot().unwrap();
    assert_eq!(
        decoded_events(),
        2,
        "a new Store must validate its entire history"
    );
    let changed = external
        .set_enabled(state.revision.as_deref(), false)
        .unwrap();
    assert_eq!(decoded_events(), 0);
    assert_eq!(store.snapshot().unwrap().revision, changed.revision);
    assert_eq!(
        decoded_events(),
        1,
        "an external append must be semantically replayed"
    );
    assert_eq!(
        store
            .verified
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .head
            .sequence,
        2
    );
}

#[test]
fn journal23_cached_history_rewrite_or_rollback_cannot_replace_verified_state() {
    for fault in ["rewrite-prefix", "rollback"] {
        let folder = tempfile::tempdir().unwrap();
        let store = target(&folder);
        let state = store.set_enabled(None, true).unwrap();
        let old = fs::read(database_path(&store)).unwrap();
        store.set_enabled(state.revision.as_deref(), false).unwrap();
        store.snapshot().unwrap();
        if fault == "rollback" {
            fs::write(database_path(&store), old).unwrap();
        } else {
            let events = event_rows(&store);
            let mut db = open(&store, true).unwrap();
            let tx = db.transaction().unwrap();
            let mut previous = GENESIS.to_string();
            let mut identity = None;
            for (sequence, encoded) in events {
                let mut event: Event = unprotect(&encoded).unwrap();
                event.previous = previous.clone();
                if sequence == 1 {
                    event.payload = Payload::Change(Change::Enabled(false));
                }
                let encoded = protect(&event).unwrap();
                let hash = event_hash(sequence, &previous, &encoded);
                tx.execute(
                    "UPDATE caretaker_events SET previous=?,hash=?,protected=? WHERE sequence=?",
                    params![previous, hash, encoded, sequence],
                )
                .unwrap();
                previous = hash;
                identity = Some(event.identity);
            }
            tx.execute(
                "UPDATE caretaker_head SET protected=?",
                [protect(&Head {
                    identity: identity.unwrap(),
                    sequence: 2,
                    hash: previous,
                })
                .unwrap()],
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let corrupted = bytes(&store);
        assert!(store.snapshot().is_err(), "{fault}");
        assert!(store.set_enabled(None, true).is_err(), "{fault}");
        assert_eq!(bytes(&store), corrupted);
    }
}

#[test]
fn journal23_missing_corrupt_or_reordered_log_never_falls_back_to_original_settings() {
    for fault in [
        "delete-db",
        "truncate-db",
        "delete-row",
        "duplicate-row",
        "ciphertext",
        "head",
        "anchor",
        "delete-anchor",
    ] {
        let (_, original, _) = original_case();
        let folder = tempfile::tempdir().unwrap();
        let store = target(&folder);
        let raw = seed(&store, &original);
        let mut state = store.snapshot().unwrap();
        state = store.set_enabled(state.revision.as_deref(), false).unwrap();
        store.set_enabled(state.revision.as_deref(), true).unwrap();
        match fault {
            "delete-db" => fs::remove_file(database_path(&store)).unwrap(),
            "truncate-db" => fs::write(database_path(&store), b"not a database").unwrap(),
            "anchor" => fs::write(anchor_path(&store), b"corrupt anchor").unwrap(),
            "delete-anchor" => fs::remove_file(anchor_path(&store)).unwrap(),
            other => {
                let db = open(&store, true).unwrap();
                match other {
                    "delete-row" => {
                        db.execute("DELETE FROM caretaker_events WHERE sequence=1", [])
                            .unwrap();
                    }
                    "duplicate-row" => {
                        db.execute("INSERT INTO caretaker_events SELECT 3,previous,hash,protected FROM caretaker_events WHERE sequence=1", []).unwrap();
                    }
                    "ciphertext" => {
                        db.execute(
                            "UPDATE caretaker_events SET protected='corrupt' WHERE sequence=1",
                            [],
                        )
                        .unwrap();
                    }
                    _ => {
                        db.execute("UPDATE caretaker_head SET protected='corrupt'", [])
                            .unwrap();
                    }
                }
            }
        }
        let corrupted = bytes(&store);
        assert!(store.snapshot().is_err(), "{fault}");
        assert!(store.set_enabled(None, true).is_err(), "{fault}");
        assert_eq!(bytes(&store), corrupted, "{fault}");
        assert_eq!(fs::read(&store.path).unwrap(), raw);
    }
}

#[test]
fn journal23_semantically_invalid_event_is_refused_even_with_reencoded_chain_and_head() {
    let (_, original, plan) = original_case();
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    seed(&store, &original);
    let state = store.snapshot().unwrap();
    store.reserve(state.revision.as_deref(), &plan).unwrap();
    let db = open(&store, true).unwrap();
    let encoded: String = db
        .query_row(
            "SELECT protected FROM caretaker_events WHERE sequence=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut event: Event = unprotect(&encoded).unwrap();
    let Payload::Change(Change::Reserve(pending)) = &mut event.payload else {
        panic!()
    };
    pending.before["enabled"] = json!(false);
    let encoded = protect(&event).unwrap();
    let hash = event_hash(1, &event.previous, &encoded);
    db.execute(
        "UPDATE caretaker_events SET hash=?,protected=? WHERE sequence=1",
        params![hash, encoded],
    )
    .unwrap();
    db.execute(
        "UPDATE caretaker_head SET protected=?",
        [protect(&Head {
            identity: event.identity,
            sequence: 1,
            hash,
        })
        .unwrap()],
    )
    .unwrap();
    drop(db);
    let before = bytes(&store);
    let replay = store.snapshot();
    assert!(
        replay.is_err(),
        "the reserved before state must equal the preceding event state"
    );
    assert_eq!(bytes(&store), before);
}

#[test]
fn journal23_reusing_a_completed_reservation_id_is_refused_across_events() {
    let all = fixtures();
    let case = &all["cases"][0];
    let (before, first, _) = fixture_plan(case);
    let witness = first.witness().unwrap().clone();
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    seed(
        &store,
        &Document {
            state: before.value().clone(),
            ..Document::empty()
        },
    );
    let state = store.snapshot().unwrap();
    let reservation = store.reserve(state.revision.as_deref(), &first).unwrap();
    let state = store
        .finish(
            Some(reservation.revision()),
            &reservation,
            fixture_completion(&first, &case["result"], witness.at),
        )
        .unwrap();
    let next = state
        .plan(&witness.accounts, &witness.settings, witness.at + 900)
        .unwrap()
        .unwrap();
    store.reserve(state.revision.as_deref(), &next).unwrap();
    let db = open(&store, true).unwrap();
    let encoded: String = db
        .query_row(
            "SELECT protected FROM caretaker_events WHERE sequence=3",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut event: Event = unprotect(&encoded).unwrap();
    let Payload::Change(Change::Reserve(pending)) = &mut event.payload else {
        panic!()
    };
    pending.id = reservation.id().into();
    let encoded = protect(&event).unwrap();
    let hash = event_hash(event.sequence, &event.previous, &encoded);
    db.execute(
        "UPDATE caretaker_events SET hash=?,protected=? WHERE sequence=3",
        params![hash, encoded],
    )
    .unwrap();
    db.execute(
        "UPDATE caretaker_head SET protected=?",
        [protect(&Head {
            identity: event.identity,
            sequence: 3,
            hash,
        })
        .unwrap()],
    )
    .unwrap();
    drop(db);
    let before = bytes(&store);
    assert!(store.snapshot().is_err());
    assert_eq!(bytes(&store), before);
}

#[test]
fn journal23_oversized_change_does_not_publish_a_migration_or_change_revision() {
    let all = fixtures();
    let case = all["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "maintenance-confirmed")
        .unwrap();
    let (before, plan, _) = fixture_plan(case);
    let document = Document {
        state: before.value().clone(),
        ..Document::empty()
    };
    let reserved = Change::Reserve(Pending {
        id: uuid::Uuid::new_v4().to_string(),
        before: document.state.clone(),
        witness: plan.witness().unwrap().clone(),
    })
    .apply(&document)
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    seed(&store, &reserved);
    let old = bytes(&store);
    let loaded = load(&store).unwrap();
    let expected_revision = loaded.revision.clone();
    let change = Change::Finish(fixture_completion(
        &plan,
        &json!({"maintenance":{"ok":true,"gold":0,"opaque":"x".repeat(MAX_BYTES)}}),
        plan.witness().unwrap().at,
    ));
    assert!(append(&store, loaded, change).is_err());
    assert_eq!(bytes(&store), old);
    assert_eq!(load(&store).unwrap().revision, expected_revision);
}

#[test]
fn journal23_unanchored_committed_genesis_recovers_without_overwriting_original() {
    let (_, original, _) = original_case();
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    let raw = seed(&store, &original);
    let old = load(&store).unwrap();
    let (head, encoded) = genesis(&store, &old).unwrap();
    initialize(&store, &head, &encoded).unwrap();
    fs::remove_file(anchor_path(&store)).unwrap();
    let snapshot = store.snapshot().unwrap();
    assert_eq!(snapshot.ledger.value(), &original.state);
    assert!(
        !anchor_path(&store).exists(),
        "snapshot is not an initializer"
    );
    store
        .set_enabled(snapshot.revision.as_deref(), false)
        .unwrap();
    assert!(anchor_path(&store).exists());
    assert_eq!(fs::read(&store.path).unwrap(), raw);
}

pub(super) fn before_head(tx: &rusqlite::Transaction<'_>) {
    if std::env::var_os("NVSHEN_CARE_JOURNAL_ABORT").is_some() {
        tx.cache_flush().unwrap();
        std::process::exit(77);
    }
}
#[test]
fn journal23_abort_helper() {
    let Some(folder) = std::env::var_os("NVSHEN_CARE_JOURNAL_ABORT") else {
        return;
    };
    let store = Store::new(PathBuf::from(folder).join("caretaker.protected")).unwrap();
    let state = store.snapshot().unwrap();
    let _ = store.set_enabled(state.revision.as_deref(), false);
    panic!("the test process must exit between the event insert and head update");
}

#[test]
fn journal23_process_exit_between_append_and_head_rolls_back_without_replay() {
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    let state = store.set_enabled(None, true).unwrap();
    let rows = event_rows(&store);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "care::runtime_store::journal::tests::journal23_abort_helper",
            "--test-threads=1",
        ])
        .env("NVSHEN_CARE_JOURNAL_ABORT", folder.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(77));
    let rollback = database_path(&store).with_file_name("caretaker-events.sqlite3-journal");
    let rollback_bytes = fs::read(&rollback).expect("a hot rollback journal must reach disk");
    assert_eq!(
        &rollback_bytes[..8],
        &[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]
    );
    let reopened = target(&folder).snapshot().unwrap();
    assert_eq!(reopened.revision, state.revision);
    assert_eq!(reopened.ledger.value()["enabled"], true);
    assert_eq!(event_rows(&store), rows);
    store
        .set_enabled(reopened.revision.as_deref(), false)
        .unwrap();
    assert_eq!(event_rows(&store).len(), rows.len() + 1);
}

#[test]
fn journal23_many_cycles_exceed_old_file_limit_without_dropping_history_or_growing_current_document(
) {
    let cases = fixtures();
    let case = cases["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "maintenance-confirmed")
        .unwrap();
    let (before, first, _) = fixture_plan(case);
    let witness = first.witness().unwrap().clone();
    let folder = tempfile::tempdir().unwrap();
    let store = target(&folder);
    let original = Document {
        state: before.value().clone(),
        ..Document::empty()
    };
    let raw = seed(&store, &original);
    let padding = (0u64..6000)
        .map(|i| revision(&i.to_be_bytes()))
        .collect::<String>();
    let mut state = store.snapshot().unwrap();
    for index in 0..24 {
        let at = witness.at + index * 900;
        let plan = state
            .plan(&witness.accounts, &witness.settings, at)
            .unwrap()
            .unwrap();
        let reservation = store.reserve(state.revision.as_deref(), &plan).unwrap();
        state = store
            .finish(
                Some(reservation.revision()),
                &reservation,
                fixture_completion(
                    &plan,
                    &json!({"maintenance":{"ok":true,"gold":0,"opaque":padding}}),
                    at,
                ),
            )
            .unwrap();
        let current = load(&store).unwrap().document;
        assert!(current.history.is_empty());
        assert!(serde_json::to_vec(&current).unwrap().len() < MAX_BYTES);
    }
    let events = event_rows(&store);
    assert_eq!(events.len(), 49);
    let total: usize = events.iter().map(|(_, encoded)| encoded.len()).sum();
    assert!(
        total > MAX_BYTES * 2,
        "history should exceed the old single-file bound: {total}"
    );
    assert_eq!(fs::read(&store.path).unwrap(), raw);
    let reopened = target(&folder).snapshot().unwrap();
    assert_eq!(reopened.ledger.value(), state.ledger.value());
    assert_eq!(event_rows(&store), events);
}
