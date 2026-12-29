use super::*;
#[test]
fn unresolved_original_run_survives_reopen_old_day_and_option_changes() {
    for state in ["reserved", "attempted"] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let identity = "a".repeat(64);
        journal.hotel_date_clear(&identity).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute(
            "INSERT INTO hotel_date_runs VALUES ('old',?,'cycle',20761,?,
            '{\"cycle\":\"cycle\"}','[]',NULL,1,1)",
            params![identity, state],
        )
        .unwrap();
        assert!(Journal::new(&path).hotel_date_clear(&identity).is_err());
        assert!(Journal::new(&path)
            .hotel_date_clear(&"b".repeat(64))
            .is_ok());
        let actual: String = db
            .query_row(
                "SELECT state FROM hotel_date_runs WHERE id='old'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(actual, state);
    }
}
#[test]
fn confirmed_node_prefix_does_not_release_an_attempted_date_run() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("free-rewards-v1.sqlite3");
    let journal = Journal::new(&path);
    let identity = "a".repeat(64);
    journal.hotel_date_clear(&identity).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO hotel_date_runs VALUES ('old',?,'cycle',20761,'attempted',
        '{\"cycle\":\"cycle\"}','[{\"start\":true},{\"node\":13}]',NULL,1,1)",
        [&identity],
    )
    .unwrap();
    for (index, after) in [(0, "{\"start\":true}"), (1, "{\"node\":13}")] {
        db.execute(
            "INSERT INTO hotel_date_steps VALUES ('old',?,'confirmed','{}',?,1,1)",
            params![index, after],
        )
        .unwrap();
    }
    db.execute_batch("INSERT INTO hotel_date_steps VALUES ('old',2,'attempted','{}',NULL,1,1)")
        .unwrap();
    assert!(Journal::new(&path).hotel_date_clear(&identity).is_err());
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM hotel_date_steps WHERE state='confirmed'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
}
#[test]
fn malformed_schema_or_orphaned_steps_are_preserved_and_refused() {
    for fault in ["schema", "orphan", "state"] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let identity = "a".repeat(64);
        journal.hotel_date_clear(&identity).unwrap();
        let db = Connection::open(&path).unwrap();
        match fault {
            "schema" => db
                .execute_batch("ALTER TABLE hotel_date_runs ADD COLUMN future TEXT")
                .unwrap(),
            "orphan" => db
                .execute_batch(
                    "INSERT INTO hotel_date_steps VALUES ('missing',0,'attempted','{}',NULL,1,1)",
                )
                .unwrap(),
            _ => {
                db.execute(
                    "INSERT INTO hotel_date_runs VALUES ('old',?,'cycle',20761,'healed',
                '{\"cycle\":\"cycle\"}','[]',NULL,1,1)",
                    [&identity],
                )
                .unwrap();
            }
        }
        assert!(journal.hotel_date_clear(&identity).is_err());
    }
}
#[test]
fn crash_at_start_and_every_reward_prefix_keeps_whole_run_active_after_reopen() {
    for confirmed in 0..=5 {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let identity = "a".repeat(64);
        journal.hotel_date_clear(&identity).unwrap();
        let prefix = (0..confirmed)
            .map(|index| json!({"confirmedIndex":index}))
            .collect::<Vec<_>>();
        let db = Connection::open(&path).unwrap();
        db.execute(
            "INSERT INTO hotel_date_runs VALUES ('old',?,'cycle',20761,'attempted',
            '{\"cycle\":\"cycle\"}',?,NULL,1,1)",
            params![identity, serde_json::to_string(&prefix).unwrap()],
        )
        .unwrap();
        for (index, after) in prefix.iter().enumerate() {
            db.execute(
                "INSERT INTO hotel_date_steps VALUES ('old',?,'confirmed','{}',?,1,1)",
                params![index as i64, after.to_string()],
            )
            .unwrap();
        }
        if confirmed < 5 {
            db.execute(
                "INSERT INTO hotel_date_steps VALUES ('old',?,'attempted','{}',NULL,1,1)",
                [confirmed],
            )
            .unwrap();
        }
        assert!(Journal::new(&path).hotel_date_clear(&identity).is_err());
        let actual: String = db
            .query_row("SELECT prefix_json FROM hotel_date_runs", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&actual).unwrap(),
            json!(prefix)
        );
    }
}
