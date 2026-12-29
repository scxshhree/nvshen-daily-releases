use super::{Connection, OpenFlags, Path, Store, MAX_RECORD_BYTES};
use crate::migration::{invalid, SecretVault, MAX_FILE_BYTES};
use rusqlite::{params, OptionalExtension};
use std::{
    fs::File,
    io::{ErrorKind, Read},
};

pub(crate) const LEAF: &str = "run-history-v1.sqlite3";

fn open(path: &Path, writable: bool) -> Result<Option<Connection>, String> {
    crate::accounts::no_redirect(path).map_err(|_| invalid())?;
    if !path.try_exists().map_err(|_| invalid())? {
        return Ok(None);
    }
    if std::fs::metadata(path).map_err(|_| invalid())?.len() == 0 {
        return Ok(None);
    }
    let flags = if writable {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(path, flags).map_err(|_| invalid())?;
    db.pragma_update(None, "trusted_schema", false)
        .map_err(|_| invalid())?;
    let table: Option<(String, String)> = db
        .query_row(
            "SELECT type, sql FROM sqlite_schema WHERE name='task_run_history'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| invalid())?;
    match table {
        Some((kind, sql)) if kind == "table" && sql.starts_with("CREATE TABLE ") => {}
        _ => return Err(invalid()),
    }
    let triggers: bool = db
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema
             WHERE type='trigger' AND tbl_name='task_run_history')",
            [],
            |row| row.get(0),
        )
        .map_err(|_| invalid())?;
    if triggers {
        return Err(invalid());
    }
    Ok(Some(db))
}

pub(crate) fn validate_update_history(path: &Path) -> Result<(), String> {
    crate::accounts::no_redirect(path).map_err(|_| super::error())?;
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(super::error()),
    };
    let metadata = file.metadata().map_err(|_| super::error())?;
    if !metadata.is_file() {
        return Err(super::error());
    }
    if metadata.len() == 0 {
        return Ok(());
    }
    // History uses rollback journals. A WAL reader may change shared-memory read marks.
    let mut header = [0; 20];
    file.read_exact(&mut header).map_err(|_| super::error())?;
    if &header[..16] != b"SQLite format 3\0" || header[18..20] != [1, 1] {
        return Err(super::error());
    }
    let db = open(path, false).map_err(|_| super::error())?.ok_or_else(super::error)?;
    db.execute_batch("PRAGMA query_only=ON").map_err(|_| super::error())?;
    // Stream the original records through the same decoder as the history view.
    let mut statement = db
        .prepare(
            "SELECT id,at,role,issue,
                    CASE WHEN length(CAST(protected AS BLOB))<=4000000 THEN protected END,at_order
             FROM task_run_history",
        )
        .map_err(|_| super::error())?;
    let mut rows = statement.query([]).map_err(|_| super::error())?;
    while let Some(row) = rows.next().map_err(|_| super::error())? {
        Store::read_record(row)?;
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod update_tests {
    use super::*;
    use crate::{
        accounts::Binding,
        history::{Query, Record},
    };
    use std::fs;

    #[test]
    fn updater_history_probe_reads_beyond_the_first_page_without_writes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(LEAF);
        assert!(validate_update_history(&path).is_ok());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

        File::create(&path).unwrap();
        assert!(validate_update_history(&path).is_ok());
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        let store = Store::new(&path);
        let binding = Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() };
        let mut oldest = None;
        for minute in 0..25 {
            let mut record = Record::failed_attempt(&binding, vec!["mail".into()], "Unknown".into());
            record.at = format!("2026-11-22T01:{minute:02}:00+00:00");
            if minute == 0 {
                oldest = Some(record.id.clone());
            }
            store.append(&record).unwrap();
        }
        let original = fs::read(&path).unwrap();
        assert!(validate_update_history(&path).is_ok());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);

        let db = Connection::open(&path).unwrap();
        db.execute("UPDATE task_run_history SET protected=?1 WHERE id=?2",
            params!["dpapi-user-v1:AA==", oldest.as_deref().unwrap()]).unwrap();
        drop(db);
        let bad_record = fs::read(&path).unwrap();
        assert_eq!(store.list(&Query { limit: 20, ..Query::default() }).unwrap().total, 25);
        assert!(validate_update_history(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), bad_record);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn updater_history_probe_does_not_create_wal_sidecars() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(LEAF);
        let binding = Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() };
        let store = Store::new(&path);
        let record = Record::failed_attempt(&binding, vec!["mail".into()], "Unknown".into());
        store.append(&record).unwrap();
        assert!(validate_update_history(&path).is_ok());

        let db = Connection::open(&path).unwrap();
        let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0)).unwrap();
        assert_eq!(mode, "wal");
        drop(db);
        let original = fs::read(&path).unwrap();
        assert!(validate_update_history(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
}

pub(crate) fn capture(path: &Path, vault: &mut SecretVault) -> Result<(), String> {
    let Some(db) = open(path, false)? else {
        return Ok(());
    };
    let mut statement = db
        .prepare("SELECT id,at,role,issue,protected,at_order FROM task_run_history ORDER BY id")
        .map_err(|_| invalid())?;
    let mut rows = statement.query([]).map_err(|_| invalid())?;
    let mut bytes = 0usize;
    while let Some(row) = rows.next().map_err(|_| invalid())? {
        let cipher: String = row.get(4).map_err(|_| invalid())?;
        vault.capture_validated(&cipher, |raw| {
            bytes = bytes.checked_add(raw.len()).ok_or_else(invalid)?;
            if raw.len() > MAX_RECORD_BYTES || bytes > MAX_FILE_BYTES {
                return Err(invalid());
            }
            Store::decode_record(row, raw).map(|_| ())
        })?;
    }
    Ok(())
}

pub(crate) fn restore(path: &Path, vault: &SecretVault) -> Result<(), String> {
    let Some(mut db) = open(path, true)? else {
        return Ok(());
    };
    db.pragma_update(None, "synchronous", "FULL")
        .map_err(|_| invalid())?;
    let tx = db.transaction().map_err(|_| invalid())?;
    let expected: usize = tx
        .query_row("SELECT count(*) FROM task_run_history", [], |row| {
            row.get(0)
        })
        .map_err(|_| invalid())?;
    let mut visited = 0;
    let mut cursor = String::new();
    loop {
        let mut replacements = Vec::new();
        let count = {
            let mut statement = tx
                .prepare(
                    "SELECT id,at,role,issue,protected,at_order FROM task_run_history
                 WHERE id > ?1 COLLATE BINARY ORDER BY id COLLATE BINARY LIMIT 8",
                )
                .map_err(|_| invalid())?;
            let mut rows = statement.query([&cursor]).map_err(|_| invalid())?;
            let mut count = 0;
            while let Some(row) = rows.next().map_err(|_| invalid())? {
                let cipher: String = row.get(4).map_err(|_| invalid())?;
                let id: String = row.get(0).map_err(|_| invalid())?;
                cursor = id.clone();
                count += 1;
                if let Some(raw) = vault.plain_if_present(&cipher) {
                    Store::decode_record(row, raw).map_err(|_| invalid())?;
                    let destination = crate::credentials::protect(raw).map_err(|_| invalid())?;
                    let check =
                        crate::credentials::unprotect(&destination).map_err(|_| invalid())?;
                    if check.as_slice() != raw {
                        return Err(invalid());
                    }
                    replacements.push((id, cipher, destination));
                } else {
                    // Older bundles did not carry portable history. A row still
                    // readable by this device can be kept with its original bytes.
                    Store::read_record(row).map_err(|_| invalid())?;
                }
            }
            count
        };
        if count == 0 {
            break;
        }
        visited += count;
        for (id, cipher, destination) in replacements {
            let updates = tx
                .execute(
                    "UPDATE task_run_history SET protected=?1 WHERE id=?2 AND protected=?3",
                    params![destination, id, cipher],
                )
                .map_err(|_| invalid())?;
            if updates != 1 {
                return Err(invalid());
            }
        }
    }
    if visited != expected {
        return Err(invalid());
    }
    tx.commit().map_err(|_| invalid())?;
    if std::fs::metadata(path).map_err(|_| invalid())?.len() > MAX_FILE_BYTES as u64 {
        return Err(invalid());
    }
    Ok(())
}
