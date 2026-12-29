//! Child of ORIGINAL receipts::dispatch_claim; inspect before its CREATE statements.
use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeMap;

const TABLE: &str = "dispatch_claim_receipts_v1";
const INDEX: &str = "dispatch_claim_role_v1";
const TABLE_SQL: &str = "CREATE TABLE dispatch_claim_receipts_v1 (
    id TEXT PRIMARY KEY,role_key TEXT NOT NULL,identity TEXT NOT NULL,
    cycle TEXT NOT NULL,day INTEGER NOT NULL,state TEXT NOT NULL,
    before_json TEXT NOT NULL,after_json TEXT,created INTEGER NOT NULL,updated INTEGER NOT NULL)";
const INDEX_SQL: &str =
    "CREATE INDEX dispatch_claim_role_v1 ON dispatch_claim_receipts_v1(role_key)";

fn compact(sql: &str) -> String {
    sql.chars().filter(|character| !character.is_ascii_whitespace())
        .flat_map(char::to_lowercase).collect::<String>()
        .trim_end_matches(';').to_owned()
}

fn object(db: &Connection, name: &str) -> Result<Option<(String, String)>, String> {
    db.query_row(
        "SELECT type,sql FROM sqlite_master WHERE name=?",
        [name],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional().map_err(|_| super::super::error())
}

/// Call at the FIRST line of the original schema(db), after its caller's SQL wait.
pub(super) fn require_original_preimage(db: &Connection) -> Result<(), String> {
    let table = object(db, TABLE)?;
    let index = object(db, INDEX)?;
    match (table, index) {
        // Initial creation remains the original schema helper's responsibility.
        (None, None) => return Ok(()),
        (Some((kind, sql)), Some((index_kind, index_sql)))
            if kind == "table" && compact(&sql) == compact(TABLE_SQL)
                && index_kind == "index" && compact(&index_sql) == compact(INDEX_SQL) => {}
        _ => return Err(
            "Original dispatch schema preimage changed; no table or index was repaired".into(),
        ),
    }

    let mut query = db.prepare("PRAGMA index_list(dispatch_claim_receipts_v1)")
        .map_err(|_| super::super::error())?;
    let indices = query.query_map([], |row| Ok((
        row.get::<_, String>(1)?,
        (row.get::<_, u32>(2)?, row.get::<_, String>(3)?, row.get::<_, u32>(4)?),
    ))).map_err(|_| super::super::error())?
        .collect::<Result<BTreeMap<_, _>, _>>().map_err(|_| super::super::error())?;
    if indices != BTreeMap::from([
        ("sqlite_autoindex_dispatch_claim_receipts_v1_1".into(), (1, "pk".into(), 0)),
        (INDEX.into(), (0, "c".into(), 0)),
    ]) {
        return Err("Original dispatch index/constraint preimage changed".into());
    }

    let triggers: i64 = db.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE tbl_name=? AND type='trigger'",
        [TABLE], |row| row.get(0),
    ).map_err(|_| super::super::error())?;
    if triggers != 0 {
        return Err("Original dispatch trigger preimage changed".into());
    }

    let mut query = db.prepare("PRAGMA table_xinfo(dispatch_claim_receipts_v1)")
        .map_err(|_| super::super::error())?;
    let hidden = query.query_map([], |row| row.get::<_, u32>(6))
        .map_err(|_| super::super::error())?
        .collect::<Result<Vec<_>, _>>().map_err(|_| super::super::error())?;
    if hidden.len() != 10 || hidden.iter().any(|value| *value != 0) {
        return Err("Original dispatch hidden/extra-column preimage changed".into());
    }
    // No DDL and no call back into schema(), so the mutation validator cannot recurse.
    Ok(())
}

#[cfg(all(test, windows))]
#[path = "dispatch_claim_sql_wait_probe.rs"]
pub(crate) mod sql_wait_probe;

#[cfg(all(test, windows))]
#[path = "dispatch_claim_schema_boundary_tests.rs"]
mod tests;
