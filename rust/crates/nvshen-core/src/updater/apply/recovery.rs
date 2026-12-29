use super::*;
use crate::settings::GuildbossReplacementGuard;
use std::io::ErrorKind;

type FileKey = [u64; 2];

// This pending slot survives the helper, including interruptions before swap
// or after rollback. The public journal remains a receipt, not authority.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Prepared {
    schema: u8,
    target: PathBuf,
    nonce: String,
    source_stamp: String,
    backup: PathBuf,
    old_file: FileKey,
    next_file: FileKey,
    backup_file: FileKey,
    restored_file: Option<FileKey>,
}

fn slot(root: &Path, target: &Path) -> PathBuf {
    let id = Sha256::digest(target.as_os_str().as_encoded_bytes());
    root.join(format!("replacement-pending-{id:x}.protected"))
}

fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => { no_redirect(path)?; Ok(true) }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

fn key_of(file: &File) -> Result<FileKey> {
    let LockFileId(volume, index) = lock_file_id(file)?;
    Ok([volume, index])
}

fn file_key(path: &Path) -> Result<FileKey> {
    no_redirect(path)?;
    key_of(&File::open(path).map_err(|error| error.to_string())?)
}

pub(super) fn require_clear(pending: &Pending) -> Result<()> {
    if present(&slot(&pending.root, &pending.request.target))? {
        return Err("上一笔 EXE 替换尚未确认，请先重新启动主程序".into());
    }
    Ok(())
}

pub(super) fn clear(pending: &Pending) -> Result<()> {
    fs::remove_file(slot(&pending.root, &pending.request.target)).map_err(|error| error.to_string())
}

impl Prepared {
    fn write(&self, root: &Path) -> Result<()> {
        let raw = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        let protected = crate::credentials::protect(&raw).map_err(|error| error.to_string())?;
        atomic_json(&slot(root, &self.target), &protected)
    }

    pub(super) fn bind(pending: &Pending, stamp: &str, backup: &Path, replacement: &Path) -> Result<Self> {
        let target = &pending.request.target;
        let prepared = Self {
            schema: 1,
            target: target.clone(),
            nonce: pending.request.nonce.clone(),
            source_stamp: stamp.into(),
            backup: fs::canonicalize(backup).map_err(|error| error.to_string())?,
            old_file: file_key(target)?,
            next_file: file_key(replacement)?,
            backup_file: file_key(backup)?,
            restored_file: None,
        };
        prepared.write(&pending.root)?;
        Ok(prepared)
    }

    pub(super) fn require_replaced(&self, target: &Path) -> Result<()> {
        if target != self.target || file_key(target)? != self.next_file {
            return Err("替换后目标 EXE 不是暂存的原文件，未继续".into());
        }
        Ok(())
    }

    fn hold_backup(&self, pending: &Pending) -> Result<File> {
        let hold = executable_hold(&self.backup, &pending.request.old_sha256)?;
        if key_of(&hold)? != self.backup_file {
            return Err("更新备份物理身份已变化，未覆盖当前 EXE".into());
        }
        Ok(hold)
    }

    pub(super) fn restore(&mut self, pending: &Pending, guard: &GuildbossReplacementGuard) -> Result<()> {
        let _backup_hold = self.hold_backup(pending)?;
        let restore = pending.folder.join("restore.exe");
        if !present(&restore)? {
            copy_exact(&self.backup, &restore, &pending.request.old_sha256)?;
        }
        let hold = executable_hold(&restore, &pending.request.old_sha256)?;
        let restored = key_of(&hold)?;
        self.restored_file = Some(restored);
        self.write(&pending.root)?;
        guard.recheck()?;
        self.require_replaced(&pending.request.target)?;
        if hash(&pending.request.target)? != pending.update.release.sha256 {
            return Err("当前 EXE 字节已变化，未覆盖".into());
        }
        drop(hold);
        replace(&restore, &pending.request.target)?;
        if file_key(&pending.request.target)? != restored
            || hash(&pending.request.target)? != pending.request.old_sha256
        {
            return Err("旧版恢复后校验失败".into());
        }
        Ok(())
    }
}

struct Recovery {
    prepared: Prepared,
    pending: Pending,
    proof: ProtectedSource,
}

fn load(target: &Path, verify: &impl Fn(&Request) -> Result<VerifiedUpdate>) -> Result<Option<Recovery>> {
    let root = update_root_path(target)?;
    let path = slot(&root, target);
    if !present(&path)? {
        return Ok(None);
    }
    let sealed: String = serde_json::from_slice(&limited_json(&path)?).map_err(|error| error.to_string())?;
    let raw = crate::credentials::unprotect(&sealed).map_err(|error| error.to_string())?;
    let prepared: Prepared = serde_json::from_slice(&raw).map_err(|error| error.to_string())?;
    if prepared.schema != 1 || prepared.target != target
        || prepared.nonce.len() != 32
        || !prepared.nonce.bytes().all(|b| b.is_ascii_hexdigit())
        || prepared.backup.parent() != Some(root.join("backups").as_path())
        || !prepared.backup.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
            name.starts_with("previous-")
                && name.strip_suffix(".exe").and_then(|s| s.rsplit_once('-')).is_some_and(|(_, id)| id == prepared.nonce)
        })
    {
        return Err("上次替换凭据不属于当前 EXE".into());
    }
    let pending = read_pending(&root.join(&prepared.nonce).join("request.json"), verify)?;
    if pending.request.target != target || pending.update.architecture() != Architecture::current()? {
        return Err("上次替换不属于当前 EXE 或架构".into());
    }
    accept_policy(&pending.root, &pending.update)?;
    let (proof, stamp) = source_proof(&pending)?;
    if stamp != prepared.source_stamp {
        return Err("上次替换的受保护工作区来源已变化".into());
    }
    Ok(Some(Recovery { prepared, pending, proof }))
}

impl Recovery {
    fn guard(&self) -> Result<GuildbossReplacementGuard> {
        self.proof.recheck_workspace()?;
        crate::settings::Store::guildboss_update_replacement_guard(&self.proof.source)
    }

    fn validate_installed(
        &self,
        guard: &GuildbossReplacementGuard,
        validate: impl FnOnce(&Pending, Option<&[u8]>, Option<&str>) -> Result<()>,
    ) -> Result<Result<()>> {
        let pending = &self.pending;
        self.prepared.require_replaced(&pending.request.target)?;
        validate_payload(&pending.request.target, &pending.update)?;
        guard.recheck()?;
        let stamp = self.proof.workspace.as_ref().map(|_| self.prepared.source_stamp.as_str());
        let check = validate(pending, guard.protected_settings(), stamp);
        self.prepared.require_replaced(&pending.request.target)?;
        guard.recheck()?;
        self.proof.recheck_workspace()?;
        Ok(check)
    }

    fn record(&self, passed: bool, rolled_back: bool, error: Option<String>) -> Result<ApplyReceipt> {
        write_result(&self.pending, &self.prepared.backup, ApplyReceipt {
            passed,
            rolled_back,
            sequence: self.pending.update.release.sequence,
            error,
            cleanup_error: None,
        })
    }
}

fn installed_selfcheck(pending: &Pending, settings: Option<&[u8]>, stamp: Option<&str>) -> Result<()> {
    validate_exe(
        &pending.request.target, &pending.folder, &pending.request.nonce,
        &pending.update.release.sha256, pending.update.architecture(),
        pending.update.release.sequence, settings, stamp, None,
    )
}

pub enum StartupRecovery {
    Continue,
    RestoreStarted,
    LegacyUncommitted,
}

pub fn finish_interrupted_replacement() -> Result<StartupRecovery> {
    let target = canonical_exe(&std::env::current_exe().map_err(|error| error.to_string())?)?;
    if let Err(error) = legacy_selfcheck::require_committed_handoff(&target) {
        // A blocking dialog would keep the image mapped and deny the old helper's rollback.
        eprintln!("{error}");
        return Ok(StartupRecovery::LegacyUncommitted);
    }
    finish(&target, &verify_request, installed_selfcheck, launch_restore).map(|started| {
        if started { StartupRecovery::RestoreStarted } else { StartupRecovery::Continue }
    })
}

pub(super) fn finish(
    target: &Path,
    verify: &impl Fn(&Request) -> Result<VerifiedUpdate>,
    validate: impl FnOnce(&Pending, Option<&[u8]>, Option<&str>) -> Result<()>,
    on_failed: impl FnOnce(&Pending) -> Result<()>,
) -> Result<bool> {
    let root = update_root_path(target)?;
    if !present(&slot(&root, target))? {
        return Ok(false);
    }
    let _lock = UpdateLock::acquire(&root)?;
    let Some(recovery) = load(target, verify)? else {
        return Ok(false);
    };
    let pending = &recovery.pending;
    let prepared = &recovery.prepared;
    let _stage = super::super::retention::helper_lease(&pending.folder)?;
    if pending.request.process.alive_exact()? {
        return Err("原更新进程尚未退出，未接续替换".into());
    }
    let file = file_key(target)?;
    if file == prepared.old_file || Some(file) == prepared.restored_file {
        if build_sequence()? != pending.request.installed_sequence
            || hash(target)? != pending.request.old_sha256
        {
            return Err("当前旧版 EXE 不匹配上次替换凭据".into());
        }
        let restored = Some(file) == prepared.restored_file;
        recovery.record(false, restored, Some("更新中断，继续使用原版本".into()))?;
        return Ok(false);
    }
    if build_sequence()? != pending.update.release.sequence {
        return Err("当前新版 EXE 的版本号不匹配上次替换凭据".into());
    }
    let _backup = prepared.hold_backup(pending)?;
    let guard = recovery.guard()?;
    if recovery.validate_installed(&guard, validate)?.is_ok() {
        recovery.record(true, false, None)?;
        return Ok(false);
    }
    on_failed(pending)?;
    Ok(true)
}

fn launch_restore(pending: &Pending) -> Result<()> {
    let target = &pending.request.target;
    let owner = process::Identity::current(target)?;
    let payload = pending.folder.join("payload.exe");
    let _hold = executable_hold(&payload, &pending.update.release.sha256)?;
    let mut command = Command::new(payload);
    command.arg("--recover-tauri-update").arg(target)
        .arg(serde_json::to_string(&owner).map_err(|error| error.to_string())?)
        .current_dir(&pending.folder);
    hidden(&mut command);
    let mut child = command.stdout(Stdio::piped()).spawn().map_err(|error| error.to_string())?;
    let mut stdout = child.stdout.take().expect("piped recovery acknowledgement");
    let (send, read) = std::sync::mpsc::sync_channel(1);
    let _reader = std::thread::spawn(move || {
        let mut ready = [0];
        let _ = send.send(stdout.read_exact(&mut ready).is_ok() && ready == [1]);
    });
    if read.recv_timeout(Duration::from_secs(10)) == Ok(true) {
        return Ok(());
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("本次更新备份恢复助手未确认进程身份".into())
}

pub(super) fn restore_after_exit(target: &Path, owner: &str) -> Result<()> {
    let target = canonical_exe(target)?;
    let owner = serde_json::from_str(owner).map_err(|error| error.to_string())?;
    let previous = load(&target, &verify_request)?.ok_or("上次替换已结束")?;
    let current = canonical_exe(&std::env::current_exe().map_err(|error| error.to_string())?)?;
    if current != previous.pending.folder.join("payload.exe")
        || build_sequence()? != previous.pending.update.release.sequence
    {
        return Err("备份恢复助手不是本次已签名的新版 EXE".into());
    }
    validate_payload(&current, &previous.pending.update)?;
    let parent = process::Parent::capture(&owner, &target)?;
    {
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(&[1]).and_then(|()| stdout.flush()).map_err(|error| error.to_string())?;
    }
    let _exited = parent.wait(Duration::from_secs(180))?;
    let _lock = UpdateLock::acquire(&previous.pending.root)?;
    let _stage = super::super::retention::helper_lease(&previous.pending.folder)?;
    let mut recovery = load(&target, &verify_request)?.ok_or("上次替换已结束")?;
    if recovery.prepared != previous.prepared || recovery.pending.request.process.alive_exact()? {
        return Err("等待退出期间更新凭据已变化，未恢复备份".into());
    }
    let _backup = recovery.prepared.hold_backup(&recovery.pending)?;
    let guard = recovery.guard()?;
    let expected = match recovery.validate_installed(&guard, installed_selfcheck)? {
        Ok(()) => {
            recovery.record(true, false, None)?;
            &recovery.pending.update.release.sha256
        }
        Err(error) => {
            recovery.prepared.restore(&recovery.pending, &guard)?;
            recovery.record(false, true, Some(error))?;
            &recovery.pending.request.old_sha256
        }
    };
    let _hold = executable_hold(&target, expected)?;
    let mut command = Command::new(&target);
    command.current_dir(target.parent().ok_or("主程序目录无效")?);
    hidden(&mut command);
    drop(guard);
    command.spawn().map_err(|error| error.to_string())?;
    Ok(())
}
