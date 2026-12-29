use super::*;

const COLUMNS: [&str; 10] = [
    "id TEXT PRIMARY KEY",
    "role_key TEXT NOT NULL",
    "identity TEXT NOT NULL",
    "cycle TEXT NOT NULL",
    "day INTEGER NOT NULL",
    "state TEXT NOT NULL",
    "before_json TEXT NOT NULL",
    "after_json TEXT",
    "created INTEGER NOT NULL",
    "updated INTEGER NOT NULL",
];
fn incompatible_schema_retains_original(columns: &[String], constraint: Option<&str>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("receipts.sqlite3");
    let journal = Journal::new(&path);
    journal.database(|_| Ok(())).unwrap();
    let mut columns = columns.to_vec();
    if let Some(constraint) = constraint {
        columns.push(constraint.into());
    }
    let create = format!(
        "CREATE TABLE dispatch_claim_receipts_v1 ({});",
        columns.join(",")
    );
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&create).unwrap();
    db.execute_batch(
        "CREATE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO dispatch_claim_receipts_v1 VALUES
        ('retained',?,?,?,20759,'confirmed','{\"before\":true}','{\"after\":true}',1,1)",
        params!["b".repeat(64), "a".repeat(64), "c".repeat(64)],
    )
    .unwrap();
    let stored_sql: String = db
        .query_row(
            "SELECT sql FROM sqlite_master
        WHERE name='dispatch_claim_receipts_v1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    drop(db);
    let bytes = std::fs::read(&path).unwrap();
    assert!(journal.database(schema).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT sql FROM sqlite_master WHERE name='dispatch_claim_receipts_v1'",
            [],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        stored_sql
    );
    let row: (
        String,
        String,
        String,
        String,
        i64,
        String,
        String,
        String,
        i64,
        i64,
    ) = db
        .query_row("SELECT * FROM dispatch_claim_receipts_v1", [], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
            ))
        })
        .unwrap();
    assert_eq!(
        row,
        (
            "retained".into(),
            "b".repeat(64),
            "a".repeat(64),
            "c".repeat(64),
            20759,
            "confirmed".into(),
            "{\"before\":true}".into(),
            "{\"after\":true}".into(),
            1,
            1
        )
    );
}
#[test]
fn every_required_not_null_column_is_checked_without_repairing_original_schema_or_content() {
    for index in [1, 2, 3, 4, 5, 6, 8, 9] {
        let mut columns = COLUMNS.map(String::from);
        columns[index] = columns[index].replace(" NOT NULL", "");
        incompatible_schema_retains_original(&columns, None);
    }
}
#[test]
fn exact_primary_key_and_nullable_columns_refuse_incompatible_constraints_without_migration() {
    let mut no_primary = COLUMNS.map(String::from);
    no_primary[0] = "id TEXT".into();
    incompatible_schema_retains_original(&no_primary, None);
    incompatible_schema_retains_original(&no_primary, Some("PRIMARY KEY(id,role_key)"));
    for index in [0, 7] {
        let mut columns = COLUMNS.map(String::from);
        columns[index].push_str(" NOT NULL");
        incompatible_schema_retains_original(&columns, None);
    }
}
#[test]
fn original_exact_schema_remains_compatible_with_the_same_original_journal() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("receipts.sqlite3");
    let journal = Journal::new(&path);
    journal.database(schema).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    Journal::new(&path).database(schema).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}
