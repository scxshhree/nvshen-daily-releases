use super::*;
use crate::{
    assets::SessionNonce,
    codec::{self, Codec},
    free_rewards::dispatch_claim_native as native,
    settings::dispatch_claim::{fixture_admission, Entry},
    transport::Packet,
};
use std::collections::VecDeque;

fn order(id: u32) -> Order {
    Order {
        order_id: id,
        order_bid: 10003,
        status: 3,
        end_time: 1793621800,
        assign_ids: vec![],
    }
}
fn quote() -> Quote {
    native::synthetic(
        native::State {
            order_list: vec![order(1), order(2)],
            free_times: 0,
            coin_times: 0,
        },
        SessionNonce::generate(),
        1,
    )
}
fn packet(codec: &Codec, command: u16, value: Value, sequence: u64) -> Packet {
    Packet {
        sequence,
        command,
        body: codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
            .unwrap()
            .into(),
        data: Some(value),
        tail: vec![].into(),
    }
}
fn settlement(quote: &Quote) -> Settlement {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let after = native::synthetic(
        native::State {
            order_list: vec![order(2)],
            free_times: 0,
            coin_times: 0,
        },
        quote.nonce(),
        3,
    );
    let ack = packet(
        &codec,
        23806,
        json!({"flag":1,"msg":"","order_list":[{"order_id":1}]}),
        2,
    );
    native::settle(
        quote,
        &ack,
        &after,
        &VecDeque::from([
            packet(&codec, 23800, json!(quote.state()), 1),
            ack.clone(),
            packet(&codec, 23800, json!(after.state()), 3),
        ]),
    )
    .unwrap()
}
#[test]
fn order_key_is_original_python_compact_numeric_triple_not_alias_day_or_state() {
    let item = order(1);
    assert_eq!(
        key(&item).unwrap(),
        format!("{:x}", Sha256::digest(b"[1,10003,1793621800]"))
    );
    let mut changed = item.clone();
    changed.status = 2;
    assert_eq!(key(&item).unwrap(), key(&changed).unwrap());
    changed.end_time += 1;
    assert_ne!(key(&item).unwrap(), key(&changed).unwrap());
}
#[cfg(windows)]
#[test]
fn missing_or_invalid_original_database_is_never_created_or_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let admission = fixture_admission(
        folder.path(),
        json!({"claim_only":true}),
        Entry::DispatchOnly,
    )
    .unwrap();
    let identity = "a".repeat(64);
    assert!(prepare(&admission, &identity, &quote(), 20759).is_err());
    let path = admission.folder().join("diamond_spending.sqlite3");
    assert!(!path.exists());
    std::fs::write(&path, b"not a database").unwrap();
    assert!(prepare(&admission, &identity, &quote(), 20759).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"not a database");
}
#[cfg(windows)]
#[test]
fn original_null_pending_assigned_confirmed_and_foreign_roles_remain_compatible() {
    for state in ["pending", "assigned", "confirmed"] {
        let folder = tempfile::tempdir().unwrap();
        let admission = fixture_admission(
            folder.path(),
            json!({"claim_only":true}),
            Entry::DispatchOnly,
        )
        .unwrap();
        let path = admission.folder().join("diamond_spending.sqlite3");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE dispatch_rewards(identity TEXT NOT NULL,order_key TEXT NOT NULL,
            day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));
            CREATE TABLE entries(id TEXT PRIMARY KEY,identity TEXT,category TEXT,spent INTEGER,state TEXT);").unwrap();
        let identity = "a".repeat(64);
        let foreign = "b".repeat(64);
        let quote = quote();
        let first = key(&order(1)).unwrap();
        db.execute(
            "INSERT INTO dispatch_rewards VALUES (?,?,20700,NULL,?)",
            params![identity, first, state],
        )
        .unwrap();
        db.execute(
            "INSERT INTO dispatch_rewards VALUES (?,?,20701,600,'pending')",
            params![foreign, first],
        )
        .unwrap();
        db.execute(
            "INSERT INTO entries VALUES ('keep',?,'dispatch',50,'confirmed')",
            [&identity],
        )
        .unwrap();
        let prepared = prepare(&admission, &identity, &quote, 20759).unwrap();
        let old: (i64, Option<i64>, String) = db
            .query_row(
                "SELECT day,diamonds,state FROM dispatch_rewards
            WHERE identity=? AND order_key=?",
                params![identity, first],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(old, (20700, None, state.into()));
        let proof = prepared.confirm(&settlement(&quote)).unwrap();
        assert_eq!(proof["unknownAmounts"], 1);
        assert_eq!(proof["walletCreditProven"], false);
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM dispatch_rewards WHERE identity=? AND state='confirmed'",
                [&identity],
                |row| row.get::<_, usize>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT state FROM dispatch_rewards WHERE identity=?",
                [foreign],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "pending"
        );
        assert_eq!(
            db.query_row("SELECT spent FROM entries WHERE id='keep'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            50
        );
    }
}
#[cfg(windows)]
#[test]
fn wrong_schema_identity_state_and_changed_prepared_rows_are_not_healed_or_reset() {
    let folder = tempfile::tempdir().unwrap();
    let admission = fixture_admission(
        folder.path(),
        json!({"claim_only":true}),
        Entry::DispatchOnly,
    )
    .unwrap();
    let path = admission.folder().join("diamond_spending.sqlite3");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE dispatch_rewards(identity TEXT NOT NULL,order_key TEXT NOT NULL,
        day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));").unwrap();
    let identity = "a".repeat(64);
    let quote = quote();
    assert!(prepare(&admission, "bad", &quote, 20759).is_err());
    let prepared = prepare(&admission, &identity, &quote, 20759).unwrap();
    db.execute(
        "UPDATE dispatch_rewards SET diamonds=600 WHERE identity=? AND order_key=?",
        params![identity, key(&order(1)).unwrap()],
    )
    .unwrap();
    assert!(prepared.confirm(&settlement(&quote)).is_err());
    assert_eq!(
        db.query_row(
            "SELECT state FROM dispatch_rewards WHERE identity=? AND order_key=?",
            params![identity, key(&order(1)).unwrap()],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "pending"
    );
    db.execute(
        "UPDATE dispatch_rewards SET state='unknown' WHERE identity=?",
        [&identity],
    )
    .unwrap();
    assert!(prepare(&admission, &identity, &quote, 20759).is_err());
}
#[cfg(windows)]
#[test]
fn a_replacement_schema_is_never_migrated_or_reset() {
    let folder = tempfile::tempdir().unwrap();
    let admission = fixture_admission(
        folder.path(),
        json!({"claim_only":true}),
        Entry::DispatchOnly,
    )
    .unwrap();
    let path = admission.folder().join("diamond_spending.sqlite3");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE dispatch_rewards(identity TEXT NOT NULL,order_key TEXT NOT NULL,
        day INTEGER NOT NULL,diamonds TEXT,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));
        INSERT INTO dispatch_rewards VALUES ('keep','keep',20759,'original','pending');",
    )
    .unwrap();
    assert!(prepare(&admission, &"a".repeat(64), &quote(), 20759).is_err());
    assert_eq!(
        db.query_row(
            "SELECT diamonds FROM dispatch_rewards WHERE identity='keep'",
            [],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "original"
    );
}
