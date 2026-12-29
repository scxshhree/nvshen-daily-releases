use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use serde_json::{json, Value};

fn pe(marker: u8) -> Vec<u8> {
    let mut bytes = vec![marker; 128];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&64u32.to_le_bytes());
    bytes[64..68].copy_from_slice(b"PE\0\0");
    for (at, value) in [(68, 0x8664u16), (84, 2), (86, 2), (88, 0x20b)] {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn identity(target: &Path, id: u32) -> process::Identity {
    let mut value = serde_json::to_value(process::Identity::fixture(target)).unwrap();
    value["pid"] = json!(id);
    value["created"] = json!(id as u64 + 100);
    serde_json::from_value(value).unwrap()
}
struct Fixture {
    ctx: Context,
    key: SigningKey,
}
impl Fixture {
    fn at(directory: &Path) -> Self {
        let target = directory.join("application.exe");
        fs::write(&target, pe(0)).unwrap();
        let target = canonical_exe(&target).unwrap();
        let root = root_for(&target).unwrap();
        Self {
            ctx: Context {
                process: identity(&target, 100),
                old_hash: hash(&target).unwrap(),
                installed: 202611130001,
                target,
                root,
            },
            key: SigningKey::from_bytes(&rand::random::<[u8; 32]>()),
        }
    }
    fn documents(&self, sequence: u64, bytes: &[u8]) -> (Value, Value) {
        fn sign(value: &mut Value, key: &SigningKey) {
            let canonical = crate::policy::version::canonical(value).unwrap();
            value["signature"] = json!(STANDARD.encode(key.sign(&canonical).to_bytes()));
        }
        let mut release = json!({"schema":1,"product":"nvshen-daily","version":"0.3.0","build":"retention-fixture","sequence":sequence,"size":bytes.len(),"sha256":digest(bytes),
            "url":"https://github.com/scxshhree/nvshen-daily-releases/releases/download/test/tauri.exe","notes":"","published_at":1,"signature":""});
        sign(&mut release, &self.key);
        let mut policy = json!({"schema":1,"product":"nvshen-daily","revision":sequence,"minimum_sequence":1,"allow_rollback":false,"release":release,"signature":""});
        sign(&mut policy, &self.key);
        let mut artifact = json!({"schema":1,"product":"nvshen-daily","runtime":"tauri-2","platform":"windows","architecture":"x86_64","sequence":sequence,"release_sha256":digest(bytes),"signature":""});
        sign(&mut artifact, &self.key);
        (policy, artifact)
    }
    fn validate(&self, request: &Request) -> Result<VerifiedUpdate> {
        verified(request, &self.key.verifying_key())
    }
    fn stage(
        &self,
        index: u32,
        sequence: u64,
        marker: u8,
        owner: u32,
    ) -> (PathBuf, VerifiedUpdate) {
        let id = format!("{index:032x}");
        let folder = self.ctx.root.join(&id);
        fs::create_dir(&folder).unwrap();
        let bytes = pe(marker);
        let (policy, artifact) = self.documents(sequence, &bytes);
        let artifact = serde_json::from_value(artifact).unwrap();
        let request = Request {
            schema: 1,
            target: self.ctx.target.clone(),
            old_sha256: self.ctx.old_hash.clone(),
            installed_sequence: self.ctx.installed,
            policy,
            artifact,
            architecture: Architecture::X86_64,
            process: identity(&self.ctx.target, owner),
            nonce: id,
            restart: false,
        };
        fs::write(folder.join("payload.exe"), bytes).unwrap();
        atomic_json(&folder.join("request.json"), &request).unwrap();
        let update = self.validate(&request).unwrap();
        (folder, update)
    }
    fn backup(&self, index: u32, old_version: u64, old_bytes: &[u8], current: bool) -> PathBuf {
        self.backup_at(index,index,old_version,old_bytes,current)
    }
    fn backup_at(&self, index:u32, instant:u32, old_version:u64, old_bytes:&[u8], current:bool) -> PathBuf {
        let (folder, update) = self.stage(index, old_version + 1000, 9, 200);
        let path = folder.join("request.json");
        let mut request: Request = serde_json::from_slice(&limited_json(&path).unwrap()).unwrap();
        request.installed_sequence = old_version;
        request.old_sha256 = digest(old_bytes);
        atomic_json(&path, &request).unwrap();
        let backups = self.ctx.root.join("backups");
        fs::create_dir_all(&backups).unwrap();
        let backup = backups.join(format!(
            "previous-20261113000000{instant:09}-{}.exe",
            request.nonce
        ));
        fs::write(&backup, old_bytes).unwrap();
        atomic_json(
            &folder.join("replacement-journal.json"),
            &json!({"schema":1,"target":self.ctx.target,"backup":backup,"nonce":request.nonce,
            "oldSha256":request.old_sha256,"newSha256":update.manifest().sha256}),
        )
        .unwrap();
        if !current {
            atomic_json(
                &folder.join("result.json"),
                &super::super::apply::ApplyReceipt {
                    passed: true,
                    rolled_back: false,
                    sequence: update.manifest().sequence,
                    error: None,
                    cleanup_error: None,
                },
            )
            .unwrap();
        }
        let helper = identity(&folder.join("helper.exe"), 900 + index);
        atomic_json(
            &folder.join("ready.json"),
            &json!({"nonce":request.nonce,"parentCaptured":true,"helperProcess":helper}),
        )
        .unwrap();
        backup
    }
}
fn verified(request: &Request, key: &VerifyingKey) -> Result<VerifiedUpdate> {
    VerifiedUpdate::fixture_parse(
        &serde_json::to_vec(&request.policy).unwrap(),
        &serde_json::to_vec(&request.artifact).unwrap(),
        request.installed_sequence,
        request.architecture,
        key,
    )
}
fn count_payloads(root: &Path) -> usize {
    fs::read_dir(root)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().join("payload.exe").is_file())
        .count()
}

#[test]
fn updater_retention_same_signed_package_reuses_owned_stage_and_removes_duplicate_payload_only() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (a, update) = f.stage(1, f.ctx.installed + 1, 1, 100);
    let (b, _) = f.stage(2, f.ctx.installed + 1, 1, 100);
    let reused = reuse(&f.ctx, &update, &|r| f.validate(r), &|owner| {
        Ok(owner == &f.ctx.process)
    })
    .unwrap()
    .unwrap();
    assert_eq!(reused.request, a.join("request.json"));
    assert_eq!(count_payloads(&f.ctx.root), 1);
    assert!(b.join("request.json").exists());
    assert!(b.join("retention.json").exists());
}
#[test]
fn updater_retention_keeps_latest_five_distinct_signed_versions_and_all_requests() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let mut last = None;
    for n in 1..=8 {
        last = Some(f.stage(n, f.ctx.installed + n as u64, n as u8, 200));
    }
    reuse(&f.ctx, &last.unwrap().1, &|r| f.validate(r), &|_| Ok(false)).unwrap();
    assert_eq!(count_payloads(&f.ctx.root), 5);
    for n in 1..=8 {
        let folder = f.ctx.root.join(format!("{n:032x}"));
        assert!(folder.join("request.json").exists());
        assert_eq!(folder.join("payload.exe").exists(), n >= 4);
    }
}
#[test]
fn updater_retention_fresh_process_adopts_only_proven_exited_owner_and_keeps_original_request() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 200);
    let before = fs::read(folder.join("request.json")).unwrap();
    reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .unwrap();
    let request: Request =
        serde_json::from_slice(&fs::read(folder.join("request.json")).unwrap()).unwrap();
    assert_eq!(request.process, f.ctx.process);
    let evidence = fs::read_dir(&folder)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .find(|entry| entry.file_name().to_string_lossy().starts_with("recovery-"))
        .unwrap();
    let value: Value = serde_json::from_slice(&fs::read(evidence.path()).unwrap()).unwrap();
    assert_eq!(value["previousRequestSha256"], digest(&before));
}
#[test]
fn updater_retention_terminal_stage_moves_verified_bytes_to_new_nonce_without_erasing_old_ready_or_result(
) {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 200);
    let old_request = fs::read(folder.join("request.json")).unwrap();
    atomic_json(&folder.join("ready.json"),&json!({"nonce":format!("{:032x}",1),"parentCaptured":true,"helperProcess":identity(&folder.join("helper.exe"),700)})).unwrap();
    let result = super::super::apply::ApplyReceipt {
        passed: false,
        rolled_back: true,
        sequence: update.manifest().sequence,
        error: Some("postcheck failed".into()),
        cleanup_error: None,
    };
    atomic_json(&folder.join("result.json"), &result).unwrap();
    let old_result = fs::read(folder.join("result.json")).unwrap();
    let stage = reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .unwrap();
    assert_ne!(stage.request.parent().unwrap(), folder);
    assert!(!folder.join("payload.exe").exists());
    assert_eq!(count_payloads(&f.ctx.root), 1);
    assert_eq!(fs::read(folder.join("request.json")).unwrap(), old_request);
    assert_eq!(fs::read(folder.join("result.json")).unwrap(), old_result);
    assert!(folder.join("ready.json").exists());
}
#[test]
fn updater_retention_stage_os_lease_blocks_adoption_until_original_helper_returns() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 100);
    let lease = helper_lease(&folder).unwrap();
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .is_none());
    assert!(folder.join("payload.exe").exists());
    drop(lease);
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .is_some());
}
#[test]
fn updater_retention_does_not_adopt_another_live_process_or_active_helper() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 300);
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(true))
        .unwrap()
        .is_none());
    assert!(folder.join("payload.exe").exists());
    let helper_bytes = pe(0);
    fs::write(folder.join("helper.exe"), &helper_bytes).unwrap();
    atomic_json(
        &folder.join("result.json"),
        &super::super::apply::ApplyReceipt {
            passed: true,
            rolled_back: false,
            sequence: update.manifest().sequence,
            error: None,
            cleanup_error: None,
        },
    )
    .unwrap();
    atomic_json(&folder.join("ready.json"),&json!({"nonce":"00000000000000000000000000000001","parentCaptured":true,"helperProcess":identity(&folder.join("helper.exe"),500)})).unwrap();
    let helper = identity(&folder.join("helper.exe"), 500);
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|owner| Ok(
        owner == &helper
    ))
    .unwrap()
    .is_none());
    assert_eq!(fs::read(folder.join("helper.exe")).unwrap(), helper_bytes);
}
#[test]
fn updater_retention_foreign_target_malformed_nonce_and_tampered_bytes_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 200);
    let original = fs::read(folder.join("payload.exe")).unwrap();
    let mut request: Request =
        serde_json::from_slice(&limited_json(&folder.join("request.json")).unwrap()).unwrap();
    request.target = dir.path().join("foreign.exe");
    atomic_json(&folder.join("request.json"), &request).unwrap();
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .is_none());
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), original);
    request.target = f.ctx.target.clone();
    request.nonce = "f".repeat(32);
    atomic_json(&folder.join("request.json"), &request).unwrap();
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .is_none());
    request.nonce = format!("{:032x}", 1);
    atomic_json(&folder.join("request.json"), &request).unwrap();
    fs::write(folder.join("payload.exe"), b"changed").unwrap();
    assert!(reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap()
        .is_none());
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), b"changed");
}
#[test]
fn updater_retention_failed_download_removes_its_payload_but_preserves_signed_request_and_error() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 100);
    let request = fs::read(folder.join("request.json")).unwrap();
    fs::write(folder.join("unrelated.txt"), b"keep").unwrap();
    failed_download(&folder, &update, "fixture cancelled").unwrap();
    assert!(!folder.join("payload.exe").exists());
    assert_eq!(fs::read(folder.join("request.json")).unwrap(), request);
    assert!(folder.join("download-error.json").exists());
    assert_eq!(fs::read(folder.join("unrelated.txt")).unwrap(), b"keep");
}
#[test]
fn updater_retention_old_backups_are_five_distinct_hashes_and_current_recovery_copy_survives() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let mut backups = Vec::new();
    for n in 1..=7 {
        backups.push(f.backup(n, f.ctx.installed + n as u64, &[n as u8], false));
    }
    let current = f.backup(8, f.ctx.installed + 1, &[1], true);
    let duplicate = f.backup(9, f.ctx.installed + 1, &[1], false);
    prune_backups(&f.ctx, Some(&current), &|r| f.validate(r), &|_| Ok(false)).unwrap();
    assert!(current.exists());
    assert!(!duplicate.exists());
    let files = fs::read_dir(f.ctx.root.join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 5);
    let hashes = files
        .iter()
        .map(|file| hash(file).unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(hashes.len(), 5);
}
#[test]
fn updater_retention_keeps_latest_recovery_copies_after_rollback_with_equal_times_and_repeated_bytes() {
    let dir=tempfile::tempdir().unwrap();
    let f=Fixture::at(dir.path());
    // Equal UTC instants for 106 and 107; the journal-bound nonce breaks the
    // tie. The latest 109 copy supersedes an older copy of the same bytes.
    let order=[(105,1),(106,3),(107,3),(108,4),(109,5),(101,6),(109,7),(102,8)];
    let backups:Vec<_>=order.iter().enumerate().map(|(i,&(version,instant))|{
        f.backup_at((i+1) as u32,instant,f.ctx.installed+u64::from(version),&[version],i==7)
    }).collect();
    let current=backups.last().unwrap();
    prune_backups(&f.ctx,Some(current),&|r|f.validate(r),&|_|Ok(false)).unwrap();
    let keep=[false,false,true,true,false,true,true,true];
    for (index,backup) in backups.iter().enumerate() {
        assert_eq!(backup.exists(),keep[index],"{backup:?}");
        let journal=f.ctx.root.join(format!("{:032x}",index+1));
        assert!(journal.join("replacement-journal.json").is_file());
        assert!(journal.join("request.json").is_file());
    }
}

#[test]
fn updater_retention_unknown_and_pending_backup_evidence_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let pending = f.backup(1, f.ctx.installed, &[8], true);
    for n in 2..=8 {
        f.backup(n, f.ctx.installed + n as u64, &[n as u8], false);
    }
    let foreign = f.ctx.root.join("backups/previous-my-copy.exe");
    fs::write(&foreign, b"private-backup").unwrap();
    prune_backups(&f.ctx, None, &|r| f.validate(r), &|_| Ok(false)).unwrap();
    assert!(pending.exists());
    assert_eq!(fs::read(foreign).unwrap(), b"private-backup");
}

#[test]
fn updater_retention_failed_or_active_attempts_do_not_consume_successful_backup_slots() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let successful: Vec<_> = (1..=5)
        .map(|n| f.backup(n, f.ctx.installed + u64::from(n), &[n as u8], false))
        .collect();
    let rolled_back = f.backup(6, f.ctx.installed + 6, &[6], false);
    let failed_folder = f.ctx.root.join(format!("{:032x}", 6));
    let result_path = failed_folder.join("result.json");
    let mut receipt: super::super::apply::ApplyReceipt =
        serde_json::from_slice(&limited_json(&result_path).unwrap()).unwrap();
    receipt.passed = false;
    receipt.rolled_back = true;
    receipt.error = Some("fixture postcheck failure".into());
    atomic_json(&result_path, &receipt).unwrap();
    let failed_result = fs::read(&result_path).unwrap();
    let failed_journal = fs::read(failed_folder.join("replacement-journal.json")).unwrap();
    let pending = f.backup(7, f.ctx.installed + 7, &[5], true);

    prune_backups(&f.ctx, None, &|r| f.validate(r), &|_| Ok(false)).unwrap();

    for (i, path) in successful.iter().enumerate() {
        assert_eq!(fs::read(path).unwrap(), vec![i as u8 + 1]);
    }
    assert_eq!(fs::read(&pending).unwrap(), vec![5]);
    assert!(!rolled_back.exists());
    assert_eq!(fs::read(result_path).unwrap(), failed_result);
    assert_eq!(fs::read(failed_folder.join("replacement-journal.json")).unwrap(), failed_journal);
}

pub(super) fn old_backup_fixture(root: &Path) -> Result<()> {
    let mut f = Fixture::at(root);
    f.ctx.root = root.to_owned();
    for n in 0..9 {
        f.backup(n, f.ctx.installed + n as u64, &[n as u8], false);
    }
    atomic_json(
        &f.ctx.root.join("fixture-public-key.json"),
        &f.key.verifying_key().to_bytes().to_vec(),
    )
}
pub(super) fn old_backup_prune(root: &Path) -> Result<()> {
    let target = canonical_exe(&root.join("application.exe"))?;
    let raw: Vec<u8> =
        serde_json::from_slice(&limited_json(&root.join("fixture-public-key.json"))?)
            .map_err(|e| e.to_string())?;
    let key = VerifyingKey::from_bytes(&raw.try_into().map_err(|_| "fixture public key")?)
        .map_err(|e| e.to_string())?;
    let ctx = Context {
        root: root.to_owned(),
        process: identity(&target, 100),
        old_hash: hash(&target)?,
        installed: 202611130001,
        target,
    };
    prune_backups(&ctx, None, &|request| verified(request, &key), &|_| {
        Ok(false)
    })
}

#[cfg(windows)]
#[test]
fn updater_retention_native_process_ownership_distinguishes_current_exited_and_reused_pid() {
    let target = canonical_exe(&std::env::current_exe().unwrap()).unwrap();
    let current = process::Identity::current(&target).unwrap();
    assert!(current.alive_exact().unwrap());
    let mut value = serde_json::to_value(&current).unwrap();
    value["created"] = json!(value["created"].as_u64().unwrap() + 1);
    let reused: process::Identity = serde_json::from_value(value.clone()).unwrap();
    assert!(!reused.alive_exact().unwrap());
    value["pid"] = json!(u32::MAX);
    let gone: process::Identity = serde_json::from_value(value).unwrap();
    assert!(!gone.alive_exact().unwrap());
}

#[test]
fn updater_retention_damaged_completed_helper_does_not_block_unrelated_stage_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (damaged, old_update) = f.stage(1, f.ctx.installed + 1, 1, 200);
    fs::write(damaged.join("helper.exe"), b"damaged-old-helper").unwrap();
    atomic_json(
        &damaged.join("result.json"),
        &super::super::apply::ApplyReceipt {
            passed: true,
            rolled_back: false,
            sequence: old_update.manifest().sequence,
            error: None,
            cleanup_error: None,
        },
    ).unwrap();
    atomic_json(
        &damaged.join("ready.json"),
        &json!({"nonce":format!("{:032x}",1),"parentCaptured":true,"helperProcess":identity(&damaged.join("helper.exe"),700)}),
    ).unwrap();
    let (good, update) = f.stage(2, f.ctx.installed + 2, 2, 100);
    let reused = reuse(&f.ctx, &update, &|r| f.validate(r), &|_| Ok(false))
        .unwrap().unwrap();
    assert_eq!(reused.request, good.join("request.json"));
    assert_eq!(fs::read(damaged.join("helper.exe")).unwrap(), b"damaged-old-helper");
    assert!(damaged.join("request.json").exists());
    assert!(damaged.join("payload.exe").exists());
    let report: Value = serde_json::from_slice(
        &fs::read(f.ctx.root.join("last-retention.json")).unwrap(),
    ).unwrap();
    assert_eq!(report["warnings"].as_array().unwrap().len(), 1);
}

#[test]
fn updater_retention_completed_cleanup_checks_all_auxiliary_bytes_before_any_removal() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::at(dir.path());
    let (folder, update) = f.stage(1, f.ctx.installed + 1, 1, 200);
    let old_bytes = fs::read(&f.ctx.target).unwrap();
    fs::write(folder.join("helper.exe"), &old_bytes).unwrap();
    fs::write(folder.join("replacement.exe"), b"damaged-replacement").unwrap();
    atomic_json(
        &folder.join("result.json"),
        &super::super::apply::ApplyReceipt {
            passed: false,
            rolled_back: true,
            sequence: update.manifest().sequence,
            error: Some("rolled back".into()),
            cleanup_error: None,
        },
    ).unwrap();
    atomic_json(
        &folder.join("ready.json"),
        &json!({"nonce":format!("{:032x}",1),"parentCaptured":true,"helperProcess":identity(&folder.join("helper.exe"),700)}),
    ).unwrap();
    let warnings = cleanup_completed(&f.ctx, &|r| f.validate(r), &|_| Ok(false)).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(fs::read(folder.join("helper.exe")).unwrap(), old_bytes);
    assert_eq!(fs::read(folder.join("replacement.exe")).unwrap(), b"damaged-replacement");
    assert!(folder.join("request.json").exists());
    assert!(folder.join("result.json").exists());
}
