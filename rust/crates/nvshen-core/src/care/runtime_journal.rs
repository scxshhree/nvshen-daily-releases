//! SQLite commits the encrypted append and head together; the original file stays immutable.
use super::*;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{io::Write, time::Duration};

#[path = "runtime_journal_paths.rs"]
mod paths235;

const GENESIS: &str = "caretaker-journal-v1";

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Identity {
    schema: u8,
    id: String,
    source: Option<String>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Head {
    identity: Identity,
    sequence: u64,
    hash: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Event {
    identity: Identity,
    sequence: u64,
    previous: String,
    payload: Payload,
}
#[derive(Deserialize, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Payload {
    Original,
    Change(Change),
}
pub(super) struct Verified {
    head: Head,
    document: Document,
    reservation_ids: std::collections::BTreeSet<String>,
}
pub(super) struct Loaded {
    pub(super) document: Document,
    pub(super) revision: Option<String>,
    head: Option<Head>,
}
fn database_path(store: &Store) -> PathBuf {
    store.path.with_file_name("caretaker-events.sqlite3")
}
fn anchor_path(store: &Store) -> PathBuf {
    store.path.with_file_name("caretaker-journal.protected")
}
fn paths(store: &Store) -> Result<()> {
    #[cfg(all(test,windows))]
    let _deep_paths=crate::transport::arena235::cost235_test("care.journal.paths");
    paths235::check(&[
        store.path.clone(),
        database_path(store),
        anchor_path(store),
        database_path(store).with_file_name("caretaker-events.sqlite3-journal"),
        database_path(store).with_file_name("caretaker-events.sqlite3-wal"),
        database_path(store).with_file_name("caretaker-events.sqlite3-shm"),
    ])
}
pub(super) fn protect<T: Serialize>(value: &T) -> Result<String> {
    let plain = Zeroizing::new(serde_json::to_vec(value).map_err(|_| error())?);
    if plain.len() > MAX_BYTES {
        return Err(error());
    }
    let encoded = crate::credentials::protect(&plain).map_err(|_| error())?;
    if encoded.len() > MAX_BYTES {
        return Err(error());
    }
    Ok(encoded)
}
fn unprotect<T: for<'de> Deserialize<'de>>(encoded: &str) -> Result<T> {
    #[cfg(all(test,windows))]
    let _deep_unprotect=crate::transport::arena235::cost235_test("care.journal.unprotect");
    if encoded.len() > MAX_BYTES {
        return Err(error());
    }
    #[cfg(all(test,windows))]
    let deep_unprotect_crypto=crate::transport::arena235::cost235_test("care.journal.unprotect-crypto");
    let plain = crate::migration_lineage::historical_unprotect(encoded).map_err(|_| error())?;
    #[cfg(all(test,windows))]
    drop(deep_unprotect_crypto);
    #[cfg(all(test,windows))]
    let _deep_unprotect_json=crate::transport::arena235::cost235_test("care.journal.unprotect-json");
    serde_json::from_slice(&plain).map_err(|_| error())
}
fn event_hash(sequence: u64, previous: &str, encoded: &str) -> String {
    #[cfg(all(test,windows))]
    let _deep_event_hash=crate::transport::arena235::cost235_test("care.journal.event-hash");
    revision(
        &[
            sequence.to_be_bytes().as_slice(),
            previous.as_bytes(),
            encoded.as_bytes(),
        ]
        .concat(),
    )
}
fn open(store: &Store, write: bool) -> Result<Connection> {
    #[cfg(all(test,windows))]
    let _deep_open=crate::transport::arena235::cost235_test("care.journal.open");
    paths(store)?;
    let recovery = database_path(store)
        .with_file_name("caretaker-events.sqlite3-journal")
        .exists();
    connect(store, write || recovery)
}
fn connect(store: &Store, writable: bool) -> Result<Connection> {
    #[cfg(all(test,windows))]
    let deep_sql_open=crate::transport::arena235::cost235_test("care.journal.sqlite-open");
    let connection = Connection::open_with_flags(
        database_path(store),
        if writable {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        },
    )
    .map_err(|_| error())?;
    #[cfg(all(test,windows))]
    drop(deep_sql_open);
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| error())?;
    Ok(connection)
}
fn anchor(store: &Store) -> Result<Option<Identity>> {
    #[cfg(all(test,windows))]
    let _deep_anchor=crate::transport::arena235::cost235_test("care.journal.anchor");
    let path = anchor_path(store);
    #[cfg(all(test,windows))]
    let deep_anchor_read=crate::transport::arena235::cost235_test("care.journal.anchor-read");
    let file = match File::open(path) {
        Ok(file) => file,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error()),
    };
    if !file.metadata().map_err(|_| error())?.is_file() {
        return Err(error());
    }
    let mut encoded = String::new();
    file.take(65537)
        .read_to_string(&mut encoded)
        .map_err(|_| error())?;
    if encoded.len() > 65536 {
        return Err(error());
    }
    #[cfg(all(test,windows))]
    drop(deep_anchor_read);
    unprotect(&encoded).map(Some)
}
fn check_identity(store: &Store, identity: &Identity) -> Result<()> {
    #[cfg(all(test,windows))]
    let _deep_identity=crate::transport::arena235::cost235_test("care.journal.identity");
    if identity.schema != 1
        || uuid::Uuid::parse_str(&identity.id).is_err()
        || !crate::migration_lineage::runtime_source_matches(&store.path, store.read()?.as_deref().map(Vec::as_slice), identity.source.as_deref())
        || anchor(store)?.is_some_and(|anchor| anchor != *identity)
    {
        return Err(error());
    }
    Ok(())
}
fn head_revision(head: &Head) -> String {
    format!(
        "journal-v1:{}:{}:{}",
        head.identity.id, head.sequence, head.hash
    )
}
pub(super) fn load(store: &Store) -> Result<Loaded> {
    crate::migration_lineage::with_runtime(&store.path, || load_inner(store, None))
}
type HistoryVisit<'a> = &'a mut dyn FnMut(&Settled) -> Result<()>;

pub(super) fn visit_history(store: &Store, visit: HistoryVisit<'_>) -> Result<Loaded> {
    crate::migration_lineage::with_runtime(&store.path, || load_inner(store, Some(visit)))
}

fn visit_original(document: &Document, visit: &mut Option<HistoryVisit<'_>>) -> Result<()> {
    if let Some(visit) = visit {
        for settled in document.history.iter().chain(document.settled.iter()) {
            visit(settled)?;
        }
    }
    Ok(())
}

fn load_inner(store: &Store, mut visit: Option<HistoryVisit<'_>>) -> Result<Loaded> {
    #[cfg(all(test,windows))]
    let _deep_load=crate::transport::arena235::cost235_test("care.journal.load");
    paths(store)?;
    #[cfg(all(test,windows))]
    let deep_verified_lock=crate::transport::arena235::cost235_test("care.journal.verified-lock");
    let mut verified = store.verified.lock().map_err(|_| error())?;
    #[cfg(all(test,windows))]
    drop(deep_verified_lock);
    if !database_path(store).exists() {
        if verified.is_some() || anchor(store)?.is_some() {
            return Err("托管追加日志缺失，未回退重跑".into());
        }
        let raw = store.read()?;
        let document = Store::decode(raw.as_deref().map(Vec::as_slice))?;
        document.checked()?;
        visit_original(&document, &mut visit)?;
        return Ok(Loaded {
            document,
            revision: raw.as_ref().map(|raw| revision(raw)),
            head: None,
        });
    }
    // Viewing history never opens a writable handle to recover an interrupted transaction.
    let mut connection = if visit.is_some() { connect(store, false)? } else { open(store, false)? };
    #[cfg(all(test,windows))]
    let deep_head_read=crate::transport::arena235::cost235_test("care.journal.head-read");
    let transaction = connection.transaction().map_err(|_| error())?;
    let encoded: String = transaction
        .query_row(
            "SELECT protected FROM caretaker_head WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .map_err(|_| error())?;
    #[cfg(all(test,windows))]
    drop(deep_head_read);
    #[cfg(all(test,windows))]
    let deep_head_unprotect=crate::transport::arena235::cost235_test("care.journal.head-unprotect");
    let head: Head = unprotect(&encoded)?;
    #[cfg(all(test,windows))]
    drop(deep_head_unprotect);
    check_identity(store, &head.identity)?;
    if anchor(store)?.is_none() && head.sequence != 0 {
        return Err("托管日志身份记录缺失，未重置".into());
    }
    let cached = verified.as_ref();
    if cached.is_some_and(|cached| {
        cached.head.identity != head.identity || cached.head.sequence > head.sequence
    }) {
        return Err("已验证的托管日志被替换或回退，未重跑".into());
    }
    #[cfg(all(test,windows))]
    let deep_events_prepare=crate::transport::arena235::cost235_test("care.journal.events-prepare");
    let mut statement = transaction
        .prepare("SELECT sequence,previous,hash,protected FROM caretaker_events ORDER BY sequence")
        .map_err(|_| error())?;
    let mut rows = statement.query([]).map_err(|_| error())?;
    #[cfg(all(test,windows))]
    drop(deep_events_prepare);
    let mut document: Option<Document> = None;
    let mut expected = 0u64;
    let mut previous = GENESIS.to_string();
    let mut reservation_ids = std::collections::BTreeSet::new();
    #[cfg(all(test,windows))]
    let deep_chain_scan=crate::transport::arena235::cost235_test("care.journal.chain-scan");
    while let Some(row) = rows.next().map_err(|_| error())? {
        #[cfg(all(test,windows))]
        let deep_row_decode=crate::transport::arena235::cost235_test("care.journal.row-decode");
        let sequence: u64 = row.get(0).map_err(|_| error())?;
        let old: String = row.get(1).map_err(|_| error())?;
        let hash: String = row.get(2).map_err(|_| error())?;
        let encoded: String = row.get(3).map_err(|_| error())?;
        #[cfg(all(test,windows))]
        drop(deep_row_decode);
        if sequence != expected || old != previous || hash != event_hash(sequence, &old, &encoded) {
            return Err("托管追加日志次序或内容损坏，未重置".into());
        }
        if cached.is_some_and(|cached| sequence == cached.head.sequence && hash != cached.head.hash) {
            return Err("已验证的托管历史内容已变化，未重跑".into());
        }
        // Reuse semantics only after checking the full ciphertext chain to the cached head.
        if let Some(cached) = cached.filter(|cached| visit.is_none() && sequence <= cached.head.sequence) {
            if sequence == cached.head.sequence {
                #[cfg(all(test,windows))]
                let deep_document_clone=crate::transport::arena235::cost235_test("care.journal.cached-document-clone");
                document = Some(cached.document.clone());
                #[cfg(all(test,windows))]
                drop(deep_document_clone);
                #[cfg(all(test,windows))]
                let deep_ids_clone=crate::transport::arena235::cost235_test("care.journal.cached-id-clone");
                reservation_ids = cached.reservation_ids.clone();
                #[cfg(all(test,windows))]
                drop(deep_ids_clone);
            }
        } else {
            #[cfg(all(test, windows))]
            tests::event_decoded();
            let event: Event = unprotect(&encoded)?;
            if event.identity != head.identity
                || event.sequence != sequence
                || event.previous != old
            {
                return Err(error());
            }
            document = Some(match (document, event.payload) {
                (None, Payload::Original) if sequence == 0 => {
                    #[cfg(all(test,windows))]
                    let _deep_original_replay=crate::transport::arena235::cost235_test("care.journal.original-replay");
                    let raw = store.read()?;
                    let original = Store::decode(raw.as_deref().map(Vec::as_slice))?;
                    original.checked()?;
                    for settled in original.history.iter().chain(original.settled.iter()) {
                        reservation_ids.insert(settled.pending.id.clone());
                    }
                    if let Some(pending) = &original.pending {
                        reservation_ids.insert(pending.id.clone());
                    }
                    visit_original(&original, &mut visit)?;
                    original
                }
                (Some(before), Payload::Change(change)) => {
                    #[cfg(all(test,windows))]
                    let _deep_change_replay=crate::transport::arena235::cost235_test("care.journal.change-replay");
                    if let Change::Reserve(pending) = &change {
                        if !reservation_ids.insert(pending.id.clone()) {
                            return Err("托管追加日志包含重复批次".into());
                        }
                    }
                    let after = change.apply(&before)?;
                    if matches!(change, Change::Finish(_) | Change::FinishTracked { .. }) {
                        if let Some(visit) = &mut visit {
                            visit(after.settled.as_ref().ok_or_else(error)?)?;
                        }
                    }
                    after
                }
                _ => return Err(error()),
            });
        }
        previous = hash;
        expected = expected.checked_add(1).ok_or_else(error)?;
    }
    #[cfg(all(test,windows))]
    drop(deep_chain_scan);
    if expected == 0 || expected - 1 != head.sequence || previous != head.hash {
        return Err(error());
    }
    let document = document.ok_or_else(error)?;
    drop(rows);
    drop(statement);
    transaction.commit().map_err(|_| error())?;
    #[cfg(all(test,windows))]
    let deep_verified_publication=crate::transport::arena235::cost235_test("care.journal.verified-publication");
    *verified = Some(Verified {
        head: head.clone(),
        document: document.clone(),
        reservation_ids,
    });
    #[cfg(all(test,windows))]
    drop(deep_verified_publication);
    Ok(Loaded {
        document,
        revision: Some(head_revision(&head)),
        head: Some(head),
    })
}

fn publish_anchor(store: &Store, identity: &Identity) -> Result<()> {
    if let Some(existing) = anchor(store)? {
        return if existing == *identity {
            Ok(())
        } else {
            Err(error())
        };
    }
    let mut temporary = tempfile::NamedTempFile::new_in(store.path.parent().ok_or_else(error)?)
        .map_err(|_| error())?;
    let encoded = protect(identity)?;
    temporary
        .write_all(encoded.as_bytes())
        .and_then(|_| temporary.as_file().sync_all())
        .map_err(|_| error())?;
    paths(store)?;
    temporary
        .persist_noclobber(anchor_path(store))
        .map_err(|_| error())?;
    Ok(())
}
fn genesis(store: &Store, loaded: &Loaded) -> Result<(Head, String)> {
    let source = store.read()?.as_ref().map(|raw| revision(raw));
    if source != loaded.revision {
        return Err(error());
    }
    let identity = Identity {
        schema: 1,
        id: uuid::Uuid::new_v4().to_string(),
        source,
    };
    let event = Event {
        identity: identity.clone(),
        sequence: 0,
        previous: GENESIS.into(),
        payload: Payload::Original,
    };
    let encoded = protect(&event)?;
    let hash = event_hash(0, GENESIS, &encoded);
    let head = Head {
        identity,
        sequence: 0,
        hash,
    };
    Ok((head, encoded))
}
fn initialize(store: &Store, head: &Head, encoded: &str) -> Result<()> {
    if database_path(store).exists() || anchor(store)?.is_some() {
        return Err(error());
    }
    check_identity(store, &head.identity)?;
    // Publish a fully committed database; an interrupted temporary never becomes current.
    let temporary = tempfile::NamedTempFile::new_in(store.path.parent().ok_or_else(error)?)
        .map_err(|_| error())?;
    {
        let mut db = Connection::open(temporary.path()).map_err(|_| error())?;
        db.pragma_update(None, "synchronous", "FULL")
            .map_err(|_| error())?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| error())?;
        tx.execute_batch("CREATE TABLE caretaker_events (
            sequence INTEGER PRIMARY KEY, previous TEXT NOT NULL, hash TEXT NOT NULL, protected TEXT NOT NULL);
            CREATE TABLE caretaker_head (singleton INTEGER PRIMARY KEY CHECK(singleton=1), protected TEXT NOT NULL);")
            .map_err(|_| error())?;
        tx.execute(
            "INSERT INTO caretaker_events VALUES (0,?,?,?)",
            params![GENESIS, head.hash, encoded],
        )
        .map_err(|_| error())?;
        tx.execute("INSERT INTO caretaker_head VALUES (1,?)", [protect(&head)?])
            .map_err(|_| error())?;
        tx.commit().map_err(|_| error())?;
    }
    temporary.as_file().sync_all().map_err(|_| error())?;
    paths(store)?;
    temporary
        .persist_noclobber(database_path(store))
        .map_err(|_| error())?;
    publish_anchor(store, &head.identity)?;
    Ok(())
}
#[cfg(all(test, windows))]
pub(super) fn append(store: &Store, loaded: Loaded, change: Change) -> Result<Loaded> {
    append_guarded(store, loaded, change, None)
}
pub(super) fn append_guarded(
    store: &Store,
    mut loaded: Loaded,
    change: Change,
    live_guard: Option<&dyn Fn() -> Result<()>>,
) -> Result<Loaded> {
    crate::migration_lineage::with_runtime(&store.path, || append_guarded_inner(store, loaded, change, live_guard))
}
fn append_guarded_inner(store: &Store, mut loaded: Loaded, change: Change, live_guard: Option<&dyn Fn() -> Result<()>>) -> Result<Loaded> {
    let document = change.apply(&loaded.document)?;
    let (head, original) = match loaded.head.take() {
        Some(head) => (head, None),
        None => {
            let (head, encoded) = genesis(store, &loaded)?;
            (head, Some(encoded))
        }
    };
    check_identity(store, &head.identity)?;
    let sequence = head.sequence.checked_add(1).ok_or_else(error)?;
    let event = Event {
        identity: head.identity.clone(),
        sequence,
        previous: head.hash.clone(),
        payload: Payload::Change(change),
    };
    let encoded = protect(&event)?;
    let hash = event_hash(sequence, &head.hash, &encoded);
    let next = Head {
        identity: head.identity.clone(),
        sequence,
        hash,
    };
    let encoded_head = protect(&next)?;
    // Validate and protect the complete update before publishing any migration files.
    if let Some(original) = original {
        initialize(store, &head, &original)?;
    } else {
        publish_anchor(store, &head.identity)?;
    }
    let mut connection = open(store, true)?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(|_| error())?;
    #[cfg(all(test, windows))]
    if live_guard.is_some() {
        super::recovery::before_commit_lock();
        crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe::install_pending(
            &connection,
        )?;
    }
    let tx = connection
        .transaction_with_behavior(if live_guard.is_some() {
            TransactionBehavior::Exclusive
        } else {
            TransactionBehavior::Immediate
        })
        .map_err(|_| error())?;
    if let Some(guard) = live_guard {
        guard()?;
    }
    let current: Option<String> = tx
        .query_row(
            "SELECT protected FROM caretaker_head WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| error())?;
    let current: Head = unprotect(&current.ok_or_else(error)?)?;
    if head_revision(&current)
        != head_revision(&Head {
            identity: next.identity.clone(),
            sequence: sequence - 1,
            hash: event.previous.clone(),
        })
    {
        return Err("托管追加日志已变化，未重复提交".into());
    }
    tx.execute(
        "INSERT INTO caretaker_events VALUES (?,?,?,?)",
        params![sequence, event.previous, next.hash, encoded],
    )
    .map_err(|_| error())?;
    #[cfg(all(test, windows))]
    tests::before_head(&tx);
    tx.execute(
        "UPDATE caretaker_head SET protected=? WHERE singleton=1",
        [encoded_head],
    )
    .map_err(|_| error())?;
    check_identity(store, &next.identity)?;
    if let Some(guard) = live_guard {
        guard()?;
    }
    tx.commit().map_err(|_| error())?;
    Ok(Loaded {
        document,
        revision: Some(head_revision(&next)),
        head: Some(next),
    })
}

#[cfg(all(test, windows))]
#[path = "runtime_journal_tests.rs"]
pub(super) mod tests;
