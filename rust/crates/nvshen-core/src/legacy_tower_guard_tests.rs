//! Economic child tests: real journal validation with test-only typed settlements.
use super::*;
use crate::{
    assets::SessionNonce,
    legacy_tower::{AcquisitionLock, Guard},
};
use std::sync::{Arc, Barrier};

const NOW: i64 = 1_793_621_877;
const ACCOUNT: &str = "tower-lock-fixture";
const CHANNEL: &str = "gjx";
const RID: u32 = 7;
const SERVER: &str = "ns_300";

struct Fixture {
    folder: tempfile::TempDir,
    journal: Journal,
    ledger: PathBuf,
    receipt: PathBuf,
    lock: PathBuf,
}

impl Fixture {
    #[expect(
        clippy::useless_format,
        reason = "Keep the original frozen legacy journal fixture body unchanged."
    )]
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let identity = crate::spending::identity(ACCOUNT, CHANNEL, RID, SERVER).unwrap();
        let ledger = folder.path().join("diamond_spending.sqlite3");
        let journal = Journal::new(&ledger, &identity).unwrap();
        let digest = hash(format!("[7, \"ns_300\"]").as_bytes());
        let receipt = folder
            .path()
            .join("tower_receipts")
            .join(format!("{digest}.json"));
        let lock = receipt.with_extension("lock");
        Self {
            folder,
            journal,
            ledger,
            receipt,
            lock,
        }
    }

    fn clear_receipt(&self) -> Vec<u8> {
        let raw = b"{\"version\":1,\"role\":[7,\"ns_300\"],\"pending\":null}\r\n".to_vec();
        self.write_receipt(&raw);
        raw
    }

    fn write_receipt(&self, raw: &[u8]) {
        std::fs::create_dir_all(self.receipt.parent().unwrap()).unwrap();
        std::fs::write(&self.receipt, raw).unwrap();
    }

    fn acquire(&self) -> Result<Guard, crate::legacy_tower::GuardError> {
        Guard::acquire(self.folder.path(), ACCOUNT, CHANNEL, RID, SERVER)
    }

    fn quote(&self) -> Quote {
        let role = Role {
            rid: RID,
            server_id: SERVER.into(),
            name: "Fixture".into(),
            level: 90,
        };
        Quote::new(
            Action::DonateCoin {
                guild: Guild::new(9, SERVER).unwrap(),
            },
            &role,
            NOW,
            Revisions::new(&"a".repeat(64), Some(&"b".repeat(64)), None).unwrap(),
            &json!({"business":{"original":true},"resources":{"coin":20000}}),
        )
        .unwrap()
    }

    fn reserve(&self) -> Permit {
        self.journal.reserve(self.quote()).unwrap()
    }

    fn original_unchanged(&self, raw: &[u8]) {
        assert_eq!(std::fs::read(&self.receipt).unwrap(), raw);
    }
}

fn unknown_native(permit: &mut Permit, positive: bool) -> NativeProof {
    assert_eq!(permit.local, Local::Prepared);
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let data = json!({"code": u8::from(positive), "msg": ""});
    let body = crate::codec::encode_fields(&codec.schema.recv["13524"], &data, 0).unwrap();
    let decoded = codec.decode(13524, &body).unwrap();
    assert!(decoded.tail.is_empty());
    let nonce = SessionNonce::generate();
    let native = NativeProof {
        nonce,
        session_nonce_sha256: hash(format!("{nonce:?}").as_bytes()),
        role: permit.quote.role.clone(),
        guild: permit.quote.action.guild().cloned(),
        server_time: permit.quote.server_time + 1,
        day: permit.quote.day,
        before_sequence: 10,
        ack: AckFact {
            sequence: 20,
            command: 13524,
            body_sha256: hash(&body),
            body,
            data: decoded.data,
        },
        after_sequence: 30,
        evidence: json!({"business":{"original":true},"resources":{"coin":20000}}),
    };
    // Exactly the existing economic unit-fixture boundary, not a production setter.
    permit.local = Local::Handed;
    permit.received_ack = Some(native.stamp());
    native
}

fn confirm(permit: &mut Permit) {
    let native = unknown_native(permit, true);
    let proof = Confirmation::donation(permit.quote(), native, 0, 1, 0, 1, 20000, 0).unwrap();
    permit.confirm(proof).unwrap();
}

fn reject(permit: &mut Permit) {
    let native = unknown_native(permit, false);
    let state = json!({"business":{"original":true},"resources":{"coin":20000}});
    let proof = Rejection::unchanged(permit.quote(), native, &state, &state).unwrap();
    permit.reject(proof).unwrap();
}

#[test]
fn tower_guard_readonly_and_rejected_admission_create_no_directory_or_ledger() {
    let fixture = Fixture::new();
    let snapshot = crate::legacy_tower::inspect(fixture.folder.path(), RID, SERVER).unwrap();
    assert!(!snapshot.blocked());
    snapshot.recheck().unwrap();
    assert_eq!(std::fs::read_dir(fixture.folder.path()).unwrap().count(), 0);
    assert!(Guard::acquire(fixture.folder.path(), ACCOUNT, CHANNEL, 0, SERVER).is_err());
    assert!(!fixture.receipt.parent().unwrap().exists());
    assert!(!fixture.ledger.exists());
    std::fs::write(&fixture.ledger, b"not-an-economic-ledger").unwrap();
    let before = std::fs::read(&fixture.ledger).unwrap();
    assert!(fixture.acquire().is_err());
    assert!(!fixture.receipt.parent().unwrap().exists());
    assert_eq!(std::fs::read(&fixture.ledger).unwrap(), before);
}

#[test]
fn tower_guard_preserves_already_present_empty_and_foreign_token_locks() {
    let fixture = Fixture::new();
    let raw = fixture.clear_receipt();
    for bytes in [
        b"".as_slice(),
        b"python-old-lock".as_slice(),
        b"rust-tower-other".as_slice(),
    ] {
        std::fs::write(&fixture.lock, bytes).unwrap();
        let error = fixture
            .acquire()
            .err()
            .expect("preexisting lock must block");
        assert_eq!(error.lock(), AcquisitionLock::NotCreated);
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), bytes);
        fixture.original_unchanged(&raw);
        assert!(!fixture.ledger.exists());
        std::fs::remove_file(&fixture.lock).unwrap();
    }
}

#[test]
fn tower_guard_pending_malformed_or_foreign_receipts_are_refused_before_lock_creation() {
    let fixture = Fixture::new();
    for raw in [
        b"invalid".to_vec(),
        serde_json::to_vec(&json!({"version":1,"role":[8,SERVER],"pending":null})).unwrap(),
        serde_json::to_vec(&json!({"version":1,"role":[RID,SERVER],"pending":{
            "command":11324,"day":1,"tower":77,"count":1,"buy_count":0,
        }}))
        .unwrap(),
        serde_json::to_vec(&json!({"version":1,"role":[RID,SERVER],"pending":{
            "command":11321,"day":1,"tower":77,"count":0,"buy_count":0,
        }}))
        .unwrap(),
    ] {
        fixture.write_receipt(&raw);
        assert!(fixture.acquire().is_err());
        assert!(!fixture.lock.exists());
        assert!(!fixture.ledger.exists());
        fixture.original_unchanged(&raw);
    }
}

#[cfg(windows)]
#[test]
fn tower_guard_owns_only_exact_python_lock_and_never_writes_a_receipt_or_zero_budget() {
    let fixture = Fixture::new();
    let guard = fixture.acquire().unwrap();
    let token = std::fs::read(&fixture.lock).unwrap();
    assert!(token.starts_with(b"rust-tower-"));
    assert_eq!(token.len(), "rust-tower-".len() + 32);
    assert!(!fixture.receipt.exists());
    assert!(!fixture.ledger.exists());
    guard.recheck(ACCOUNT, CHANNEL, RID, SERVER).unwrap();
    guard
        .check_admission(ACCOUNT, CHANNEL, RID, SERVER)
        .unwrap();
    assert!(std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&fixture.lock)
        .is_err());
    assert!(fixture.acquire().is_err());
    guard.release().unwrap();
    assert!(!fixture.lock.exists());
    assert!(!fixture.receipt.exists());
    assert!(!fixture.ledger.exists());
}

#[cfg(windows)]
#[test]
fn tower_guard_wrong_role_account_or_channel_cannot_pass_a_boundary() {
    let fixture = Fixture::new();
    let guard = fixture.acquire().unwrap();
    for (account, channel, rid, server) in [
        (ACCOUNT, CHANNEL, 8, SERVER),
        (ACCOUNT, CHANNEL, RID, "ns_301"),
        ("other", CHANNEL, RID, SERVER),
        (ACCOUNT, "other", RID, SERVER),
    ] {
        assert!(guard.recheck(account, channel, rid, server).is_err());
        assert!(guard
            .check_admission(account, channel, rid, server)
            .is_err());
    }
    assert!(fixture.lock.exists());
    guard.release().unwrap();
    assert!(!fixture.lock.exists());
}

#[test]
fn tower_guard_exact_byte_receipt_drift_retains_own_lock_on_explicit_release_and_drop() {
    for explicit in [false, true] {
        let fixture = Fixture::new();
        fixture.clear_receipt();
        let guard = fixture.acquire().unwrap();
        let token = std::fs::read(&fixture.lock).unwrap();
        let changed = b"{\"pending\":null,\"role\":[7,\"ns_300\"],\"version\":1}\n";
        std::fs::write(&fixture.receipt, changed).unwrap();
        assert!(guard.recheck(ACCOUNT, CHANNEL, RID, SERVER).is_err());
        if explicit {
            assert!(guard.release().is_err());
        } else {
            drop(guard);
        }
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
        assert_eq!(std::fs::read(&fixture.receipt).unwrap(), changed);
    }
}

#[test]
fn tower_guard_receipt_created_deleted_or_pending_while_owned_keeps_exclusion() {
    for mutation in ["created", "deleted", "pending"] {
        let fixture = Fixture::new();
        if mutation != "created" {
            fixture.clear_receipt();
        }
        let guard = fixture.acquire().unwrap();
        let token = std::fs::read(&fixture.lock).unwrap();
        match mutation {
            "created" => {
                fixture.clear_receipt();
            }
            "deleted" => std::fs::remove_file(&fixture.receipt).unwrap(),
            "pending" => fixture.write_receipt(
                &serde_json::to_vec(&json!({
                    "version":1,"role":[RID,SERVER],"pending":{
                        "command":11321,"day":1,"tower":77,"count":0,"buy_count":0,
                    },
                }))
                .unwrap(),
            ),
            _ => unreachable!(),
        }
        assert!(guard.release().is_err());
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
    }
}

#[cfg(windows)]
#[test]
fn tower_guard_concurrent_create_new_acquisition_has_exactly_one_owner() {
    let fixture = Fixture::new();
    fixture.clear_receipt();
    let ready = Arc::new(Barrier::new(3));
    let attempted = Arc::new(Barrier::new(3));
    let mut threads = vec![];
    for _ in 0..2 {
        let folder = fixture.folder.path().to_owned();
        let ready = Arc::clone(&ready);
        let attempted = Arc::clone(&attempted);
        threads.push(std::thread::spawn(move || {
            ready.wait();
            let guard = Guard::acquire(&folder, ACCOUNT, CHANNEL, RID, SERVER);
            let owner = guard.is_ok();
            attempted.wait();
            drop(guard);
            owner
        }));
    }
    ready.wait();
    attempted.wait();
    assert_eq!(
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .filter(|owner| *owner)
            .count(),
        1,
    );
    assert!(!fixture.lock.exists());
}

#[test]
fn tower_guard_identity_wide_unresolved_non_tower_action_blocks_before_directory_creation() {
    for prepare in [false, true] {
        let fixture = Fixture::new();
        let mut permit = fixture.reserve();
        if prepare {
            permit.prepare_send(NOW).unwrap();
        }
        drop(permit);
        let before = std::fs::read(&fixture.ledger).unwrap();
        assert_eq!(
            fixture.journal.check_admission(Domain::TowerDaily),
            Err(Error::Pending)
        );
        assert!(fixture.acquire().is_err());
        assert!(!fixture.receipt.parent().unwrap().exists());
        assert_eq!(std::fs::read(&fixture.ledger).unwrap(), before);
    }
}

#[test]
fn tower_guard_keeps_reserved_prepared_and_unknown_journal_after_rust_exits() {
    for state in ["reserved", "prepared", "unknown"] {
        let fixture = Fixture::new();
        let raw = fixture.clear_receipt();
        let guard = fixture.acquire().unwrap();
        let token = std::fs::read(&fixture.lock).unwrap();
        let mut permit = fixture.reserve();
        if state != "reserved" {
            permit.prepare_send(NOW).unwrap();
        }
        if state == "unknown" {
            let _native = unknown_native(&mut permit, true);
            permit
                .record_unknown(false, &json!({"businessConfirmed":false}))
                .unwrap();
        }
        guard.recheck(ACCOUNT, CHANNEL, RID, SERVER).unwrap();
        assert!(guard
            .check_admission(ACCOUNT, CHANNEL, RID, SERVER)
            .is_err());
        drop(permit);
        assert!(guard.release().is_err());
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
        fixture.original_unchanged(&raw);
        let reopened = Journal::new(
            &fixture.ledger,
            &crate::spending::identity(ACCOUNT, CHANNEL, RID, SERVER).unwrap(),
        )
        .unwrap();
        assert_eq!(
            reopened.check_admission(Domain::TowerDaily),
            Err(Error::Pending)
        );
        assert!(fixture.acquire().is_err());
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
    }
}

#[cfg(windows)]
#[test]
fn tower_guard_releases_only_after_real_confirmed_rejected_or_proved_unsent_journal_terminal() {
    for terminal in [
        "confirmed",
        "rejected",
        "reserved-unsent",
        "prepared-unsent",
    ] {
        let fixture = Fixture::new();
        let raw = fixture.clear_receipt();
        let guard = fixture.acquire().unwrap();
        let mut permit = fixture.reserve();
        if terminal != "reserved-unsent" {
            permit.prepare_send(NOW).unwrap();
        }
        match terminal {
            "confirmed" => confirm(&mut permit),
            "rejected" => reject(&mut permit),
            _ => permit
                .cancel_live_unsent(
                    PrewireReason::Cancelled,
                    &json!({"cancelledBeforeHandoff":true}),
                )
                .unwrap(),
        }
        assert!(fixture.journal.check_admission(Domain::TowerDaily).is_ok());
        let records = fixture.journal.readonly().unwrap();
        assert_eq!(records.len(), 1);
        assert!(!records[0].state.pending());
        guard.release().unwrap();
        assert!(!fixture.lock.exists());
        fixture.original_unchanged(&raw);
        assert!(fixture.acquire().is_ok());
    }
}

#[test]
fn tower_guard_unreadable_or_corrupt_journal_retains_lock_without_repairing_ledger() {
    let fixture = Fixture::new();
    let raw = fixture.clear_receipt();
    let guard = fixture.acquire().unwrap();
    let token = std::fs::read(&fixture.lock).unwrap();
    let damaged = b"journal-corruption-must-not-be-replaced";
    std::fs::write(&fixture.ledger, damaged).unwrap();
    assert!(guard.release().is_err());
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
    assert_eq!(std::fs::read(&fixture.ledger).unwrap(), damaged);
    fixture.original_unchanged(&raw);
}

#[test]
fn tower_guard_previously_observed_journal_disappearance_cannot_release_exclusion() {
    let fixture = Fixture::new();
    let guard = fixture.acquire().unwrap();
    let token = std::fs::read(&fixture.lock).unwrap();
    let permit = fixture.reserve();
    guard.recheck(ACCOUNT, CHANNEL, RID, SERVER).unwrap();
    drop(permit);
    std::fs::remove_file(&fixture.ledger).unwrap();
    assert!(guard.release().is_err());
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
    assert!(!fixture.ledger.exists());
}

#[test]
fn tower_guard_foreign_lock_bytes_are_preserved_and_windows_excludes_live_replacement() {
    let fixture = Fixture::new();
    let guard = fixture.acquire().unwrap();
    #[cfg(windows)]
    {
        assert!(std::fs::write(&fixture.lock, b"foreign-live-writer").is_err());
        assert!(std::fs::remove_file(&fixture.lock).is_err());
        guard.release().unwrap();
        std::fs::write(&fixture.lock, b"foreign-after-release").unwrap();
    }
    #[cfg(not(windows))]
    {
        std::fs::write(&fixture.lock, b"foreign-after-open").unwrap();
        assert!(guard.release().is_err());
    }
    let before = std::fs::read(&fixture.lock).unwrap();
    assert!(fixture.acquire().is_err());
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), before);
}

#[test]
fn tower_guard_post_create_failure_retains_empty_or_token_lock_and_never_writes_receipt() {
    for point in ["after-create", "after-token"] {
        let fixture = Fixture::new();
        let point = point.to_owned();
        let selected = point.clone();
        let installed = crate::legacy_tower::guard_testing::install(move |label| {
            if label == selected {
                return Err(std::io::Error::from(std::io::ErrorKind::Other));
            }
            Ok(())
        });
        let error = fixture
            .acquire()
            .err()
            .expect("injected post-create failure");
        drop(installed);
        assert_eq!(
            error.lock(),
            if point == "after-create" {
                AcquisitionLock::OwnedEmptyRetained
            } else {
                AcquisitionLock::OwnedTokenRetained
            },
        );
        let before = std::fs::read(&fixture.lock).unwrap();
        if point == "after-create" {
            assert!(before.is_empty());
        } else {
            assert!(before.starts_with(b"rust-tower-"));
        }
        assert!(!fixture.receipt.exists());
        assert!(!fixture.ledger.exists());
        assert!(fixture.acquire().is_err());
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), before);
    }
}

#[test]
fn tower_guard_post_create_receipt_read_failure_keeps_token_and_changed_original() {
    let fixture = Fixture::new();
    fixture.clear_receipt();
    let receipt = fixture.receipt.clone();
    let installed = crate::legacy_tower::guard_testing::install(move |label| {
        if label == "after-token" {
            std::fs::write(&receipt, b"changed-before-owned-read")?;
        }
        Ok(())
    });
    let error = fixture.acquire().err().expect("post-create receipt drift");
    drop(installed);
    assert_eq!(error.lock(), AcquisitionLock::OwnedTokenRetained);
    assert_eq!(
        std::fs::read(&fixture.receipt).unwrap(),
        b"changed-before-owned-read"
    );
    assert!(std::fs::read(&fixture.lock)
        .unwrap()
        .starts_with(b"rust-tower-"));
    assert!(!fixture.ledger.exists());
}

#[cfg(not(windows))]
#[test]
fn tower_guard_post_create_foreign_replacement_is_not_classified_or_deleted_as_own_lock() {
    let fixture = Fixture::new();
    let path = fixture.lock.clone();
    let installed = crate::legacy_tower::guard_testing::install(move |label| {
        if label == "after-create" {
            std::fs::remove_file(&path)?;
            std::fs::write(&path, b"foreign-replacement")?;
        }
        Ok(())
    });
    let error = fixture.acquire().err().expect("foreign replacement");
    drop(installed);
    assert_eq!(error.lock(), AcquisitionLock::ForeignOrUncheckableRetained);
    assert_eq!(
        std::fs::read(&fixture.lock).unwrap(),
        b"foreign-replacement"
    );
}

#[cfg(windows)]
#[test]
fn tower_guard_redirected_folder_or_receipt_parent_creates_nothing_in_target() {
    let fixture = Fixture::new();
    let target = tempfile::tempdir().unwrap();
    let link = fixture.folder.path().join("tower_receipts");
    let output = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/j"])
        .arg(&link)
        .arg(target.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(fixture.acquire().is_err());
    assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
    assert!(!fixture.ledger.exists());
}

#[cfg(windows)]
fn release_race(drop_only: bool) {
    let fixture = Fixture::new();
    let raw = fixture.clear_receipt();
    let guard = fixture.acquire().unwrap();
    let path = fixture.lock.clone();
    let foreign = if drop_only {
        b"foreign-after-drop".as_slice()
    } else {
        b"foreign-after-release".as_slice()
    };
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let hook_calls = Arc::clone(&calls);
    let installed = crate::legacy_tower::guard_testing::install(move |label| {
        hook_calls.lock().unwrap().push(label);
        match label {
            "before-kernel-mark" | "after-kernel-mark" => {
                assert!(std::fs::write(&path, b"foreign-before-close").is_err());
                assert!(std::fs::remove_file(&path).is_err());
            }
            "after-owned-close" => {
                assert!(
                    !path.exists(),
                    "the owned object was deleted by its kernel disposition"
                );
                let mut replacement = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)?;
                std::io::Write::write_all(&mut replacement, foreign)?;
                replacement.sync_all()?;
            }
            other => panic!("unexpected release checkpoint {other}"),
        }
        Ok(())
    });
    if drop_only {
        drop(guard);
    } else {
        guard.release().unwrap();
    }
    drop(installed);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            "before-kernel-mark",
            "after-kernel-mark",
            "after-owned-close"
        ],
        "there is one kernel mark and no second release/unlink",
    );
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), foreign);
    fixture.original_unchanged(&raw);
    assert!(fixture.acquire().is_err());
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), foreign);
    assert!(!fixture.ledger.exists());
}

#[cfg(windows)]
#[test]
fn tower_guard_explicit_release_cannot_delete_foreign_replacement_after_own_handle_close() {
    release_race(false);
}

#[cfg(windows)]
#[test]
fn tower_guard_drop_cannot_delete_foreign_replacement_after_own_handle_close() {
    release_race(true);
}

#[cfg(windows)]
#[test]
fn tower_guard_refused_kernel_mark_retains_owned_token_after_closing_without_delete_disposition() {
    let fixture = Fixture::new();
    let guard = fixture.acquire().unwrap();
    let token = std::fs::read(&fixture.lock).unwrap();
    let calls = Arc::new(std::sync::Mutex::new(0));
    let hook_calls = Arc::clone(&calls);
    let installed = crate::legacy_tower::guard_testing::install(move |label| {
        assert_eq!(label, "before-kernel-mark");
        *hook_calls.lock().unwrap() += 1;
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    });
    assert!(guard.release().is_err());
    drop(installed);
    assert_eq!(*calls.lock().unwrap(), 1);
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
    assert!(fixture.acquire().is_err());
    assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
}

#[cfg(not(windows))]
#[test]
fn tower_guard_unsupported_object_release_explicitly_refuses_and_retains_on_release_or_drop() {
    for drop_only in [false, true] {
        let fixture = Fixture::new();
        let guard = fixture.acquire().unwrap();
        let token = std::fs::read(&fixture.lock).unwrap();
        if drop_only {
            drop(guard);
        } else {
            let error = guard.release().unwrap_err();
            assert!(error.to_string().contains("unsupported on this platform"));
        }
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
        assert!(fixture.acquire().is_err());
        assert_eq!(std::fs::read(&fixture.lock).unwrap(), token);
    }
}
