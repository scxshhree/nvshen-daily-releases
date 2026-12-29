use super::*;
use crate::{
    care::runtime_store::{self, legacy_reconcile},
    history,
    login::service::{LegacyCareKind, LegacyCareRead},
    receipts, scheduler, settings, spending,
};
use serde_json::{json, Value};
use std::ffi::OsStr;

fn seed_workspace(root: &Path, legacy: &Path) -> Result<(settings::Store, [PathBuf; 2])> {
    const ACCOUNT: &str = "rollback-preflight";
    const AT: i64 = 1_800_000_000;
    let role = crate::accounts::Binding {
        rid: 7122,
        server_id: "ns_300".into(),
        name: "Rollback fixture".into(),
    };
    let identity =
        spending::identity(ACCOUNT, "gjx", role.rid, &role.server_id).map_err(|e| e.to_string())?;
    let service_date = chrono::DateTime::from_timestamp(AT, 0)
        .ok_or("Invalid fixture time")?
        .with_timezone(&chrono::FixedOffset::east_opt(28_800).ok_or("Invalid fixture timezone")?)
        .format("%Y-%m-%d")
        .to_string();
    let legacy_care = json!({"schema":1,"enabled":false,"roles":{(&identity):{
        "daily_day":service_date,"daily_state":"done",
        "daily_blocked":{"sign":"Unknown sign result","dailygift":"Unknown gift result"}
    }}});
    let legacy_accounts = json!([{
        "account":ACCOUNT,"password":"fixture-password","channel":"gjx","enabled":true,
        "primary_role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name}
    }]);
    fs::write(legacy.join("task_params.json"), b"{}")
        .and_then(|()| fs::write(legacy.join("unattended.lock"), b"0"))
        .and_then(|()| fs::write(legacy.join("accounts_saved.json"), legacy_accounts.to_string()))
        .and_then(|()| fs::write(legacy.join("unattended.json"), legacy_care.to_string()))
        .map_err(|err| err.to_string())?;
    let imported = crate::legacy_attach::attach(root, legacy, || Ok(()))?;
    let store = settings::Store::new(root.join("settings-v1.protected"));
    let saved = store.save_preset(imported.settings.revision.as_deref(), "Rollback fixture".into())?;
    let preset = saved
        .presets
        .keys()
        .next()
        .ok_or("Missing fixture preset")?;
    let changed = store.save_task(
        saved.revision.as_deref(),
        "resources",
        json!({"show_zero":true}),
    )?;
    store.apply_preset(changed.revision.as_deref(), preset)?;

    let account = imported.accounts.accounts.first().ok_or("Missing fixture account")?;
    let caretaker = runtime_store::Store::new(root.join("caretaker.protected"))?;
    let before = caretaker.snapshot()?;
    let check = legacy_reconcile::Check::capture(
        &caretaker, legacy, account,
        before.revision.as_deref().ok_or("Missing fixture caretaker revision")?,
        LegacyCareKind::Daily,
    )?;
    // Persist the new event format without making a network request.
    check.commit(&LegacyCareRead {
        server_day: spending::server_day(AT).map_err(|e| e.to_string())?,
        at: AT,
        resolved: vec!["sign"],
        release: false,
        detail: "Fixture sign already confirmed".into(),
        queries: vec![json!({"command":14100,"sequence":1,"reply":{"status":1}})],
    }, &|| Ok(()))?;
    if caretaker.snapshot()?.revision == before.revision {
        return Err("Missing fixture caretaker event".into());
    }
    drop(check);

    let schedule = scheduler::Store::new(root.join("scheduler-v1.json"));
    let saved = schedule.save(None, scheduler::Edit {
        id: None, name: "Rollback fixture".into(), enabled: true, mode: "daily".into(),
        time: "08:00".into(), interval_min: 0, days: (0..7).collect(), tasks: vec!["sign".into()],
        account_ids: vec![account.id.clone()], timezone_offset_seconds: 28_800, catch_up: true,
    }, AT)?;
    let id = &saved.rows.first().ok_or("Missing fixture schedule")?.id;
    let dispatch = schedule.reserve(saved.revision.as_deref(), id, vec![scheduler::Target {
        account_id: account.id.clone(), rid: role.rid, server_id: role.server_id.clone(),
    }], AT, true)?;
    let unknown = schedule.finish(&dispatch, scheduler::Finish::Unknown, AT)?;
    schedule.set_enabled(unknown.revision.as_deref(), id, false, AT)?;

    let mut record =
        history::Record::failed_attempt(&role, vec!["mail".into()], "Interrupted".into());
    record.results.push(history::Outcome {
        task: "mail".into(),
        kind: crate::free_rewards::Kind::Pending,
        done: 0,
        remaining_rewards: 0,
        detail: "Awaiting verification".into(),
        observations: vec![],
    });
    record.verification.push(history::Verification {
        task: "mail".into(),
        write_result_unknown: true,
        mirror_finalization_pending: false,
    });
    history::Store::new(&root.join(history::migration::LEAF)).append(&record)?;

    let ledger = store
        .legacy_source()?
        .ok_or("Missing fixture ledger source")?
        .join("diamond_spending.sqlite3");
    let gate = spending::Gate::new(
        &ledger,
        ACCOUNT,
        "gjx",
        role.rid,
        &role.server_id,
        spending::Policy::default(),
    )
    .map_err(|e| e.to_string())?;
    let mut confirmed = gate
        .begin("dispatch", 30, 5000, AT, spending::Options::default())
        .map_err(|e| e.to_string())?;
    confirmed.mark_sent(AT).map_err(|e| e.to_string())?;
    confirmed.confirm(30, 4).map_err(|e| e.to_string())?;
    let mut pending = gate
        .begin("dispatch", 40, 5000, AT, spending::Options::default())
        .map_err(|e| e.to_string())?;
    pending.mark_sent(AT).map_err(|e| e.to_string())?;
    drop(pending);

    let rewards = root.join("free-rewards-v1.sqlite3");
    let journal = receipts::Journal::new(&rewards);
    let mut reward = journal.reserve(
        &identity,
        receipts::FreeAction::DailyGift,
        "rollback-preflight",
        AT,
        &json!({"status":0}),
    )?;
    // The real install guard fences unresolved reward attempts.
    reward.cancel_unsent()?;
    Ok((store, [ledger, rewards]))
}

pub(super) fn run(exe: &Path, sha: &OsStr, sequence: &OsStr, architecture: &OsStr) -> Result<()> {
    let expected = sha
        .to_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or("Invalid rollback EXE SHA-256")?;
    let sequence = sequence
        .to_str()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| (1..=9_007_199_254_740_991).contains(n))
        .ok_or("Invalid rollback sequence")?;
    let architecture: Architecture = serde_json::from_value(Value::String(
        architecture
            .to_str()
            .ok_or("Invalid rollback architecture")?
            .into(),
    ))
    .map_err(|_| "Invalid rollback architecture")?;
    if architecture != Architecture::current()? || !exe.is_absolute() {
        return Err("Rollback preflight requires an absolute local EXE path and a matching helper architecture".into());
    }
    let exe = canonical_exe(exe)?;
    architecture.check_pe(&exe)?;
    let scratch = tempfile::Builder::new()
        .prefix("rollback-workspace-")
        .tempdir_in(exe.parent().ok_or("Missing rollback EXE directory")?)
        .map_err(|e| e.to_string())?;
    let root = fs::canonicalize(scratch.path()).map_err(|e| e.to_string())?;
    let payload = root.join("payload.exe");
    // Test the standalone EXE away from any neighboring application DLLs.
    fs::hard_link(&exe, &payload).map_err(|e| format!("Cannot isolate rollback EXE: {e}"))?;
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let folder = root.join("app_updates").join("tauri-v1").join(&nonce);
    let profile = root.join("child-profile");
    let data = root.join("data");
    let legacy = root.join("legacy");
    fs::create_dir_all(&folder)
        .and_then(|()| fs::create_dir(&profile))
        .and_then(|()| fs::create_dir(&data))
        .and_then(|()| fs::create_dir(&legacy))
        .map_err(|e| e.to_string())?;
    let (store, [ledger, rewards]) = seed_workspace(&data, &legacy)?;
    let guard = store.guildboss_replacement_guard()?;
    let source = guard.update_source()?;
    let workspace = Workspace::capture_with_automation(&data, &source)?;
    let proof = ProtectedSource {
        schema: AUTOMATION_PROOF_SCHEMA,
        request: json!({"nonce":nonce, "sha256":expected, "sequence":sequence, "architecture":architecture}),
        source,
        workspace: Some(workspace),
    };
    write_source_proof(&folder, &proof)?;
    let (_, stamp) = read_source_proof(&folder, None)?;
    let settings = guard
        .protected_settings()
        .ok_or("Missing protected fixture settings")?;
    let journals = [hash(&ledger)?, hash(&rewards)?];
    validate_exe(
        &payload,
        &folder,
        &nonce,
        expected,
        architecture,
        sequence,
        Some(settings),
        Some(&stamp),
        Some(&profile),
    )?;
    guard.recheck()?;
    proof.recheck_workspace()?;
    if journals != [hash(&ledger)?, hash(&rewards)?] {
        return Err("Rollback EXE changed fixture transaction journals".into());
    }
    drop(guard);
    scratch.close().map_err(|e| e.to_string())?;
    let receipt = json!({
        "schema":1, "sha256":expected, "sequence":sequence, "architecture":architecture,
        "workspaceSchema":AUTOMATION_CHECK_SCHEMA, "protectedSourceSchema":AUTOMATION_PROOF_SCHEMA,
    });
    writeln!(std::io::stdout().lock(), "{receipt}").map_err(|e| e.to_string())
}

#[cfg(test)]
#[test]
#[ignore = "requires exact Windows EXEs and an offline publisher-signed rollback policy"]
fn publisher_signed_rollback_uses_installed_exes_and_reopens_new_automation_data() {
    publisher_signed_replacement(
        "NVSHEN_SIGNED_REHEARSAL_INSTALLED",
        "NVSHEN_SIGNED_REHEARSAL_CURRENT_POLICY",
        "NVSHEN_SIGNED_REHEARSAL_ROLLBACK",
        "NVSHEN_SIGNED_REHEARSAL_ROLLBACK_DOCS",
        true,
    );
}

#[cfg(test)]
#[test]
#[ignore = "requires exact Windows EXEs and the publisher-signed optional upgrade policy"]
fn publisher_signed_optional_upgrade_uses_the_previous_exe_helper() {
    publisher_signed_replacement(
        "NVSHEN_SIGNED_UPGRADE_INSTALLED",
        "NVSHEN_SIGNED_UPGRADE_CURRENT_POLICY",
        "NVSHEN_SIGNED_UPGRADE_PAYLOAD",
        "NVSHEN_SIGNED_UPGRADE_DOCS",
        false,
    );
}

#[cfg(test)]
fn publisher_signed_replacement(
    installed_env: &str,
    current_policy_env: &str,
    payload_env: &str,
    docs_env: &str,
    rollback: bool,
) {
    use crate::policy::version::VerifiedPolicy;
    use std::process::Child;

    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    impl OwnedChild {
        fn wait(&mut self, seconds: u64) {
            let deadline = Instant::now() + Duration::from_secs(seconds);
            loop {
                if let Some(status) = self.0.try_wait().unwrap() {
                    assert!(status.success(), "{status}");
                    return;
                }
                assert!(Instant::now() < deadline, "isolated update process timed out");
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }

    let input = |name| PathBuf::from(std::env::var_os(name).expect(name));
    let installed = input(installed_env);
    let previous = fs::read(input(current_policy_env)).unwrap();
    let payload = input(payload_env);
    let docs = input(docs_env);
    let policy = fs::read(docs.join("update-policy.json")).unwrap();
    let artifact = fs::read(docs.join("tauri-artifact.json")).unwrap();
    let current = VerifiedPolicy::parse(&previous).unwrap();
    let installed_sequence = current.release().sequence;
    let old_hash = hash(&installed).unwrap();
    assert_eq!(old_hash, current.release().sha256);
    let architecture = Architecture::current().unwrap();
    let update =
        VerifiedUpdate::parse(&policy, &artifact, installed_sequence, architecture, Some(&previous))
            .unwrap();
    assert_eq!(update.rollback(), rollback);
    if !rollback {
        assert!(update.release.sequence > installed_sequence);
        assert!(!update.required() && !update.allows_rollback());
        assert_eq!(update.minimum_sequence(), current.minimum_sequence());
    }
    assert_eq!(hash(&payload).unwrap(), update.release.sha256);

    let scratch = tempfile::Builder::new().prefix("signed-replacement-").tempdir().unwrap();
    let root = fs::canonicalize(scratch.path()).unwrap();
    let target = root.join("NvshenDaily.exe");
    let update_root = update_root_path(&target).unwrap();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let folder = update_root.join(&nonce);
    let helper = folder.join("helper.exe");
    let data = root.join("data");
    let legacy = root.join("legacy");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir(&data).unwrap();
    fs::create_dir(&legacy).unwrap();
    copy_exact(&installed, &target, &old_hash).unwrap();
    copy_exact(&installed, &helper, &old_hash).unwrap();
    copy_exact(&payload, &folder.join("payload.exe"), &update.release.sha256).unwrap();
    let previous_document: Value = serde_json::from_slice(&previous).unwrap();
    atomic_json(&update_root.join("last-policy.json"), &previous_document).unwrap();

    // Keep the exact installed image alive on a private selfcheck input pipe.
    // The production helper must capture that process before touching the EXE.
    let mut parent_command = Command::new(&target);
    parent_command.args(["--tauri-update-selfcheck"]).arg(folder.join("selfcheck-parent.json"))
        .args([nonce.as_str(), "absent"]);
    hidden(&mut parent_command);
    let mut parent = OwnedChild(parent_command.stdin(Stdio::piped()).spawn().unwrap());
    let process = process::Identity::inspect(parent.0.id()).unwrap();
    let (store, [ledger, rewards]) = seed_workspace(&data, &legacy).unwrap();
    let history = data.join(history::migration::LEAF);
    let files = [&ledger, &rewards, &history, &data.join("caretaker-events.sqlite3"),
        &data.join("scheduler-v1.json")];
    let before = files.map(|p| hash(p).unwrap());
    let guard = store.guildboss_replacement_guard().unwrap();
    let source = guard.update_source().unwrap();
    let workspace = Workspace::capture_with_automation(&data, &source).unwrap();
    let request = Request {
        schema: 1,
        target: target.clone(),
        old_sha256: old_hash.clone(),
        installed_sequence,
        policy: serde_json::from_slice(&policy).unwrap(),
        artifact: serde_json::from_slice(&artifact).unwrap(),
        architecture,
        process,
        nonce: nonce.clone(),
        restart: false,
    };
    let path = folder.join("request.json");
    atomic_json(&path, &request).unwrap();
    let pending = Pending {
        path: path.clone(), folder: folder.clone(), root: update_root, request, update,
    };
    bind_pending_source(&pending, source.clone(), Some(workspace)).unwrap();
    drop(guard);
    let mut helper_command = Command::new(&helper);
    helper_command.arg("--apply-tauri-update").arg(&path).current_dir(&folder);
    hidden(&mut helper_command);
    let mut update_helper = OwnedChild(helper_command.spawn().unwrap());
    let ready = folder.join("ready.json");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready.is_file() {
        assert!(update_helper.0.try_wait().unwrap().is_none(), "release helper exited before ready");
        assert!(Instant::now() < deadline, "release helper never captured the parent");
        std::thread::sleep(Duration::from_millis(25));
    }
    let ready: Value = serde_json::from_slice(&fs::read(ready).unwrap()).unwrap();
    assert_eq!(ready["nonce"], nonce);
    assert_eq!(ready["parentCaptured"], true);
    assert_eq!(hash(&target).unwrap(), old_hash);
    drop(parent.0.stdin.take());
    parent.wait(15);
    update_helper.wait(90);

    let receipt: ApplyReceipt = serde_json::from_slice(&fs::read(folder.join("result.json")).unwrap()).unwrap();
    assert!(receipt.passed && !receipt.rolled_back && receipt.cleanup_error.is_none(), "{receipt:?}");
    assert_eq!(receipt.sequence, pending.update.release.sequence);
    assert_eq!(hash(&target).unwrap(), pending.update.release.sha256);
    assert_eq!(hash(&installed).unwrap(), old_hash);
    assert_eq!(files.map(|p| hash(p).unwrap()), before);
    let (proof, _) = source_proof(&pending).unwrap();
    proof.workspace.unwrap().probe(&source).unwrap();
}
