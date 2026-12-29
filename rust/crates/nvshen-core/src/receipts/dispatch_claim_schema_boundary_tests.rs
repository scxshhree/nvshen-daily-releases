use super::*;
use super::super::{schema, terminal_fixture::TerminalFixture, Journal};

fn snapshot(db: &Connection) -> Vec<(String, String, Option<String>)> {
    db.prepare("SELECT type,name,sql FROM sqlite_master ORDER BY name").unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap()
        .collect::<Result<_, _>>().unwrap()
}

#[test]
fn fresh_original_schema_creation_and_reopen_are_preserved() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
    journal.database(schema).unwrap();
    let db = Connection::open(&journal.path).unwrap();
    let before = snapshot(&db);
    journal.database(schema).unwrap();
    assert_eq!(snapshot(&db), before);
}

#[test]
fn existing_authentic_terminal_row_keeps_original_role_fence_clear() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
    let fixture = TerminalFixture::capture(&folder.path().join("claim-fixture"));
    journal.database(|db| {
        schema(db)?;
        fixture.insert_confirmed(db)?;
        super::super::clear(db, fixture.role_key())
    }).unwrap();
}

#[test]
fn existing_missing_index_is_refused_before_original_create_and_not_repaired() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
    journal.database(schema).unwrap();
    let db = Connection::open(&journal.path).unwrap();
    db.execute_batch("DROP INDEX dispatch_claim_role_v1").unwrap();
    let before = snapshot(&db);
    assert!(journal.database(schema).is_err());
    assert_eq!(snapshot(&db), before);
}

#[test]
fn changed_index_extra_constraint_trigger_or_hidden_column_is_not_repaired() {
    for change in [
        "DROP INDEX dispatch_claim_role_v1;
         CREATE UNIQUE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key)",
        "CREATE INDEX unexpected_dispatch_index ON dispatch_claim_receipts_v1(identity)",
        "CREATE TRIGGER unexpected_dispatch_trigger AFTER INSERT ON dispatch_claim_receipts_v1
         BEGIN SELECT 1; END",
        "ALTER TABLE dispatch_claim_receipts_v1 ADD COLUMN extra TEXT",
    ] {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
        journal.database(schema).unwrap();
        let db = Connection::open(&journal.path).unwrap();
        db.execute_batch(change).unwrap();
        let before = snapshot(&db);
        assert!(journal.database(schema).is_err(), "{change}");
        assert_eq!(snapshot(&db), before);
    }
}

#[test]
fn incompatible_existing_table_view_or_occupied_index_name_refuses_before_creation() {
    for create in [
        "CREATE VIEW dispatch_claim_receipts_v1 AS SELECT 1 AS id",
        "CREATE TABLE dispatch_claim_receipts_v1(id TEXT PRIMARY KEY,role_key TEXT)",
        "CREATE TABLE dispatch_claim_receipts_v1 (
         id TEXT PRIMARY KEY,role_key TEXT NOT NULL,identity TEXT NOT NULL,
         cycle TEXT NOT NULL,day INTEGER NOT NULL,state TEXT NOT NULL,
         before_json TEXT NOT NULL,after_json TEXT,created INTEGER NOT NULL,
         updated INTEGER NOT NULL,CHECK(day>0));
         CREATE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key)",
        "CREATE TABLE dispatch_claim_role_v1(id INTEGER)",
    ] {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
        journal.database(|_| Ok(())).unwrap();
        let db = Connection::open(&journal.path).unwrap();
        db.execute_batch(create).unwrap();
        let before = snapshot(&db);
        assert!(journal.database(schema).is_err(), "{create}");
        assert_eq!(snapshot(&db), before);
    }
}

#[test]
fn missing_attempted_row_is_not_recreated_by_original_final_handoff() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
    let fixture = TerminalFixture::capture(&folder.path().join("claim-fixture"));
    let origin = fixture.attempted_origin(&journal);
    let db = Connection::open(&journal.path).unwrap();
    db.execute("DELETE FROM dispatch_claim_receipts_v1 WHERE id=?", [&origin.id]).unwrap();
    let before = snapshot(&db);
    assert!(origin.recheck_attempted().is_err());
    assert_eq!(snapshot(&db), before);
    assert_eq!(db.query_row(
        "SELECT COUNT(*) FROM dispatch_claim_receipts_v1", [], |row| row.get::<_, i64>(0),
    ).unwrap(), 0);
}

#[test]
fn missing_attempted_table_rolls_back_initial_creation_before_original_wire_handoff() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
    let fixture = TerminalFixture::capture(&folder.path().join("claim-fixture"));
    let origin = fixture.attempted_origin(&journal);
    let db = Connection::open(&journal.path).unwrap();
    db.execute_batch("DROP TABLE dispatch_claim_receipts_v1").unwrap();
    let before = snapshot(&db);
    assert!(origin.recheck_attempted().is_err());
    assert_eq!(snapshot(&db), before);
    assert_eq!(db.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name='dispatch_claim_receipts_v1'",
        [], |row| row.get::<_, i64>(0),
    ).unwrap(), 0);
}

#[test]
fn missing_original_database_remains_missing_on_existing_only_handoff() {
    let folder = tempfile::tempdir().unwrap();
    let journal = Journal::new(&folder.path().join("free-rewards-v1.sqlite3"));
    let fixture = TerminalFixture::capture(&folder.path().join("claim-fixture"));
    let origin = fixture.attempted_origin(&journal);
    std::fs::remove_file(&journal.path).unwrap();
    assert!(origin.recheck_attempted().is_err());
    assert!(!journal.path.exists());
}
