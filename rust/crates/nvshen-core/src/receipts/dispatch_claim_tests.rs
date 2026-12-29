use super::*;

#[test]
fn original_journal_table_preserves_reserved_attempted_across_alias_restart_and_day() {
    for state in ["reserved", "attempted"] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let role = "b".repeat(64);
        let identity = "a".repeat(64);
        let cycle = "c".repeat(64);
        journal.database(|db| {
            schema(db)?;
            db.execute("INSERT INTO dispatch_claim_receipts_v1 VALUES ('fixture',?,?,?,?,?,'{\"before\":true}',NULL,1,1)",
                params![role,identity,cycle,20700,state]).map_err(|_| error())?;Ok(())
        }).unwrap();
        drop(journal);
        let reopened = Journal::new(&path);
        for _alias in ["dispatch", "guildbox", "future-claim-first"] {
            assert!(reopened
                .database(|db| {
                    schema(db)?;
                    clear(db, &role)
                })
                .is_err());
        }
        let db = Connection::open(path).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM dispatch_claim_receipts_v1", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            state
        );
    }
}
#[test]
fn malformed_unknown_or_terminal_without_proof_refuses_without_reset() {
    for (state, after) in [
        ("unknown", None),
        ("confirmed", None),
        ("attempted", Some("{\"bad\":true}")),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let role = "b".repeat(64);
        journal.database(|db| {
            schema(db)?;
            db.execute("INSERT INTO dispatch_claim_receipts_v1 VALUES ('fixture',?,?,?,?,?,'{\"before\":true}',?,1,1)",
                params![role,"a".repeat(64),"c".repeat(64),20700,state,after]).map_err(|_| error())?;Ok(())
        }).unwrap();
        assert!(journal.database(|db| clear(db, &role)).is_err());
    }
}
#[test]
#[cfg(windows)]
fn terminal_partial_batch_does_not_erase_unrelated_generic_reward_records() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
    let fixture = super::terminal_fixture::TerminalFixture::capture(
        &folder.path().join("claim-fixture"),
    );
    let identity = fixture.identity().to_owned();
    let role = fixture.role_key().to_owned();
    let original = journal
        .reserve(
            &identity,
            FreeAction::DailyGift,
            "fixture",
            1793621877,
            &json!({"status":0}),
        )
        .unwrap();
    journal.database(|db| {
        schema(db)?;
        fixture.insert_confirmed(db)?;
        clear(db,&role)
    }).unwrap();
    assert!(journal.ensure_clear(&identity, "dailygift").is_err());
    drop(original);
    let db = Connection::open(&journal.path).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM free_reward_receipts", [], |row| row
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "reserved"
    );
}
#[test]
fn existing_expected_statistics_do_not_heal_an_unresolved_native_action() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
    let role = "b".repeat(64);
    let identity = "a".repeat(64);
    journal.database(|db| {
        schema(db)?;
        db.execute("INSERT INTO dispatch_claim_receipts_v1 VALUES ('claim',?,?,?,?, 'attempted','{\"before\":true}',NULL,1,1)",
            params![role,identity,"c".repeat(64),20759]).map_err(|_| error())?;
        db.execute_batch("CREATE TABLE dispatch_rewards(identity TEXT,order_key TEXT,diamonds INTEGER,state TEXT);
            INSERT INTO dispatch_rewards VALUES ('fixture','expected',600,'confirmed');").map_err(|_| error())?;
        Ok(())
    }).unwrap();
    assert!(journal.database(|db| clear(db, &role)).is_err());
}

#[path = "dispatch_claim_schema_tests.rs"]
mod schema_tests;
