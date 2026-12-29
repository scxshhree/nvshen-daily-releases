use super::*;
use std::io::{Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;

fn fixture() -> (tempfile::TempDir, Store, Snapshot, stonedun::Original) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"), br#"{"stonedun":{}}"#).unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.import_folder(None, &source).unwrap();
    let canonical = source.canonicalize().unwrap();
    let original = stonedun::Original::capture_at_load(
        &store, saved.revision.as_deref(), Some(&canonical),
    ).unwrap();
    (root, store, saved, original)
}

#[test]
fn stonedun_windows_save_keeps_original_open_bytes_and_invalidates_only_current_owner() {
    let (_root, store, saved, original) = fixture();
    let old = fs::read(&store.path).unwrap();
    let mut held = File::open(&store.path).unwrap();
    let changed = store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).unwrap();
    assert_ne!(changed.revision, saved.revision);
    assert_eq!(store.snapshot().unwrap().params["stonedun"]["max_sweep"], 0);
    assert_ne!(fs::read(&store.path).unwrap(), old);
    held.seek(SeekFrom::Start(0)).unwrap();
    let mut retained = Vec::new();
    held.read_to_end(&mut retained).unwrap();
    assert_eq!(retained, old);
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();
}

#[test]
fn stonedun_windows_denied_replacement_keeps_original_settings_and_owner_unchanged() {
    let (_root, store, saved, original) = fixture();
    let old = fs::read(&store.path).unwrap();
    let held = OpenOptions::new().read(true).share_mode(3).open(&store.path).unwrap();
    assert!(store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).is_err());
    assert_eq!(fs::read(&store.path).unwrap(), old);
    drop(held);
    assert_eq!(store.snapshot().unwrap().revision, saved.revision);
    original.recheck_current().unwrap();
    original.check_result_custody().unwrap();
}

fn pending_path(store: &Store) -> PathBuf {
    store.path.with_file_name(format!(
        "{}.publication-pending.json", store.path.file_name().unwrap().to_str().unwrap(),
    ))
}

fn pending(store: &Store) -> Value {
    serde_json::from_slice(&fs::read(pending_path(store)).unwrap()).unwrap()
}

fn evidence_path(marker: &Value, key: &str) -> PathBuf {
    PathBuf::from(marker[key].as_str().unwrap())
}

fn assert_no_second_publication(
    store: &Store, saved: &Snapshot, original: &stonedun::Original, expected_calls: usize,
) {
    assert!(store.snapshot().is_err());
    assert!(Store::new(store.path.clone()).snapshot().is_err());
    assert!(store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":1}),
    ).is_err());
    let source = store.path.parent().unwrap().join("legacy");
    assert!(store.import_folder(saved.revision.as_deref(), &source).is_err());
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();
    assert_eq!(publication::native_calls(), expected_calls);
}

fn assert_stage_and_recovery(marker: &Value, old: &[u8]) {
    let stage = fs::read(evidence_path(marker, "stage")).unwrap();
    assert_eq!(digest(&stage), marker["new"]["sha256"].as_str().unwrap());
    let recovery = fs::read(evidence_path(marker, "recovery")).unwrap();
    assert_eq!(recovery, old);
    assert_eq!(digest(&recovery), marker["old"]["sha256"].as_str().unwrap());
    assert_eq!(marker["schema"], 1);
    assert_eq!(marker["nonce"].as_str().unwrap().len(), 32);
    let serialized = serde_json::to_string(marker).unwrap();
    assert!(!serialized.contains("max_sweep"));
    assert!(!serialized.contains("dpapi-user-v1:"));
}

#[test]
fn persist04_simulated1176_retains_marker_stage_recovery_and_blocks_another_publication() {
    let (_root, store, saved, original) = fixture();
    let old = fs::read(&store.path).unwrap();
    let before = publication::native_calls();
    let fault = publication::inject(publication::NativeFault::Partial1176);
    assert!(store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).is_err());
    drop(fault);
    assert_eq!(fs::read(&store.path).unwrap(), old);
    let marker = pending(&store);
    assert_stage_and_recovery(&marker, &old);
    // With a native backup name,1176 may leave both original names unchanged.
    assert!(!evidence_path(&marker, "backup").exists());
    let retained_marker = fs::read(pending_path(&store)).unwrap();
    assert_no_second_publication(&store, &saved, &original, before + 1);
    assert_eq!(fs::read(pending_path(&store)).unwrap(), retained_marker);
}

#[test]
fn persist04_simulated1177_missing_target_never_becomes_defaults_and_keeps_native_backup() {
    let (_root, store, saved, original) = fixture();
    let old = fs::read(&store.path).unwrap();
    let mut held = File::open(&store.path).unwrap();
    let before = publication::native_calls();
    let fault = publication::inject(publication::NativeFault::Partial1177);
    assert!(store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).is_err());
    drop(fault);
    assert!(!store.path.exists());
    let marker = pending(&store);
    assert_stage_and_recovery(&marker, &old);
    assert_eq!(fs::read(evidence_path(&marker, "backup")).unwrap(), old);
    held.seek(SeekFrom::Start(0)).unwrap();
    let mut retained = Vec::new();
    held.read_to_end(&mut retained).unwrap();
    assert_eq!(retained, old);
    assert_no_second_publication(&store, &saved, &original, before + 1);
    assert!(!store.path.exists());
    assert!(pending_path(&store).exists());
}

#[test]
fn persist04_success_corroborates_active_bytes_and_retains_both_original_backups() {
    let (root, store, saved, original) = fixture();
    let old = fs::read(&store.path).unwrap();
    let before = publication::native_calls();
    let changed = store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).unwrap();
    assert_eq!(publication::native_calls(), before + 1);
    assert!(!pending_path(&store).exists());
    assert_eq!(store.snapshot().unwrap().revision, changed.revision);
    assert_eq!(fs::read(root.path().join(format!("settings-{}.recovery", digest(&old)))).unwrap(), old);
    let backups: Vec<_> = fs::read_dir(root.path()).unwrap().map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with(".settings-native-"))
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), old);
    assert!(fs::read_dir(root.path()).unwrap().all(|entry| {
        !entry.unwrap().file_name().to_string_lossy().starts_with(".tmp")
    }));
    assert!(original.recheck_current().is_err());
    original.check_result_custody().unwrap();
}

#[test]
fn persist04_actual_common_denial_clears_only_its_verified_marker_and_keeps_original_revision() {
    let (root, store, saved, original) = fixture();
    let old = fs::read(&store.path).unwrap();
    let before = publication::native_calls();
    let held = OpenOptions::new().read(true).share_mode(3).open(&store.path).unwrap();
    assert!(store.save_task(
        saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).is_err());
    assert_eq!(publication::native_calls(), before + 1);
    assert!(!pending_path(&store).exists());
    assert_eq!(fs::read(&store.path).unwrap(), old);
    assert_eq!(fs::read(root.path().join(format!("settings-{}.recovery", digest(&old)))).unwrap(), old);
    assert!(fs::read_dir(root.path()).unwrap().all(|entry| {
        !entry.unwrap().file_name().to_string_lossy().starts_with(".settings-native-")
    }));
    drop(held);
    assert_eq!(store.snapshot().unwrap().revision, saved.revision);
    original.recheck_current().unwrap();
    original.check_result_custody().unwrap();
}

#[test]
fn persist04_uncorroborated_native_success_keeps_marker_and_never_retries_store_publication() {
    for mode in [
        publication::NativeFault::NewBytesAfterSuccess,
        publication::NativeFault::BackupBytesAfterSuccess,
        publication::NativeFault::MarkerBytesAfterSuccess,
        publication::NativeFault::MarkerIdentityAfterSuccess,
    ] {
        let (root, store, saved, original) = fixture();
        let old = fs::read(&store.path).unwrap();
        let before = publication::native_calls();
        let fault = publication::inject(mode);
        assert!(store.save_task(
            saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
        ).is_err());
        drop(fault);
        assert!(pending_path(&store).exists());
        assert_eq!(fs::read(root.path().join(format!("settings-{}.recovery", digest(&old)))).unwrap(), old);
        assert_no_second_publication(&store, &saved, &original, before + 1);
    }
}

#[test]
fn persist04_corrupt_and_unrecognized_stale_marker_block_reads_save_import_and_new_owner() {
    for raw in [b"{broken".as_slice(), br#"{"schema":99,"target":"another-store"}"#.as_slice()] {
        let (_root, store, saved, original) = fixture();
        let old = fs::read(&store.path).unwrap();
        let before = publication::native_calls();
        fs::write(pending_path(&store), raw).unwrap();
        assert_no_second_publication(&store, &saved, &original, before);
        assert_eq!(fs::read(&store.path).unwrap(), old);
        assert_eq!(fs::read(pending_path(&store)).unwrap(), raw);
    }
}

#[test]
fn persist04_redirected_marker_is_refused_without_touching_its_destination() {
    use std::os::windows::process::CommandExt;
    let (_root, store, saved, original) = fixture();
    let other = tempfile::tempdir().unwrap();
    let sentinel = other.path().join("sentinel");
    fs::write(&sentinel, b"original external temporary evidence").unwrap();
    let before = publication::native_calls();
    let result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/j"]).arg(pending_path(&store)).arg(other.path())
        .creation_flags(0x08000000).output().unwrap();
    assert!(result.status.success());
    assert_no_second_publication(&store, &saved, &original, before);
    assert_eq!(fs::read(sentinel).unwrap(), b"original external temporary evidence");
}

#[test]
fn persist04_copied_valid_marker_cannot_authorize_recovery_of_another_store() {
    let (_first_root, first, first_saved, first_original) = fixture();
    let (_second_root, second, second_saved, second_original) = fixture();
    let before = publication::native_calls();
    let fault = publication::inject(publication::NativeFault::Partial1176);
    assert!(first.save_task(
        first_saved.revision.as_deref(), "stonedun", json!({"max_sweep":0}),
    ).is_err());
    drop(fault);
    let raw = fs::read(pending_path(&first)).unwrap();
    fs::write(pending_path(&second), &raw).unwrap();
    assert_no_second_publication(&first, &first_saved, &first_original, before + 1);
    assert_no_second_publication(&second, &second_saved, &second_original, before + 1);
    assert_eq!(fs::read(pending_path(&first)).unwrap(), raw);
    assert_eq!(fs::read(pending_path(&second)).unwrap(), raw);
}
