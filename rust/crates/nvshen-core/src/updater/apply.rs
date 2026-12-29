use super::*;
use download::Request;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    io::Seek,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(windows)]
mod legacy_selfcheck;
#[cfg(windows)]
mod publisher_preflight;
#[cfg(windows)]
pub(super) mod recovery;
mod workspace;
use workspace::Workspace;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyReceipt {
    pub passed: bool,
    pub rolled_back: bool,
    pub sequence: u64,
    pub error: Option<String>,
    pub cleanup_error: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalCheck {
    schema: u8,
    runtime: String,
    architecture: Architecture,
    nonce: String,
    sha256: String,
    sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settings_stamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace_stamp: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProtectedSource {
    schema: u8,
    request: serde_json::Value,
    source: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<Workspace>,
}
const JOURNAL_PROOF_SCHEMA: u8 = 2;
const JOURNAL_CHECK_SCHEMA: u8 = 4;
const AUTOMATION_PROOF_SCHEMA: u8 = 3;
const AUTOMATION_CHECK_SCHEMA: u8 = 5;

impl ProtectedSource {
    fn workspace_check_schema(&self, workspace: &Workspace) -> Result<u8> {
        match (self.schema, workspace.has_automation()) {
            (1, false) => Ok(3),
            (JOURNAL_PROOF_SCHEMA, false) => Ok(JOURNAL_CHECK_SCHEMA),
            (AUTOMATION_PROOF_SCHEMA, true) => Ok(AUTOMATION_CHECK_SCHEMA),
            _ => Err("候选程序的原数据来源范围与版本不匹配".into()),
        }
    }

    fn recheck_workspace(&self) -> Result<()> {
        match &self.workspace {
            Some(workspace) => workspace.current(&self.source),
            None => Ok(()),
        }
    }
}
const SOURCE_PROOF: &str = "guildboss-source.protected";
struct Pending {
    path: PathBuf,
    folder: PathBuf,
    root: PathBuf,
    request: Request,
    update: VerifiedUpdate,
}
fn verify_request(request: &Request) -> Result<VerifiedUpdate> {
    VerifiedUpdate::parse(
        &serde_json::to_vec(&request.policy).map_err(|e| e.to_string())?,
        &serde_json::to_vec(&request.artifact).map_err(|e| e.to_string())?,
        request.installed_sequence,
        request.architecture,
        None,
    )
}

fn load_pending(path: &Path) -> Result<Pending> { load_pending_inner(path, true) }
fn load_pending_inner(path: &Path, verify_payload: bool) -> Result<Pending> {
    let pending = read_pending(path, &verify_request)?;
    if pending.request.installed_sequence != build_sequence()? {
        return Err("更新原程序序列号无效".into());
    }
    accept_policy(&pending.root, &pending.update)?;
    if verify_payload {
        validate_payload(&pending.folder.join("payload.exe"), &pending.update)?;
    }
    Ok(pending)
}

fn read_pending(path: &Path, verify: &impl Fn(&Request) -> Result<VerifiedUpdate>) -> Result<Pending> {
    no_redirect(path)?;
    let path = fs::canonicalize(path).map_err(|e| e.to_string())?;
    let request: Request =
        serde_json::from_slice(&limited_json(&path)?).map_err(|e| e.to_string())?;
    if request.schema != 1
        || request.nonce.len() != 32
        || !request.nonce.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("更新请求格式无效".into());
    }
    let target = canonical_exe(&request.target)?;
    if target != request.target {
        return Err("更新目标路径不是规范路径".into());
    }
    let root = update_root_path(&target)?;
    let folder = root.join(&request.nonce);
    if path != folder.join("request.json") || !folder.is_dir()
        || !request.process.belongs_to(&target)
        || request.old_sha256.len() != 64
        || !request.old_sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("更新请求不在独立暂存目录".into());
    }
    no_redirect(&folder)?;
    let update = verify(&request)?;
    Ok(Pending {
        path,
        folder,
        root,
        request,
        update,
    })
}
fn source_request(pending: &Pending) -> Result<serde_json::Value> {
    let mut value = serde_json::to_value(&pending.request).map_err(|e|e.to_string())?;
    // launch_after_exit owns this one mutable request flag; all identity,
    // nonce, target, old hash, signed policy and artifact fields remain bound.
    value.as_object_mut().ok_or("更新请求不是对象")?.remove("restart");
    Ok(value)
}
fn read_source_proof(folder: &Path, expected: Option<&str>) -> Result<(ProtectedSource, String)> {
    let bytes = limited_json(&folder.join(SOURCE_PROOF))?;
    let stamp = format!("{:x}", Sha256::digest(&bytes));
    if expected.is_some_and(|expected| expected != stamp) {
        return Err("本次原数据来源凭据已变化".into());
    }
    let protected: String = serde_json::from_slice(&bytes)
        .map_err(|_|"更新缺少原受保护设置来源")?;
    let raw = crate::credentials::unprotect(&protected).map_err(|e|e.to_string())?;
    let proof: ProtectedSource = serde_json::from_slice(&raw).map_err(|e|e.to_string())?;
    Ok((proof, stamp))
}
fn source_proof(pending: &Pending) -> Result<(ProtectedSource, String)> {
    let (proof, stamp) = read_source_proof(&pending.folder, None)?;
    let current = match &proof.workspace {
        None => proof.schema == 1 && pending.update.release.sequence >= pending.request.installed_sequence,
        Some(workspace) => proof.workspace_check_schema(workspace)? == AUTOMATION_CHECK_SCHEMA,
    };
    if !current || proof.request != source_request(pending)? {
        return Err("更新受保护来源与本次安装请求不匹配".into());
    }
    Ok((proof, stamp))
}
fn write_source_proof(folder: &Path, proof: &ProtectedSource) -> Result<()> {
    let path = folder.join(SOURCE_PROOF);
    no_redirect(&path)?;
    if path.exists() { return Err("本次更新原设置来源已绑定，未重写".into()); }
    let raw = zeroize::Zeroizing::new(serde_json::to_vec(proof).map_err(|e|e.to_string())?);
    let protected = crate::credentials::protect(&raw).map_err(|e|e.to_string())?;
    atomic_json(&path, &protected)
}
fn bind_pending_source(pending: &Pending, source: serde_json::Value, workspace: Option<Workspace>) -> Result<()> {
    let schema = if workspace.is_some() { AUTOMATION_PROOF_SCHEMA } else { 1 };
    let proof = ProtectedSource { schema, request:source_request(pending)?, source, workspace };
    write_source_proof(&pending.folder, &proof)?;
    let (proof, _) = source_proof(pending)?;
    crate::settings::Store::guildboss_update_source_current(&proof.source)?;
    proof.recheck_workspace()
}
pub(super) fn bind_workspace_source(
    staged: &StagedUpdate, store: &crate::settings::Store,
    guard: &crate::settings::GuildbossReplacementGuard, root: &Path,
) -> Result<()> {
    let pending = load_pending(&staged.request)?;
    let _lock = UpdateLock::acquire(&pending.root)?;
    if staged.sequence != pending.update.release.sequence || staged.sha256 != pending.update.release.sha256 {
        return Err("更新选择已经变化，未绑定来源".into());
    }
    pending.request.process.matches_current(&pending.request.target)?;
    let binding=guard.update_source()?;
    if binding != store.guildboss_update_source()? {return Err("原设置与退出保护来源不一致".into());}
    guard.recheck()?;
    let workspace = Workspace::capture_with_automation(root, &binding)?;
    bind_pending_source(&pending, binding, Some(workspace))?;
    guard.recheck()
}
fn validate_payload(path: &Path, update: &VerifiedUpdate) -> Result<()> {
    no_redirect(path)?;
    if fs::metadata(path).map_err(|e| e.to_string())?.len() != update.release.size
        || hash(path)? != update.release.sha256
    {
        return Err("待更新 EXE 已变化".into());
    }
    update.architecture().check_pe(path)
}
fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
}
fn executable_hold(path: &Path, expected: &str) -> Result<File> {
    no_redirect(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep the verified EXE immutable while CreateProcess and its selfcheck
        // run: same-user path replacement cannot swap in an unsigned program.
        options.share_mode(1);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    if hash(path)? != expected {
        return Err("待执行更新程序已变化".into());
    }
    Ok(file)
}

/// Launch a byte-identical copy of the current executable as a helper. The helper
/// captures a Windows process handle before ready.json is published. The app may
/// then perform its ordinary session shutdown and exit; launch does not exit it.
pub fn launch_after_exit(staged: &StagedUpdate, restart: bool) -> Result<PathBuf> {
    let mut pending = load_pending(&staged.request)?;
    let _lock = UpdateLock::acquire(&pending.root)?;
    #[cfg(windows)]
    recovery::require_clear(&pending)?;
    accept_policy(&pending.root, &pending.update)?;
    pending
        .request
        .process
        .matches_current(&pending.request.target)?;
    if hash(&pending.request.target)? != pending.request.old_sha256
        || staged.sequence != pending.update.release.sequence
        || staged.sha256 != pending.update.release.sha256
    {
        return Err("当前程序或暂存选择已变化".into());
    }
    let (proof, _) = source_proof(&pending)?;
    crate::settings::Store::guildboss_update_source_current(&proof.source)?;
    proof.recheck_workspace()?;
    pending.request.restart = restart;
    atomic_json(&pending.path, &pending.request)?;
    let helper = pending.folder.join("helper.exe");
    if helper.exists() {
        return Err("更新助手已存在，未重复启动".into());
    }
    copy_exact(
        &pending.request.target,
        &helper,
        &pending.request.old_sha256,
    )?;
    let _helper_hold = executable_hold(&helper, &pending.request.old_sha256)?;
    let ready = pending.folder.join("ready.json");
    if ready.exists() {
        return Err("更新助手已准备，未重复启动".into());
    }
    let mut command = Command::new(&helper);
    command
        .arg("--apply-tauri-update")
        .arg(&pending.path)
        .current_dir(&pending.folder);
    hidden(&mut command);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    // Release the launch lock; helper takes it only after the parent exits.
    while start.elapsed() < Duration::from_secs(10) {
        if ready.exists() {
            let value: serde_json::Value =
                serde_json::from_slice(&limited_json(&ready)?).map_err(|e| e.to_string())?;
            if value["nonce"] == pending.request.nonce && value["parentCaptured"] == true {
                return Ok(ready);
            }
            break;
        }
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("更新助手未完成原进程身份确认，未请求退出".into())
}
fn copy_exact(source: &Path, dest: &Path, expected: &str) -> Result<()> {
    no_redirect(source)?;
    no_redirect(dest)?;
    let mut input = File::open(source).map_err(|e| e.to_string())?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|e| e.to_string())?;
    std::io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
    output.flush().map_err(|e| e.to_string())?;
    output.sync_all().map_err(|e| e.to_string())?;
    if hash(dest)? != expected {
        return Err("更新文件复制校验失败".into());
    }
    Ok(())
}
fn settings_input(folder: &Path, raw: Option<&[u8]>) -> Result<(String, Stdio)> {
    let Some(raw) = raw else {
        return Ok(("absent".into(), Stdio::null()));
    };
    // A delete-on-close stdin file avoids a blocked writer if an older EXE
    // exits without reading. The child receives no live settings path.
    let mut input = tempfile::tempfile_in(folder).map_err(|e| e.to_string())?;
    input.write_all(raw).and_then(|()| input.rewind()).map_err(|e| e.to_string())?;
    Ok((format!("{:x}", Sha256::digest(raw)), Stdio::from(input)))
}

fn wait_selfcheck(command: &mut Command) -> Result<()> {
    let mut child = command.spawn().map_err(|e| format!("候选程序自检未启动：{e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    Err("候选程序未通过当前设置自检，请使用兼容版本".into())
}

fn check_report(
    report: &Path,
    nonce: &str,
    expected: &str,
    architecture: Architecture,
    sequence: u64,
    stamp: &str,
    workspace_stamp: Option<&str>,
) -> Result<()> {
    let check = limited_json(report)
        .and_then(|raw| serde_json::from_slice::<LocalCheck>(&raw).map_err(|e| e.to_string()));
    let _ = fs::remove_file(report);
    let check = check.map_err(|_| "候选程序缺少当前设置自检记录")?;
    if check.schema != if workspace_stamp.is_some() { AUTOMATION_CHECK_SCHEMA } else { 2 }
        || check.runtime != "tauri-2"
        || check.nonce != nonce
        || check.sha256 != expected
        || check.architecture != architecture
        || check.sequence != sequence
        || check.settings_stamp.as_deref() != Some(stamp)
        || check.workspace_stamp.as_deref() != workspace_stamp
    {
        return Err("候选程序未核对当前设置或自检身份不匹配".into());
    }
    Ok(())
}

fn validate_exe(
    exe: &Path,
    folder: &Path,
    nonce: &str,
    expected: &str,
    architecture: Architecture,
    sequence: u64,
    settings: Option<&[u8]>,
    workspace_stamp: Option<&str>,
    isolated_profile: Option<&Path>,
) -> Result<()> {
    let _executable_hold = executable_hold(exe, expected)?;
    let _stage = lock_directory(folder)?;
    let report = folder.join(format!("selfcheck-{}.json", uuid::Uuid::new_v4().simple()));
    let (stamp, stdin) = settings_input(folder, settings)?;
    let mut command = Command::new(exe);
    command
        .arg("--tauri-update-selfcheck")
        .arg(&report)
        .arg(nonce)
        .arg(&stamp)
        .current_dir(folder);
    if let Some(workspace_stamp) = workspace_stamp {
        command.arg(workspace_stamp);
    }
    if let Some(profile) = isolated_profile {
        for variable in ["APPDATA", "LOCALAPPDATA", "USERPROFILE", "HOME", "TEMP", "TMP", "TMPDIR"] {
            command.env(variable, profile);
        }
    }
    hidden(&mut command);
    command.stdin(stdin);
    if let Err(error) = wait_selfcheck(&mut command) {
        let _ = fs::remove_file(&report);
        return Err(if workspace_stamp.is_some() {
            "候选程序未能读回当前设置、账号、执行历史、交易收据或托管定时记录，请使用兼容版本".into()
        } else { error });
    }
    check_report(&report, nonce, expected, architecture, sequence, &stamp, workspace_stamp)?;
    if hash(exe)? != expected {
        return Err("候选程序在自检期间已变化".into());
    }
    Ok(())
}

fn replace(source: &Path, target: &Path) -> Result<()> {
    no_redirect(source)?;
    no_redirect(target)?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        let done = unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                source.as_ptr(),
                target.as_ptr(),
                0x1 | 0x8,
            )
        };
        if done == 0 {
            return Err(format!(
                "EXE 原子替换失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, target).map_err(|e| e.to_string())
    }
}

fn apply_transaction(
    pending: &Pending,
    _exit: process::ExitWitness,
    mut validate: impl FnMut(&Path, &str, Option<&[u8]>, Option<&str>) -> Result<()>,
) -> Result<ApplyReceipt> {
    let _lock = UpdateLock::acquire(&pending.root)?;
    // A second process may have advanced the signed anchor between the helper's
    // post-parent-wait load_pending and this lock acquisition.
    accept_policy(&pending.root, &pending.update)?;
    #[cfg(windows)]
    recovery::require_clear(pending)?;
    let target = &pending.request.target;
    let (proof, stamp) = source_proof(pending)?;
    let workspace_stamp = proof.workspace.as_ref().map(|_| stamp.as_str());
    proof.recheck_workspace()?;
    let native_guard = crate::settings::Store::guildboss_update_replacement_guard(&proof.source)?;
    let payload = pending.folder.join("payload.exe");
    validate_payload(&payload, &pending.update)?;
    if hash(target)? != pending.request.old_sha256 {
        return Err("原程序已经变化，未覆盖".into());
    }
    native_guard.recheck()?;
    validate(&payload, &pending.update.release.sha256, native_guard.protected_settings(), workspace_stamp)?;
    // Recheck after an actual child process wait, then retain an exact old copy.
    validate_payload(&payload, &pending.update)?;
    if hash(target)? != pending.request.old_sha256 {
        return Err("原程序在新版自检期间已变化".into());
    }
    native_guard.recheck()?;
    proof.recheck_workspace()?;
    let backups = pending.root.join("backups");
    no_redirect(&backups)?;
    fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
    let backup = backups.join(format!(
        "previous-{}-{}.exe",
        chrono::Utc::now().format("%Y%m%d%H%M%S%f"),
        pending.request.nonce
    ));
    copy_exact(target, &backup, &pending.request.old_sha256)?;
    // Persist exact recovery evidence before the first replacement. A helper
    // termination leaves the old bytes and both expected hashes available.
    atomic_json(
        &pending.folder.join("replacement-journal.json"),
        &serde_json::json!({
            "schema":1,"phase":"prepared","target":target,"backup":backup,
            "oldSha256":pending.request.old_sha256,"newSha256":pending.update.release.sha256,
            "sequence":pending.update.release.sequence,"nonce":pending.request.nonce
        }),
    )?;
    let replacement = pending.folder.join("replacement.exe");
    copy_exact(&payload, &replacement, &pending.update.release.sha256)?;
    #[cfg(windows)]
    let mut recovery = recovery::Prepared::bind(pending, &stamp, &backup, &replacement)?;
    let mut receipt = ApplyReceipt {
        passed: false,
        rolled_back: false,
        sequence: pending.update.release.sequence,
        error: None,
        cleanup_error: None,
    };
    let operation = (|| {
        if hash(target)? != pending.request.old_sha256 {
            return Err("原程序在替换前已变化".into());
        }
        native_guard.recheck()?;
        proof.recheck_workspace()?;
        replace(&replacement, target)?;
        if hash(target)? != pending.update.release.sha256 {
            return Err("替换后 EXE 哈希不符".into());
        }
        #[cfg(windows)]
        recovery.require_replaced(target)?;
        validate(target, &pending.update.release.sha256, native_guard.protected_settings(), workspace_stamp)?;
        native_guard.recheck()?;
        proof.recheck_workspace()?;
        Ok(())
    })();
    match operation {
        Ok(()) => receipt.passed = true,
        Err(error) => {
            receipt.error = Some(error);
            let current = hash(target)?;
            if current == pending.update.release.sha256 {
                #[cfg(windows)]
                {
                    proof.recheck_workspace()?;
                    recovery.restore(pending, &native_guard)?;
                }
                #[cfg(not(windows))]
                {
                    if hash(&backup)? != pending.request.old_sha256 {
                        return Err("旧版备份已变化，未覆盖当前文件".into());
                    }
                    let restore = pending.folder.join("restore.exe");
                    copy_exact(&backup, &restore, &pending.request.old_sha256)?;
                    native_guard.recheck()?;
                    replace(&restore, target)?;
                }
                receipt.rolled_back = hash(target)? == pending.request.old_sha256;
                if !receipt.rolled_back {
                    return Err("旧版恢复后校验失败".into());
                }
            } else if current != pending.request.old_sha256 {
                return Err("替换失败后目标又被外部修改，未自动覆盖".into());
            }
        }
    }
    write_result(pending, &backup, receipt)
}

fn write_result(pending: &Pending, backup: &Path, mut receipt: ApplyReceipt) -> Result<ApplyReceipt> {
    let result_path = pending.folder.join("result.json");
    atomic_json(&result_path, &receipt)?;
    #[cfg(windows)]
    recovery::clear(pending)?;
    if receipt.passed {
        if let Err(error) = super::retention::backups_locked(&pending.request.target, backup) {
            receipt.cleanup_error = Some(error);
            atomic_json(&result_path, &receipt)?;
        }
        // Keep request, signed evidence, helper and receipt; remove only the owned payload.
        let _ = fs::remove_file(pending.folder.join("payload.exe"));
    }
    Ok(receipt)
}

fn helper(path: &Path) -> Result<ApplyReceipt> {
    let pending = load_pending_inner(path,false)?;
    let _helper_lease=super::retention::helper_lease(&pending.folder)?;
    let pending = load_pending(path)?;
    let request_hash = hash(&pending.path)?;
    let (proof, source_hash) = source_proof(&pending)?;
    crate::settings::Store::guildboss_update_source_current(&proof.source)?;
    let current = canonical_exe(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    if current != pending.folder.join("helper.exe") || hash(&current)? != pending.request.old_sha256
    {
        return Err("更新助手不是原主程序的独立副本".into());
    }
    let parent = process::Parent::capture(&pending.request.process, &pending.request.target)?;
    atomic_json(
        &pending.folder.join("ready.json"),
        &serde_json::json!({"nonce":pending.request.nonce,"parentCaptured":true,"helperProcess":process::Identity::current(&current)?}),
    )?;
    let exited = parent.wait(Duration::from_secs(180))?;
    // Re-open all signed/path evidence after the potentially long parent wait.
    if hash(&pending.path)? != request_hash
        || hash(&pending.folder.join(SOURCE_PROOF))? != source_hash {
        return Err("等待退出期间更新请求已变化，未替换".into());
    }
    let pending = load_pending(&pending.path)?;
    let receipt = apply_transaction(&pending, exited, |exe, expected, settings, workspace_stamp| {
        validate_exe(
            exe,
            &pending.folder,
            &pending.request.nonce,
            expected,
            pending.update.architecture(),
            pending.update.release.sequence,
            settings,
            workspace_stamp,
            None,
        )
    })?;
    if receipt.passed && pending.request.restart {
        let _hold = executable_hold(&pending.request.target, &pending.update.release.sha256)?;
        let mut command = Command::new(&pending.request.target);
        command.current_dir(pending.request.target.parent().ok_or("主程序目录无效")?);
        hidden(&mut command);
        command.spawn().map_err(|e| e.to_string())?;
    }
    Ok(receipt)
}
fn check_local_core(exe: &Path, architecture: Architecture) -> Result<()> {
    architecture.check_pe(exe)?;
    let status = crate::status()?;
    if !status.codec_verified || status.tasks == 0 {
        return Err("本地核心自检失败".into());
    }
    Ok(())
}

fn local_check_directory(report: &Path, nonce: &str) -> Result<PathBuf> {
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) || report.exists() {
        return Err("更新自检参数无效".into());
    }
    // Reports are created only inside this update's nonce directory. This CLI
    // cannot be used to overwrite a user setting, ledger or arbitrary document.
    let report_parent = report.parent().ok_or("更新自检输出目录无效")?;
    no_redirect(report_parent)?;
    let parent = fs::canonicalize(report_parent).map_err(|e| e.to_string())?;
    if parent.file_name().and_then(|s| s.to_str()) != Some(nonce)
        || parent
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            != Some("tauri-v1")
        || parent
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            != Some("app_updates")
        || !report
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("selfcheck-") && s.ends_with(".json"))
    {
        return Err("更新自检输出不在独立暂存目录".into());
    }
    Ok(parent)
}

#[cfg(windows)]
pub fn release_selfcheck(report: &Path, nonce: &str, app_identifier: &str) -> Result<()> {
    if cfg!(debug_assertions) || app_identifier != "com.nvshen.workbench.preview" {
        return Err("发布自检仅供正式构建使用".into());
    }
    let sequence = build_sequence()?;
    if sequence > 9_007_199_254_740_991
        || option_env!("NVSHEN_TAURI_BUILD_SEQUENCE") != Some(sequence.to_string().as_str())
    {
        return Err("发布构建必须显式指定有效发行序列号".into());
    }
    local_check_directory(report, nonce)?;
    let exe = canonical_exe(&std::env::current_exe().map_err(|error| error.to_string())?)?;
    let architecture = Architecture::current()?;
    check_local_core(&exe, architecture)?;
    atomic_json(report, &serde_json::json!({
        "schema": 1, "runtime": "tauri-2", "architecture": architecture,
        "nonce": nonce, "sha256": hash(&exe)?, "sequence": sequence,
        "app_identifier": app_identifier, "build_profile": "release",
    }))
}

fn local_check(
    report: &Path, nonce: &str, settings_stamp: Option<&str>, workspace_stamp: Option<&str>,
) -> Result<()> {
    let exe = canonical_exe(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    let parent = local_check_directory(report, nonce)?;
    let architecture = Architecture::current()?;
    check_local_core(&exe, architecture)?;
    if let Some(stamp) = settings_stamp {
        if stamp != "absent" && (stamp.len() != 64 || !stamp.bytes().all(|n| n.is_ascii_hexdigit())) {
            return Err("更新自检设置校验码无效".into());
        }
        crate::settings::probe_update_document(std::io::stdin().lock(), stamp)?;
    }
    let schema = if let Some(stamp) = workspace_stamp {
        let (proof, _) = read_source_proof(&parent, Some(stamp))?;
        if proof.request["nonce"].as_str() != Some(nonce) {
            return Err("候选程序的原数据来源与本次更新不匹配".into());
        }
        let workspace = proof.workspace.as_ref().ok_or("本次更新缺少原数据范围")?;
        // Old helpers can still update forward with their own receipt format.
        let schema = proof.workspace_check_schema(workspace)?;
        workspace.probe(&proof.source)?;
        schema
    } else if settings_stamp.is_some() { 2 } else { 1 };
    let value = LocalCheck {
        schema,
        runtime: "tauri-2".into(),
        architecture,
        nonce: nonce.into(),
        sha256: hash(&exe)?,
        sequence: build_sequence()?,
        settings_stamp: settings_stamp.map(str::to_owned),
        workspace_stamp: workspace_stamp.map(str::to_owned),
    };
    atomic_json(report, &value)
}
/// Call before Tauri startup. Only these exact CLI modes bypass the normal app.
pub fn run_cli_mode(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let args: Vec<_> = args.into_iter().collect();
    let mode = args.get(1)?.to_str()?;
    let result = match mode {
        "--apply-tauri-update" if args.len() == 3 => helper(Path::new(&args[2])).map(|r| r.passed),
        #[cfg(windows)]
        "--recover-tauri-update" if args.len() == 4 => {
            recovery::restore_after_exit(Path::new(&args[2]), args[3].to_str().unwrap_or("")).map(|()| true)
        }
        "--tauri-update-selfcheck" if args.len() == 4 => {
            local_check(Path::new(&args[2]), args[3].to_str().unwrap_or(""), None, None).map(|()| true)
        }
        "--tauri-update-selfcheck" if matches!(args.len(), 5 | 6) => {
            let workspace = args.get(5).map(|arg| arg.to_str().unwrap_or(""));
            local_check(Path::new(&args[2]), args[3].to_str().unwrap_or(""), Some(args[4].to_str().unwrap_or("")), workspace).map(|()| true)
        }
        #[cfg(windows)]
        "--exe-selfcheck" if args.len() == 2 => legacy_selfcheck::run().map(|()| true),
        #[cfg(windows)]
        "--publisher-rollback-preflight" if args.len() == 6 => {
            let result = publisher_preflight::run(Path::new(&args[2]), &args[3], &args[4], &args[5]);
            if let Err(error) = &result {
                eprintln!("{error}");
            }
            result.map(|()| true)
        }
        "--apply-tauri-update" | "--recover-tauri-update" | "--tauri-update-selfcheck" | "--exe-selfcheck" | "--publisher-rollback-preflight" => {
            Err("更新命令参数无效".into())
        }
        _ => return None,
    };
    Some(if matches!(result, Ok(true)) { 0 } else { 1 })
}

#[cfg(test)]
fn fixture_bind_parent_source(pending:&Pending,store:&crate::settings::Store, root: Option<&Path>)->Result<()> {
    // Mirror shutdown: the real Store owner exists
    // before its capsule is captured; release only before the helper boundary.
    let guard=store.guildboss_replacement_guard()?;
    let binding=guard.update_source()?;
    if binding!=store.guildboss_update_source()? {return Err("fixture original Store source mismatch".into());}
    guard.recheck()?;
    let workspace = root.map(|root| Workspace::capture_with_automation(root, &binding)).transpose()?;
    bind_pending_source(pending, binding, workspace)?;
    guard.recheck()
}
#[cfg(test)]
pub(super) fn fixture_transaction(
    folder: &Path,
    target: &Path,
    update: &VerifiedUpdate,
    validate: impl FnMut(&Path, &str) -> Result<()>,
) -> Result<ApplyReceipt> {
    let store = crate::settings::Store::new(target.parent().ok_or("fixture target parent")?.join("update-settings.protected"));
    fixture_transaction_bound(folder,target,update,&store,||Ok(()),validate)
}
#[cfg(test)]
pub(super) fn fixture_transaction_bound(
    folder: &Path,
    target: &Path,
    update: &VerifiedUpdate,
    store: &crate::settings::Store,
    before_helper: impl FnOnce() -> Result<()>,
    mut validate: impl FnMut(&Path, &str) -> Result<()>,
) -> Result<ApplyReceipt> {
    let root = folder.parent().ok_or("fixture root")?.to_path_buf();
    let request = Request {
        schema: 1,
        target: target.to_path_buf(),
        old_sha256: hash(target)?,
        installed_sequence: update.installed_sequence,
        policy: update.policy.clone(),
        artifact: update.artifact.clone(),
        architecture: update.architecture(),
        process: process::Identity::fixture(target),
        nonce: "0".repeat(32),
        restart: false,
    };
    let pending = Pending {
        path: folder.join("request.json"), folder: folder.to_path_buf(),
        root, request, update: update.clone(),
    };
    let original = store.guildboss_update_source()?;
    let workspace_root = original["settingsPath"].as_str().map(Path::new).and_then(Path::parent);
    fixture_bind_parent_source(&pending, store, workspace_root)?;
    before_helper()?;
    apply_transaction(&pending,process::ExitWitness::fixture(),|exe, expected, _, _| validate(exe, expected))
}
#[cfg(test)]
pub(super) fn fixture_prune(root: &Path) -> Result<()> {
    super::retention::fixture_prune(root)
}
#[cfg(all(test, windows))]
pub(super) fn fixture_native(
    folder: &Path,
    target: &Path,
    update: &VerifiedUpdate,
    identity: &process::Identity,
    fail_postcheck: bool,
    production_payload: bool,
    interrupt_postcheck: bool,
) -> Result<ApplyReceipt> {
    let parent = process::Parent::capture(identity, target)?;
    let _stage = super::retention::helper_lease(folder)?;
    let root = folder.parent().ok_or("fixture root")?.to_path_buf();
    let request = Request {
        schema: 1,
        target: target.into(),
        old_sha256: hash(target)?,
        installed_sequence: update.installed_sequence,
        policy: update.policy.clone(),
        artifact: update.artifact.clone(),
        architecture: update.architecture(),
        process: identity.clone(),
        nonce: folder
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("nonce")?
            .into(),
        restart: false,
    };
    let pending = Pending {
        path: folder.join("request.json"),
        folder: folder.into(),
        root,
        request,
        update: update.clone(),
    };
    let store = crate::settings::Store::new(target.parent().ok_or("fixture target parent")?.join("update-settings.protected"));
    fixture_bind_parent_source(&pending, &store, if production_payload { target.parent() } else { None })?;
    atomic_json(&pending.path, &pending.request)?;
    let helper = canonical_exe(&folder.join("helper.exe"))?;
    atomic_json(&folder.join("ready.json"), &serde_json::json!({
        "nonce": pending.request.nonce,
        "parentCaptured": true,
        "helperProcess": process::Identity::current(&helper)?,
    }))?;
    atomic_json(&folder.join("captured.json"), &true)?;
    let witness = parent.wait(Duration::from_secs(20))?;
    let mut checks = 0;
    apply_transaction(&pending, witness, |exe, expected, settings, workspace_stamp| {
        checks += 1;
        if checks == 2 && interrupt_postcheck {
            atomic_json(&folder.join("interrupted-postcheck"), &true)?;
            std::thread::sleep(Duration::from_secs(25));
            return Err("fixture helper was not terminated".into());
        }
        if checks == 2 && fail_postcheck {
            return Err("fixture requested postcheck failure".into());
        }
        if production_payload {
            return validate_exe(exe, folder, &pending.request.nonce, expected,
                update.architecture(), update.release.sequence, settings, workspace_stamp, None);
        }
        fixture_native_check(&pending, exe, expected, settings)
    })
}

#[cfg(all(test, windows))]
fn fixture_native_check(pending: &Pending, exe: &Path, expected: &str, settings: Option<&[u8]>) -> Result<()> {
    let report = pending.folder.join(format!("selfcheck-{}.json", uuid::Uuid::new_v4().simple()));
    let (stamp, stdin) = settings_input(&pending.folder, settings)?;
    let _hold = executable_hold(exe, expected)?;
    let mut command = Command::new(exe);
    command
        .args(["--exact", "updater::tests::updater_native_child_process", "--nocapture"])
        .env("NVSHEN_UPDATE_TEST_MODE", "selfcheck")
        .env("NVSHEN_UPDATE_TEST_REPORT", &report)
        .env("NVSHEN_UPDATE_TEST_NONCE", &pending.request.nonce)
        .env("NVSHEN_UPDATE_TEST_SETTINGS_STAMP", &stamp);
    hidden(&mut command);
    command.stdin(stdin);
    wait_selfcheck(&mut command)?;
    check_report(&report, &pending.request.nonce, expected, pending.update.architecture(),
        pending.update.release.sequence, &stamp, None)
}

#[cfg(all(test, windows))]
pub(super) fn fixture_resume(target: &Path, key: &ed25519_dalek::VerifyingKey) -> Result<bool> {
    recovery::finish(
        target,
        &|request| VerifiedUpdate::fixture_parse(
            &serde_json::to_vec(&request.policy).map_err(|error| error.to_string())?,
            &serde_json::to_vec(&request.artifact).map_err(|error| error.to_string())?,
            request.installed_sequence, request.architecture, key,
        ),
        |pending, settings, _| fixture_native_check(
            pending, &pending.request.target, &pending.update.release.sha256, settings,
        ),
        |_| Err("fixture startup did not complete its actual postcheck".into()),
    )
}
#[cfg(test)]
pub(super) fn fixture_local_check(report: &Path, nonce: &str) -> Result<()> {
    local_check(report, nonce, None, None)
}

#[cfg(all(test, windows))]
pub(super) fn fixture_current_settings(path: &Path) -> Vec<u8> {
    use crate::settings::Store;
    let store = Store::new(path.into());
    let snapshot = store.save_preset(None, "Before update".into()).unwrap();
    let key = snapshot.presets.iter().find(|(_, p)| p.name == "Before update").unwrap().0;
    let changed = store.save_task(snapshot.revision.as_deref(), "resources",
        serde_json::json!({"show_zero":true})).unwrap();
    let applied = store.apply_preset(changed.revision.as_deref(), key).unwrap();
    assert!(applied.daily_preset_undo.is_some());
    fs::read(path).unwrap()
}

#[cfg(all(test, windows))]
mod settings_probe_tests {
    use super::*;

    #[test]
    fn updater_local_workspace_reads_settings_saved_before_workspace_creation() {
        use crate::settings::{Store, TaskSource};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("settings-v1.protected");
        let store = Store::new(path.clone());
        let dispatch = store.save_task(None, "dispatch", serde_json::json!({"refresh_max": 2})).unwrap();
        let mut care = dispatch.care;
        care["gem"]["target_name"] = serde_json::json!("Before local setup");
        let before = store.save_care(dispatch.revision.as_deref(), None, care).unwrap();
        let created = store.create_local_workspace(before.revision.as_deref()).unwrap();
        assert_eq!(created.task_source, Some(TaskSource::Local));
        let mut expected_params = before.params.clone();
        // The new workspace has no approved shop purchase plan.
        for task in ["blackshop", "exchange", "helper", "mallbuy", "mallbuy_daily"] {
            expected_params.get_mut(task).unwrap()["dry_run"] = serde_json::json!(true);
        }
        assert_eq!(created.params, expected_params);
        assert_eq!(created.care, before.care);

        let protected = fs::read(&path).unwrap();
        let stamp = format!("{:x}", Sha256::digest(&protected));
        crate::settings::probe_update_document(protected.as_slice(), &stamp).unwrap();
        assert_eq!(fs::read(path).unwrap(), protected);

        let mut updated_care = created.care;
        updated_care["gem"]["target_name"] = serde_json::json!("After local setup");
        let saved = store.save_care(created.revision.as_deref(), None, updated_care).unwrap();
        assert_eq!(saved.care["gem"]["target_name"], "After local setup");
        assert_eq!(saved.params, created.params);
    }

    #[test]
    fn updater123_settings_probe_checks_real_bytes_and_rejects_a_legacy_report() {
        let dir = tempfile::tempdir().unwrap();
        let settings = fixture_current_settings(&dir.path().join("settings-v1.protected"));
        let stamp = format!("{:x}", Sha256::digest(&settings));
        let probe = |bytes: &[u8], stamp: &str| crate::settings::probe_update_document(bytes, stamp);
        probe(&settings, &stamp).unwrap();
        probe(b"", "absent").unwrap();
        assert!(probe(b"", &stamp).is_err());
        assert!(probe(&settings, "absent").is_err());
        assert!(probe(&settings, &"0".repeat(64)).is_err());
        let invalid = crate::credentials::protect(br#"{"schema":255}"#).unwrap();
        assert!(probe(invalid.as_bytes(), &format!("{:x}", Sha256::digest(invalid.as_bytes()))).is_err());

        let nonce = "0".repeat(32);
        let stage = dir.path().join("app_updates/tauri-v1").join(&nonce);
        fs::create_dir_all(&stage).unwrap();
        let report = stage.join("selfcheck-legacy.json");
        local_check(&report, &nonce, None, None).unwrap();
        let exe = std::env::current_exe().unwrap();
        assert!(check_report(&report, &nonce, &hash(&exe).unwrap(), Architecture::current().unwrap(),
            build_sequence().unwrap(), &stamp, None).is_err());
        assert!(!report.exists());
    }

    #[test]
    fn updater_workspace_report_requires_the_automation_probe_version() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("selfcheck-journals.json");
        let sha = "a".repeat(64);
        let stamp = "b".repeat(64);
        let workspace_stamp = "c".repeat(64);
        let nonce = "d".repeat(32);
        let architecture = Architecture::current().unwrap();
        let sequence = build_sequence().unwrap();
        for schema in [3, JOURNAL_CHECK_SCHEMA, AUTOMATION_CHECK_SCHEMA] {
            let check = LocalCheck {
                schema, runtime:"tauri-2".into(), architecture, nonce:nonce.clone(), sha256:sha.clone(), sequence,
                settings_stamp:Some(stamp.clone()), workspace_stamp:Some(workspace_stamp.clone()),
            };
            atomic_json(&report, &check).unwrap();
            assert_eq!(check_report(&report, &nonce, &sha, architecture, sequence, &stamp,
                Some(&workspace_stamp)).is_ok(), schema == AUTOMATION_CHECK_SCHEMA);
        }
    }

    #[test]
    fn updater_workspace_keeps_old_forward_protocol_without_crediting_automation() {
        for (version, automation, expected) in [
            (1, false, Some(3)),
            (JOURNAL_PROOF_SCHEMA, false, Some(JOURNAL_CHECK_SCHEMA)),
            (AUTOMATION_PROOF_SCHEMA, true, Some(AUTOMATION_CHECK_SCHEMA)),
            (JOURNAL_PROOF_SCHEMA, true, None),
            (AUTOMATION_PROOF_SCHEMA, false, None),
        ] {
            let mut data = serde_json::json!({"root":"data","folder":"data","accounts":null,"history":null});
            if automation {
                data["automation"] = serde_json::json!({
                    "scheduler":null,"caretaker_base":null,"caretaker_journal":null,
                    "caretaker_anchor":null,"transfer_lineage":null,"transfer_pause":null,
                    "transfer_checkpoint":null,"generation_pointer":null,
                });
            }
            let workspace = serde_json::from_value(data).unwrap();
            let proof = ProtectedSource {
                schema: version, request: serde_json::Value::Null,
                source: serde_json::Value::Null, workspace: None,
            };
            assert_eq!(proof.workspace_check_schema(&workspace).ok(), expected);
        }
    }

    #[test]
    #[ignore = "optional real prior Windows program, no GUI or installation"]
    fn updater123_previous120_binary_is_refused_before_replacement() {
        let exe = canonical_exe(&PathBuf::from(std::env::var_os("NVSHEN_UPDATER123_PREVIOUS").unwrap())).unwrap();
        let expected = hash(&exe).unwrap();
        assert_eq!(expected, "9a4fa11a43bc2807c72ef2f2602ae09f6f3b0bdddfc76f757da3c8fd71bf6339");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings-v1.protected");
        let settings = fixture_current_settings(&path);
        let nonce = "0".repeat(32);
        let stage = dir.path().join("app_updates/tauri-v1").join(&nonce);
        fs::create_dir_all(&stage).unwrap();
        // Probe failure is before backup or replacement in apply_transaction.
        let error = validate_exe(&exe, &stage, &nonce, &expected, Architecture::current().unwrap(),
            build_sequence().unwrap(), Some(&settings), None, None).unwrap_err();
        assert_eq!(error, "候选程序未通过当前设置自检，请使用兼容版本");
        assert_eq!(hash(&exe).unwrap(), expected);
        assert_eq!(fs::read(path).unwrap(), settings);
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 0);
    }
}
