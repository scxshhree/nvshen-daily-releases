//! Verified owned staging/backup retention. Callers hold the one UpdateLock.
use super::download::Request;
use super::*;
use std::collections::BTreeSet;

type Verify<'a> = &'a dyn Fn(&Request) -> Result<VerifiedUpdate>;
type Alive<'a> = &'a dyn Fn(&process::Identity) -> Result<bool>;
#[derive(Clone)]
struct Stage {
    _lease: std::sync::Arc<HelperLease>,
    folder: PathBuf,
    request: Request,
    update: VerifiedUpdate,
    alive: bool,
    current: bool,
    protected: bool,
}
pub(super) type HelperLease = UpdateLock;
pub(super) fn helper_lease(folder: &Path) -> Result<HelperLease> {
    UpdateLock::acquire_named(folder, "install.lock", "该暂存目录仍有原更新助手，保留文件")
}
pub(super) struct Context {
    target: PathBuf,
    root: PathBuf,
    process: process::Identity,
    old_hash: String,
    installed: u64,
}
impl Context {
    pub(super) fn current(target: &Path) -> Result<Self> {
        let target = canonical_exe(target)?;
        if target != canonical_exe(&std::env::current_exe().map_err(|e| e.to_string())?)? {
            return Err("更新保留不属于当前主程序".into());
        }
        Ok(Self {
            root: root_for(&target)?,
            process: process::Identity::current(&target)?,
            old_hash: hash(&target)?,
            installed: build_sequence()?,
            target,
        })
    }
}
fn verify(request: &Request) -> Result<VerifiedUpdate> {
    VerifiedUpdate::parse(
        &serde_json::to_vec(&request.policy).map_err(|e| e.to_string())?,
        &serde_json::to_vec(&request.artifact).map_err(|e| e.to_string())?,
        request.installed_sequence,
        request.architecture,
        None,
    )
}
fn nonce(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn request_in(
    ctx: &Context,
    folder: &Path,
    check: Verify<'_>,
) -> Result<(Request, VerifiedUpdate)> {
    no_redirect(folder)?;
    let name = folder
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|name| nonce(name))
        .ok_or("暂存目录标识无效")?;
    if folder != ctx.root.join(name) || !folder.is_dir() {
        return Err("暂存目录不在原更新根路径".into());
    }
    let request: Request = serde_json::from_slice(&limited_json(&folder.join("request.json"))?)
        .map_err(|e| e.to_string())?;
    if request.schema != 1
        || request.nonce != name
        || request.target != ctx.target
        || !request.process.belongs_to(&ctx.target)
        || request.old_sha256.len() != 64
        || !request.old_sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("暂存记录不属于原目标和进程映像".into());
    }
    let update = check(&request)?;
    Ok((request, update))
}
fn payload(stage: &Stage) -> Result<()> {
    let path = stage.folder.join("payload.exe");
    no_redirect(&path)?;
    if fs::metadata(&path).map_err(|e| e.to_string())?.len() != stage.update.manifest().size
        || hash(&path)? != stage.update.manifest().sha256
    {
        return Err("暂存包字节已变化，保留原证据".into());
    }
    stage.update.architecture().check_pe(&path)
}
fn protected(folder: &Path, sequence: u64, alive: Alive<'_>) -> Result<bool> {
    // A helper/ready/journal may be part of an in-flight install. Do not infer
    // safety from age, PID disappearance or a leftover final receipt alone.
    let mut marked = false;
    for name in [
        "helper.exe",
        "ready.json",
        "replacement-journal.json",
        "replacement.exe",
        "restore.exe",
    ] {
        let path = folder.join(name);
        no_redirect(&path)?;
        marked |= path.exists();
    }
    if !marked {
        return Ok(false);
    }
    let result: super::apply::ApplyReceipt =
        serde_json::from_slice(&limited_json(&folder.join("result.json"))?)
            .map_err(|e| e.to_string())?;
    if result.sequence != sequence || !result.passed && !result.rolled_back {
        return Ok(true);
    }
    let ready: serde_json::Value =
        serde_json::from_slice(&limited_json(&folder.join("ready.json"))?)
            .map_err(|e| e.to_string())?;
    if ready["parentCaptured"] != true
        || ready["nonce"] != folder.file_name().and_then(|s| s.to_str()).unwrap_or("")
    {
        return Err("助手握手记录不属于原目录".into());
    }
    let helper: process::Identity = serde_json::from_value(ready["helperProcess"].clone())
        .map_err(|_| "旧助手没有可核验进程身份，保留文件")?;
    if !helper.belongs_to(&folder.join("helper.exe")) {
        return Err("助手进程映像不属于原暂存目录".into());
    }
    alive(&helper)
}
fn stages(ctx: &Context, check: Verify<'_>, alive: Alive<'_>) -> Result<(Vec<Stage>, Vec<String>)> {
    let mut stages = Vec::new();
    let mut warnings = Vec::new();
    for entry in fs::read_dir(&ctx.root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !nonce(name) {
            continue;
        }
        let folder = entry.path();
        let parsed: Result<Option<Stage>> = (|| {
            let (request, update) = request_in(ctx, &folder, check)?;
            let lease = std::sync::Arc::new(helper_lease(&folder)?);
            let is_alive = alive(&request.process)?;
            let stage = Stage {
                _lease: lease,
                current: request.process == ctx.process,
                protected: protected(&folder, update.manifest().sequence, alive)?,
                folder,
                request,
                update,
                alive: is_alive,
            };
            if stage.folder.join("payload.exe").exists() {
                payload(&stage)?;
                Ok(Some(stage))
            } else {
                Ok(None)
            }
        })();
        match parsed {
            Ok(Some(stage)) => stages.push(stage),
            Ok(None) => {}
            Err(error) => warnings.push(format!("{}: {error}", name)),
        }
    }
    Ok((stages, warnings))
}
fn prune_stages(ctx: &Context, stages: &[Stage], keep: Option<&Path>) -> Result<Vec<PathBuf>> {
    let mut versions = stages
        .iter()
        .map(|stage| {
            (
                stage.update.manifest().sequence,
                stage.update.manifest().sha256.clone(),
            )
        })
        .collect::<BTreeSet<_>>();
    let mut latest = BTreeSet::new();
    if let Some(stage) = stages
        .iter()
        .find(|stage| keep == Some(stage.folder.as_path()))
    {
        latest.insert((
            stage.update.manifest().sequence,
            stage.update.manifest().sha256.clone(),
        ));
    }
    for version in versions.iter().rev() {
        if latest.len() == 5 {
            break;
        }
        latest.insert(version.clone());
    }
    versions.clear();
    let mut removed = Vec::new();
    // Prefer the selected original/current process stage; other live process
    // stages and every install marker remain protected even beyond five.
    let mut order = stages.iter().collect::<Vec<_>>();
    order.sort_by_key(|stage| {
        (
            keep != Some(stage.folder.as_path()),
            !stage.current,
            stage.folder.clone(),
        )
    });
    for stage in order {
        let key = (
            stage.update.manifest().sequence,
            stage.update.manifest().sha256.clone(),
        );
        if stage.protected || stage.alive && !stage.current || keep == Some(stage.folder.as_path())
        {
            versions.insert(key);
            continue;
        }
        if latest.contains(&key) && versions.insert(key) {
            continue;
        }
        payload(stage)?;
        let path = stage.folder.join("payload.exe");
        atomic_json(
            &stage.folder.join("retention.json"),
            &serde_json::json!({"schema":1,"phase":"planned","plannedRemoval":path,"sequence":stage.update.manifest().sequence,
            "sha256":stage.update.manifest().sha256,"reason":"duplicate-or-outside-latest-five-distinct-signed-versions"}),
        )?;
        fs::remove_file(&path).map_err(|e| e.to_string())?;
        atomic_json(
            &stage.folder.join("retention.json"),
            &serde_json::json!({"schema":1,"phase":"removed","removedPayload":path,
            "sequence":stage.update.manifest().sequence,"sha256":stage.update.manifest().sha256}),
        )?;
        removed.push(path);
    }
    Ok(removed)
}
fn reuse(
    ctx: &Context,
    update: &VerifiedUpdate,
    check: Verify<'_>,
    alive: Alive<'_>,
) -> Result<Option<StagedUpdate>> {
    let mut warnings = cleanup_completed(ctx, check, alive)?;
    let (mut items, stage_warnings) = stages(ctx, check, alive)?;
    warnings.extend(stage_warnings);
    items.sort_by_key(|stage| (!stage.current, stage.folder.clone()));
    let candidate = items.iter().find(|stage| {
        !stage.protected
            && (!stage.alive || stage.current)
            && stage.request.old_sha256 == ctx.old_hash
            && stage.request.installed_sequence == ctx.installed
            && stage.update.manifest() == update.manifest()
    });
    let mut recovered_stage = None;
    let reused = if let Some(stage) = candidate {
        // Always bind fresh live signed documents and the *current* process;
        // retain the previous request as recovery evidence before publication.
        let mut request = stage.request.clone();
        if hash(&ctx.target)? != ctx.old_hash {
            return Err("复用期间原主程序已变化".into());
        }
        request.process = ctx.process.clone();
        request.restart = false;
        request.policy = update.policy.clone();
        request.artifact = update.artifact.clone();
        let source_path = stage.folder.join("request.json");
        let completed_markers = [
            "helper.exe",
            "ready.json",
            "replacement-journal.json",
            "result.json",
        ]
        .iter()
        .any(|name| stage.folder.join(name).exists());
        let folder = if completed_markers {
            // Do not erase an old terminal handshake or result to make it look
            // pending again. Move the verified bytes into a fresh nonce, keeping
            // every old request/signature/result and using no second EXE copy.
            request.nonce = uuid::Uuid::new_v4().simple().to_string();
            let folder = ctx.root.join(&request.nonce);
            fs::create_dir(&folder).map_err(|e| e.to_string())?;
            folder
        } else {
            stage.folder.clone()
        };
        let path = folder.join("request.json");
        atomic_json(
            &stage
                .folder
                .join(format!("recovery-{}.json", uuid::Uuid::new_v4().simple())),
            &serde_json::json!({
            "schema":1,"previousRequest":stage.request,"previousRequestSha256":hash(&source_path)?,"currentProcess":ctx.process,"recoveredRequest":path}),
        )?;
        atomic_json(&path, &request)?;
        if folder != stage.folder {
            let lease = std::sync::Arc::new(helper_lease(&folder)?);
            fs::rename(stage.folder.join("payload.exe"), folder.join("payload.exe"))
                .map_err(|e| e.to_string())?;
            let recovered = Stage {
                _lease: lease,
                folder: folder.clone(),
                request: request.clone(),
                update: update.clone(),
                alive: true,
                current: true,
                protected: false,
            };
            payload(&recovered)?;
            recovered_stage = Some(recovered);
        }
        Some(StagedUpdate {
            request: path,
            sequence: update.manifest().sequence,
            sha256: update.manifest().sha256.clone(),
        })
    } else {
        None
    };
    if let Some(recovered) = recovered_stage {
        items.retain(|stage| stage.folder.join("payload.exe").exists());
        items.push(recovered);
    }
    let keep = reused.as_ref().and_then(|stage| stage.request.parent());
    let removed = prune_stages(ctx, &items, keep)?;
    atomic_json(
        &ctx.root.join("last-retention.json"),
        &serde_json::json!({"schema":1,"removed":removed,"warnings":warnings}),
    )?;
    Ok(reused)
}
pub(super) fn reuse_locked(target: &Path, update: &VerifiedUpdate) -> Result<Option<StagedUpdate>> {
    let ctx = Context::current(target)?;
    reuse(&ctx, update, &verify, &|identity| identity.alive_exact())
}
pub(super) fn finish_locked(target: &Path, selected: &StagedUpdate) -> Result<()> {
    let ctx = Context::current(target)?;
    let (items, warnings) = stages(&ctx, &verify, &|identity| identity.alive_exact())?;
    let removed = prune_stages(&ctx, &items, selected.request.parent())?;
    atomic_json(
        &ctx.root.join("last-retention.json"),
        &serde_json::json!({"schema":1,"removed":removed,"warnings":warnings}),
    )
}
pub(super) fn failed_download(folder: &Path, update: &VerifiedUpdate, error: &str) -> Result<()> {
    no_redirect(folder)?;
    let _lease = helper_lease(folder)?;
    // Called only for the exact freshly-created folder while its UpdateLock is
    // still owned. NamedTempFile already drops uncommitted stream bytes.
    for name in [
        "helper.exe",
        "ready.json",
        "replacement-journal.json",
        "replacement.exe",
        "restore.exe",
    ] {
        if folder.join(name).exists() {
            return Err("下载失败目录出现安装标记，保留文件".into());
        }
    }
    let path = folder.join("payload.exe");
    no_redirect(&path)?;
    if path.is_file() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    atomic_json(
        &folder.join("download-error.json"),
        &serde_json::json!({"schema":1,"sequence":update.manifest().sequence,"sha256":update.manifest().sha256,
            "policy":update.policy,"artifact":update.artifact,"error":error,"temporaryPayloadRemoved":true}),
    )
}

struct Backup {
    _lease: Option<HelperLease>,
    path: PathBuf,
    created_utc: chrono::NaiveDateTime,
    hash: String,
    sequence: u64,
    protected: bool,
    successful: bool,
}
fn backup_name(name: &str) -> Option<(chrono::NaiveDateTime, &str)> {
    let (time, id) = name
        .strip_prefix("previous-")?
        .strip_suffix(".exe")?
        .split_once('-')?;
    if time.len() != 23 || !time.bytes().all(|b| b.is_ascii_digit()) || !nonce(id) {
        return None;
    }
    let created = chrono::NaiveDateTime::parse_from_str(time, "%Y%m%d%H%M%S%f").ok()?;
    Some((created, id))
}
fn prune_backups(
    ctx: &Context,
    current: Option<&Path>,
    check: Verify<'_>,
    alive: Alive<'_>,
) -> Result<()> {
    let root = ctx.root.join("backups");
    no_redirect(&root)?;
    if !root.exists() {
        return Ok(());
    }
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    for entry in fs::read_dir(&root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let Some((created_utc, id)) = name.to_str().and_then(backup_name) else {
            continue;
        };
        let path = entry.path();
        let result: Result<Backup> = (|| {
            no_redirect(&path)?;
            let folder = ctx.root.join(id);
            let (request, update) = request_in(ctx, &folder, check)?;
            let lease = if current == Some(path.as_path()) {
                None
            } else {
                Some(helper_lease(&folder)?)
            };
            let journal: serde_json::Value =
                serde_json::from_slice(&limited_json(&folder.join("replacement-journal.json"))?)
                    .map_err(|e| e.to_string())?;
            if journal["schema"] != 1
                || journal["target"]
                    != serde_json::to_value(&ctx.target).map_err(|e| e.to_string())?
                || journal["backup"] != serde_json::to_value(&path).map_err(|e| e.to_string())?
                || journal["nonce"] != id
                || journal["oldSha256"] != request.old_sha256
                || journal["newSha256"] != update.manifest().sha256
                || hash(&path)? != request.old_sha256
            {
                return Err("旧版备份与原替换收据不匹配".into());
            }
            let result = folder.join("result.json");
            let receipt = if result.exists() {
                let receipt: super::apply::ApplyReceipt =
                    serde_json::from_slice(&limited_json(&result)?).map_err(|e| e.to_string())?;
                Some(receipt).filter(|receipt| receipt.sequence == update.manifest().sequence)
            } else {
                None
            };
            let completed = receipt.as_ref().is_some_and(|receipt| receipt.passed || receipt.rolled_back);
            let active = !completed
                || alive(&request.process)?
                || protected(&folder, update.manifest().sequence, alive)?;
            Ok(Backup {
                _lease: lease,
                protected: current == Some(path.as_path()) || active,
                successful: receipt.is_some_and(|receipt| receipt.passed && !receipt.rolled_back),
                path,
                created_utc,
                hash: request.old_sha256,
                sequence: request.installed_sequence,
            })
        })();
        match result {
            Ok(item) => items.push(item),
            Err(error) => warnings.push(format!("{}: {error}", name.to_string_lossy())),
        }
    }
    // The replacement journal binds this timestamped path. A signed rollback
    // can decrease the build sequence; copying a backup can change its mtime.
    items.sort_unstable_by(|a,b| b.created_utc.cmp(&a.created_utc).then_with(|| b.path.cmp(&a.path)));
    let mut latest = items
        .iter()
        .filter(|item| current == Some(item.path.as_path()))
        .map(|item| item.hash.clone())
        .collect::<BTreeSet<_>>();
    // Failed or unfinished attempts do not take a slot from successful updates.
    for item in items.iter().filter(|item| item.successful) {
        if latest.len() == 5 {
            break;
        }
        latest.insert(item.hash.clone());
    }
    let mut kept = items.iter().filter(|item| item.protected && (item.successful || current == Some(item.path.as_path())))
        .map(|item|item.hash.clone()).collect::<BTreeSet<_>>();
    let mut removed = Vec::new();
    for item in items {
        if item.protected {
            continue;
        }
        if item.successful && latest.contains(&item.hash) && kept.insert(item.hash.clone()) {
            continue;
        }
        if hash(&item.path)? != item.hash {
            return Err("待回收旧备份已经变化，保留文件".into());
        }
        atomic_json(
            &ctx.root.join("last-backup-retention-plan.json"),
            &serde_json::json!({"schema":1,"plannedPath":item.path,"sha256":item.hash,"installedSequence":item.sequence}),
        )?;
        fs::remove_file(&item.path).map_err(|e| e.to_string())?;
        removed.push(serde_json::json!({"path":item.path,"sha256":item.hash,"installedSequence":item.sequence}));
        atomic_json(
            &ctx.root.join("last-backup-retention.json"),
            &serde_json::json!({"schema":1,"removed":removed,"warnings":warnings}),
        )?;
    }
    atomic_json(
        &ctx.root.join("last-backup-retention.json"),
        &serde_json::json!({"schema":1,"removed":removed,"warnings":warnings}),
    )
}
pub(super) fn backups_locked(target: &Path, current: &Path) -> Result<()> {
    let target = canonical_exe(target)?;
    let ctx = Context {
        root: root_for(&target)?,
        process: process::Identity::current(&canonical_exe(
            &std::env::current_exe().map_err(|e| e.to_string())?,
        )?)?,
        old_hash: hash(&target)?,
        installed: build_sequence()?,
        target,
    };
    let cleanup_warnings =
        cleanup_completed(&ctx, &verify, &|identity| identity.alive_exact())?;
    atomic_json(
        &ctx.root.join("last-completed-cleanup.json"),
        &serde_json::json!({"schema":1,"warnings":cleanup_warnings}),
    )?;
    prune_backups(&ctx, Some(current), &verify, &|identity| {
        identity.alive_exact()
    })
}

fn cleanup_completed(ctx: &Context, check: Verify<'_>, alive: Alive<'_>) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    for entry in fs::read_dir(&ctx.root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if !name.to_str().is_some_and(nonce) {
            continue;
        }
        let folder = entry.path();
        let safe: Result<bool> = (|| {
            let (request, update) = request_in(ctx, &folder, check)?;
            let receipt: super::apply::ApplyReceipt =
                serde_json::from_slice(&limited_json(&folder.join("result.json"))?)
                    .map_err(|e| e.to_string())?;
            if receipt.sequence != update.manifest().sequence
                || !receipt.passed && !receipt.rolled_back
                || alive(&request.process)?
                || protected(&folder, update.manifest().sequence, alive)?
            {
                return Ok(false);
            }
            Ok(true)
        })();
        if !matches!(safe, Ok(true)) {
            continue;
        }
        let Ok(_lease) = helper_lease(&folder) else {
            continue;
        };
        let cleanup: Result<()> = (|| {
            let (request, update) = request_in(ctx, &folder, check)?;
            let receipt: super::apply::ApplyReceipt =
                serde_json::from_slice(&limited_json(&folder.join("result.json"))?)
                    .map_err(|e| e.to_string())?;
            if receipt.sequence != update.manifest().sequence
                || !receipt.passed && !receipt.rolled_back
                || alive(&request.process)?
                || protected(&folder, update.manifest().sequence, alive)?
            {
                return Ok(());
            }
            // Validate every auxiliary EXE before deleting any file in this
            // completed folder. A damaged object remains intact as evidence.
            let mut verified_paths = Vec::new();
            for name in ["helper.exe", "replacement.exe", "restore.exe"] {
                let path = folder.join(name);
                no_redirect(&path)?;
                if path.is_file() {
                    let expected = if name == "replacement.exe" {
                        &update.manifest().sha256
                    } else {
                        &request.old_sha256
                    };
                    if hash(&path)? != *expected {
                        return Err("已完成暂存目录中的可执行文件被改变，保留证据".into());
                    }
                    verified_paths.push(path);
                }
            }
            for path in verified_paths {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        if let Err(error) = cleanup {
            warnings.push(format!("{}: {error}", name.to_string_lossy()));
        }
    }
    Ok(warnings)
}

#[cfg(test)]
pub(super) fn fixture_backup_set(root: &Path) -> Result<()> {
    tests::old_backup_fixture(root)
}
#[cfg(test)]
pub(super) fn fixture_prune(root: &Path) -> Result<()> {
    tests::old_backup_prune(root)
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
