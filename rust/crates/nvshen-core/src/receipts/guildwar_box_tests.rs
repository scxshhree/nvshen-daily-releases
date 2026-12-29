use super::*;
#[test]
fn original_journal_constructor_and_new_table_keep_separate_task_unknowns() {
    for state in ["reserved", "attempted"] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let identity = "a".repeat(64);
        journal.guildwar_box_clear(&identity).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute(
            "INSERT INTO guildwar_box_receipts VALUES ('old',?,'cycle',?,
            '{\"cycle\":\"cycle\"}',NULL,20761,1,1)",
            params![identity, state],
        )
        .unwrap();
        assert!(journal.guildwar_box_clear(&identity).is_err());
        let reopened = Journal::new(&path);
        assert!(reopened.guildwar_box_clear(&identity).is_err());
        assert!(reopened.guildwar_box_clear(&"b".repeat(64)).is_ok());
        let (actual, day): (String, i64) = db
            .query_row(
                "SELECT state,day FROM guildwar_box_receipts
            WHERE id='old'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(actual, state);
        assert_eq!(day, 20761);
    }
}
#[test]
fn old_unknown_state_and_schema_changes_refuse_without_erasing_records() {
    for fault in ["state", "schema"] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let identity = "a".repeat(64);
        journal.guildwar_box_clear(&identity).unwrap();
        let db = Connection::open(&path).unwrap();
        if fault == "schema" {
            db.execute_batch("ALTER TABLE guildwar_box_receipts ADD COLUMN extra TEXT")
                .unwrap();
        } else {
            db.execute(
                "INSERT INTO guildwar_box_receipts VALUES ('old',?,'cycle','healed',
            '{\"cycle\":\"cycle\"}',NULL,20762,1,1)",
                [&identity],
            )
            .unwrap();
        }
        assert!(journal.guildwar_box_clear(&identity).is_err());
    }
}
