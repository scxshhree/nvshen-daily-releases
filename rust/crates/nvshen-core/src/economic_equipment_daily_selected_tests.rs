use super::*;
use crate::transport::equipment_daily_selected::tests::{check, Fault, Harness, Spec, NOW};

fn legacy_quote(root: u32) -> crate::economic::Quote {
    crate::economic::Quote::new(
        crate::economic::Action::EquipDaily {
            root: crate::economic::EquipmentRoot::from_product(root).unwrap(),
        },
        &crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        },
        NOW,
        crate::economic::Revisions::new(&"a".repeat(64), Some(&"b".repeat(64)), None).unwrap(),
        &json!({"business":{"caller":"old-equipment"},"resources":{"coin":50000,"material":3}}),
    )
    .unwrap()
}
fn states(db: &Connection) -> Vec<String> {
    db.prepare("SELECT state FROM equipment_daily_selected_v1 ORDER BY rowid")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}
fn initialize(h: &Harness) {
    h.journal().database(|db| create(db)).unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_insert_and_attempt_save_faults_prevent_wire() {
    for stage in ["insert", "attempt"] {
        let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
        initialize(&h);
        let sql = if stage == "insert" {
            "CREATE TRIGGER fail_selected_insert BEFORE INSERT ON equipment_daily_selected_v1
             BEGIN SELECT RAISE(ABORT,'selected-reserve'); END;"
        } else {
            "CREATE TRIGGER fail_selected_attempt BEFORE UPDATE OF state ON equipment_daily_selected_v1
             WHEN NEW.state='attempted' BEGIN SELECT RAISE(ABORT,'selected-attempt'); END;"
        };
        h.db().execute_batch(sql).unwrap();
        let journal = h.journal();
        let path = h.path();
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        let current = states(&Connection::open(path).unwrap());
        assert!(run.result.is_err());
        assert!(!run
            .peer
            .requests
            .iter()
            .any(|(command, _)| *command == 11080));
        if stage == "insert" {
            assert!(current.is_empty());
        } else {
            assert_eq!(current, vec!["reserved"]);
            assert_eq!(
                journal.check_admission(Domain::Donation),
                Err(Error::Pending)
            );
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_terminal_save_fault_keeps_attempted_and_rejects_resend() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    initialize(&h);
    h.db().execute_batch(
        "CREATE TRIGGER fail_selected_terminal BEFORE UPDATE OF state ON equipment_daily_selected_v1
         WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'selected-terminal'); END;",
    ).unwrap();
    let identity = h.admission.identity().unwrap().to_owned();
    let path = h.path();
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert!(run.result.is_err());
    let reopened = Journal::new(&path, &identity).unwrap();
    assert_eq!(
        reopened.check_admission(Domain::Donation),
        Err(Error::Pending)
    );
    assert!(matches!(
        reopened.reserve(legacy_quote(40402)),
        Err(Error::Pending)
    ));
    assert_eq!(
        run.peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11080)
            .count(),
        1
    );
    assert_eq!(run.states, vec!["attempted"]);
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_possible_write_and_postproof_failures_survive_reopen() {
    for (fault, hook, post) in [
        (Fault::Eof, 11080, false),
        (Fault::Eof, 10400, true),
        (Fault::NoDaily, 0, false),
        (Fault::DuplicateAck, 0, false),
        (Fault::NetCost, 0, false),
    ] {
        let h = Harness::start(
            json!({"dry_run":false}),
            Spec {
                fault,
                hook,
                post,
                ..Spec::default()
            },
        )
        .await;
        let identity = h.admission.identity().unwrap().to_owned();
        let path = h.path();
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        let reopened = Journal::new(&path, &identity).unwrap();
        assert_eq!(
            reopened.check_selected_equipment_admission(),
            Err(Error::Pending)
        );
        let db = Connection::open(path).unwrap();
        let unknown: String = db
            .query_row(
                "SELECT unknown_json FROM equipment_daily_selected_v1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let evidence: Vec<Unknown> = serde_json::from_str(&unknown).unwrap();
        assert!(evidence.iter().all(|row| !row.business_confirmed));
        assert_eq!(run.states, vec!["attempted"]);
        assert_eq!(
            run.peer
                .requests
                .iter()
                .filter(|(command, _)| *command == 11080)
                .count(),
            1
        );
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_confirmed_replays_and_shares_legacy_key_for_all_roots() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    let path = h.path();
    let identity = h.admission.identity().unwrap().to_owned();
    let journal = h.journal();
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(run.result.as_ref().unwrap()["confirmedCompositions"], 1);
    let db = Connection::open(path).unwrap();
    let decoded = rows(&db, &identity).unwrap();
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].state, "confirmed");
    assert_eq!(
        Action::canonical(decoded[0].quote.day).unwrap(),
        crate::economic::Action::EquipDaily {
            root: crate::economic::EquipmentRoot::Root40402,
        }
        .canonical(decoded[0].quote.day)
        .unwrap()
    );
    for root in ROOTS {
        assert!(matches!(
            journal.reserve(legacy_quote(root)),
            Err(Error::Confirmed)
        ));
    }
    let raw: String = db
        .query_row(
            "SELECT terminal_json FROM equipment_daily_selected_v1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let Terminal::EquipmentDailyServerSelectedConfirmedV1 { proof } =
        serde_json::from_str::<Terminal>(&raw).unwrap()
    else {
        panic!("wrong terminal");
    };
    let evidence = proof.validate(&decoded[0].quote).unwrap();
    assert_eq!(evidence, run.result.as_ref().unwrap().clone());
    assert_eq!(evidence["confirmedItems"], 1);
    drop(db);
    assert_eq!(run.states, vec!["confirmed"]);
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_old_pending_or_diamond_pending_refuses_before_reads() {
    for old in [true, false] {
        let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
        let original = if old {
            Some(h.journal().reserve(legacy_quote(40202)).unwrap())
        } else {
            None
        };
        let gate = crate::spending::Gate::new(
            &h.path(),
            "fixture",
            "gjx",
            7,
            "ns_300",
            crate::spending::Policy::default(),
        )
        .unwrap();
        let diamond = if old {
            None
        } else {
            Some(
                gate.begin("tower", 1, 5000, NOW, crate::spending::Options::default())
                    .unwrap(),
            )
        };
        let result = h.run().await;
        drop(original);
        drop(diamond);
        let run = h.finish(result).await;
        check(&run);
        assert!(run.result.is_err());
        assert!(run.peer.requests.is_empty());
        assert!(run.states.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_pending_blocks_original_spending_on_same_noncanonical_path() {
    let h = Harness::start(
        json!({"dry_run":false}),
        Spec {
            fault: Fault::NoDaily,
            ..Spec::default()
        },
    )
    .await;
    let path = h.path();
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    let gate = crate::spending::Gate::new(
        &path,
        "fixture",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    assert!(matches!(
        gate.begin("tower", 1, 5000, NOW, crate::spending::Options::default()),
        Err(crate::spending::Error::Pending)
    ));
    let folder = tempfile::tempdir().unwrap();
    let copied = folder.path().join("ledger.sqlite3");
    Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA wal_checkpoint(FULL);")
        .unwrap();
    std::fs::copy(path, &copied).unwrap();
    let gate = crate::spending::Gate::new(
        &copied,
        "fixture",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    assert!(matches!(
        gate.begin("tower", 1, 5000, NOW, crate::spending::Options::default()),
        Err(crate::spending::Error::Pending)
    ));
    let fresh = folder.path().join("fresh-ledger.sqlite3");
    let gate = crate::spending::Gate::new(
        &fresh,
        "fixture",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    assert!(gate
        .begin("tower", 1, 5000, NOW, crate::spending::Options::default())
        .is_ok());
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_corruption_day_quote_terminal_unknown_or_schema_refuses() {
    for tamper in ["day", "quote", "terminal", "unknown", "schema", "canonical"] {
        let h = Harness::start(
            json!({"dry_run":false}),
            Spec {
                fault: Fault::NoDaily,
                ..Spec::default()
            },
        )
        .await;
        let path = h.path();
        let journal = h.journal();
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        let db = Connection::open(path).unwrap();
        match tamper {
            "day" => {
                db.execute("UPDATE equipment_daily_selected_v1 SET day=day+1", [])
                    .unwrap();
            }
            "quote" => {
                db.execute("UPDATE equipment_daily_selected_v1 SET quote_json='{}'", [])
                    .unwrap();
            }
            "terminal" => {
                db.execute(
                    "UPDATE equipment_daily_selected_v1 SET terminal_json='{}'",
                    [],
                )
                .unwrap();
            }
            "unknown" => {
                db.execute(
                    "UPDATE equipment_daily_selected_v1 SET unknown_json='[{}]'",
                    [],
                )
                .unwrap();
            }
            "schema" => {
                db.execute_batch(
                    "ALTER TABLE equipment_daily_selected_v1 ADD COLUMN foreign_field TEXT;",
                )
                .unwrap();
            }
            _ => {
                db.execute(
                    "UPDATE equipment_daily_selected_v1 SET canonical='different-root'",
                    [],
                )
                .unwrap();
            }
        }
        assert_eq!(
            journal.check_selected_equipment_admission(),
            Err(Error::Storage),
            "{tamper}"
        );
        drop(db);
        assert_eq!(run.states, vec!["attempted"]);
    }
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selected_daily_storage_real_sql_wait_rechecks_cancel_before_reservation() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    initialize(&h);
    let db = h.db();
    db.execute_batch("BEGIN IMMEDIATE;").unwrap();
    let (reached, receive) = std::sync::mpsc::channel();
    let _hook = testing::install(&h.journal(), testing::Point::BeforeReserve, move || {
        BUSY_OBSERVATION.with(|slot| {
            *slot.borrow_mut() = Some(BusyObservation {
                reached,
                first_busy: None,
            })
        });
    });
    let cancel = h.cancel.clone();
    let release = std::thread::spawn(move || {
        receive.recv_timeout(Duration::from_secs(8)).unwrap();
        cancel.cancel();
        std::thread::sleep(Duration::from_millis(100));
        db.execute_batch("ROLLBACK;").unwrap();
    });
    let result = h.run().await;
    let released = release.join();
    let run = h.finish(result).await;
    check(&run);
    released.unwrap();
    assert!(run.result.is_err());
    assert!(run
        .peer
        .requests
        .iter()
        .any(|(command, _)| *command == 11079));
    assert!(run.states.is_empty());
    assert!(!run
        .peer
        .requests
        .iter()
        .any(|(command, _)| *command == 11080));
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_replayed_terminal_json_cannot_reopen_new_live_capability() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    let identity = h.admission.identity().unwrap().to_owned();
    let path = h.path();
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    let db = Connection::open(&path).unwrap();
    let canonical: String = db
        .query_row(
            "SELECT canonical FROM equipment_daily_selected_v1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        canonical,
        Action::canonical(crate::spending::server_day(NOW).unwrap()).unwrap()
    );
    let saved: String = db
        .query_row(
            "SELECT quote_json FROM equipment_daily_selected_v1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut forged: Value = serde_json::from_str(&saved).unwrap();
    forged["root"] = json!(40402);
    assert!(serde_json::from_value::<StoredQuote>(forged)
        .unwrap()
        .validate(&Codec::new(crate::PROTOCOL).unwrap())
        .is_err());
    let reopened = Journal::new(&path, &identity).unwrap();
    assert!(matches!(
        reopened.reserve(legacy_quote(40302)),
        Err(Error::Confirmed)
    ));
    drop(db);
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_cancel_at_real_durable_boundaries_keeps_the_original_fence() {
    for point in [
        testing::Point::Reserved,
        testing::Point::Attempted,
        testing::Point::Ack,
        testing::Point::Proof,
        testing::Point::BeforeCommit,
        testing::Point::AfterCommit,
        testing::Point::Publication,
    ] {
        let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
        let cancel = h.cancel.clone();
        let _hook = testing::install(&h.journal(), point, move || cancel.cancel());
        let path = h.path();
        let identity = h.admission.identity().unwrap().to_owned();
        let result = h.run().await;
        let run = h.finish(result).await;
        check(&run);
        assert!(run.result.is_err(), "{point:?}");
        let committed = matches!(
            point,
            testing::Point::AfterCommit | testing::Point::Publication
        );
        let expected = if point == testing::Point::Reserved {
            "reserved"
        } else if committed {
            "confirmed"
        } else {
            "attempted"
        };
        assert_eq!(run.states, vec![expected], "{point:?}");
        let reopened = Journal::new(&path, &identity).unwrap();
        if committed {
            assert!(matches!(
                reopened.reserve(legacy_quote(40402)),
                Err(Error::Confirmed)
            ));
        } else {
            assert_eq!(
                reopened.check_admission(Domain::EquipmentDaily),
                Err(Error::Pending)
            );
        }
        let writes = run
            .peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11080)
            .count();
        assert_eq!(
            writes,
            usize::from(!matches!(
                point,
                testing::Point::Reserved | testing::Point::Attempted
            )),
            "{point:?}"
        );
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_foreign_schema_and_corrupt_sqlite_refuse_without_repairing() {
    for corrupt in [false, true] {
        let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
        if corrupt {
            std::fs::write(h.path(), b"original-corrupt-sqlite").unwrap();
        } else {
            h.db()
                .execute_batch("CREATE TABLE foreign_table(value TEXT);")
                .unwrap();
        }
        let path = h.path();
        let before = std::fs::read(&path).unwrap();
        let result = h.run().await;
        let first = h.session.close_diagnostic();
        let run = h.finish(result).await;
        assert!(run.result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        if corrupt {
            assert!(run.joined);
            assert!(!run.storage_readable);
            assert!(run.peer.requests.is_empty());
            assert!(first.is_none());
        } else {
            check(&run);
            assert!(run.peer.requests.is_empty());
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_missing_original_after_ack_never_creates_a_replacement_ledger() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    let path = h.path();
    let backup = path.with_file_name("original-attempted-retained.sqlite3");
    let moved_path = path.clone();
    let retained = backup.clone();
    let identity = h.admission.identity().unwrap().to_owned();
    let _hook = testing::install(&h.journal(), testing::Point::Ack, move || {
        std::fs::rename(moved_path, retained).unwrap();
    });
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(
        run.result.as_ref().unwrap_err().outcome,
        crate::transport::Outcome::UnknownWrite
    );
    assert!(!path.exists());
    let db = Connection::open(&backup).unwrap();
    assert_eq!(states(&db), vec!["attempted"]);
    assert_eq!(rows(&db, &identity).unwrap().len(), 1);
    drop(db);
    assert!(!run.ledger_exists);
    assert_eq!(
        run.peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11080)
            .count(),
        1
    );
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_storage_redirected_original_before_handoff_preserves_reserved_row() {
    let h = Harness::start(json!({"dry_run":false}), Spec::default()).await;
    let path = h.path();
    let backup = path.with_file_name("original-reserved-retained.sqlite3");
    let moved_path = path.clone();
    let retained = backup.clone();
    let _hook = testing::install(&h.journal(), testing::Point::Reserved, move || {
        std::fs::rename(&moved_path, &retained).unwrap();
        std::os::windows::fs::symlink_file(&retained, &moved_path).unwrap();
    });
    let result = h.run().await;
    let run = h.finish(result).await;
    check(&run);
    assert_eq!(
        run.result.as_ref().unwrap_err().outcome,
        crate::transport::Outcome::NotSent
    );
    let db = Connection::open(&backup).unwrap();
    assert_eq!(states(&db), vec!["reserved"]);
    drop(db);
    assert!(!run
        .peer
        .requests
        .iter()
        .any(|(command, _)| *command == 11080));
}
