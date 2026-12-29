use nvshen_core::{
    accounts::Store as AccountStore,
    diagnostics::{prepare_session_rows, PreparedSessionRows},
    legacy_history::{Page, Query, Record, Store},
    settings::Store as SettingsStore,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashSet,
    fmt::{self, Write},
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};
use zeroize::Zeroizing;

const SOURCE_CHANGED: &str = "旧版目录设置已变化，请重新读取记录";
const COPY_ERROR: &str = "旧版记录或账号来源无法核实，未复制";
const COPY_LIMIT: &str = "legacy-copy-limit";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyPage {
    available: bool,
    archive_supported: bool,
    source_revision: Option<String>,
    #[serde(flatten)]
    page: Page,
}

#[derive(PartialEq, Eq)]
struct Source {
    revision: Option<String>,
    legacy: Option<PathBuf>,
}

fn bound_source(settings: &SettingsStore) -> Result<Source, String> {
    let revision = settings.snapshot()?.revision;
    let legacy = settings.legacy_source()?;
    if settings.snapshot()?.revision != revision {
        return Err(SOURCE_CHANGED.into());
    }
    Ok(Source { revision, legacy })
}

fn page_from(settings: &SettingsStore, query: &Query) -> Result<LegacyPage, String> {
    let original = bound_source(settings)?;
    let available = original.legacy.is_some();
    let page = match &original.legacy {
        Some(folder) => Store::new(&folder.join("result_history"))
            .list(query, &Default::default())
            .map_err(|_| "旧版执行记录读取失败，原文件未修改".to_owned())?,
        None => Page {
            rows: vec![],
            scanned: 0,
            matched: 0,
            next_offset: None,
            complete: true,
        },
    };
    if bound_source(settings)? != original {
        return Err(SOURCE_CHANGED.into());
    }
    Ok(LegacyPage {
        available,
        archive_supported: cfg!(windows) || cfg!(target_os = "android") && available,
        source_revision: original.revision,
        page,
    })
}

fn read_record(original: &Source, key: &str, revision: Option<&str>) -> Result<Record, String> {
    if original.revision.as_deref() != revision {
        return Err(SOURCE_CHANGED.into());
    }
    let folder = original.legacy.as_ref().ok_or("没有已导入的旧版记录目录")?;
    Store::new(&folder.join("result_history"))
        .read(key)
        .map_err(|_| "此条旧版记录无法读取，原文件已保留".to_owned())
}

fn record_from(
    settings: &SettingsStore,
    key: &str,
    revision: Option<&str>,
) -> Result<Record, String> {
    let original = bound_source(settings)?;
    let record = read_record(&original, key, revision)?;
    if bound_source(settings)? != original {
        return Err(SOURCE_CHANGED.into());
    }
    Ok(record)
}

fn read_current<T>(
    active_folder: impl Fn() -> Result<PathBuf, String>,
    read: impl FnOnce(&Path, &SettingsStore) -> Result<T, String>,
) -> Result<T, String> {
    let folder = active_folder()?;
    let data = read(
        &folder,
        &SettingsStore::new(folder.join("settings-v1.protected")),
    )?;
    if active_folder()? != folder {
        return Err(SOURCE_CHANGED.into());
    }
    Ok(data)
}

#[derive(Default)]
struct Report(Zeroizing<String>);

impl Write for Report {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.len() > crate::application_tools::CLIPBOARD_BYTES - self.0.len() {
            return Err(fmt::Error);
        }
        self.0.push_str(text);
        Ok(())
    }
}

fn line<'a>(value: &'a Value, fallback: &'a str) -> &'a str {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .unwrap_or(fallback)
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn part(out: &mut Report, value: &Value) -> fmt::Result {
    match value {
        Value::String(text) => out.write_str(text),
        Value::Number(number) => write!(out, "{number}"),
        Value::Bool(flag) => write!(out, "{flag}"),
        _ => out.write_str("?"),
    }
}

fn report_step(
    out: &mut Report,
    step: &Value,
    key: Option<&str>,
    catalog: &[nvshen_core::TaskSpec],
) -> Result<bool, fmt::Error> {
    if !step.is_object() {
        if step.as_str() == Some("[redacted]") {
            if let Some(task) = key.and_then(|key| catalog.iter().find(|task| task.key == key)) {
                writeln!(out, "\n{} · 已脱敏\n原记录未提供可复制详情", task.name)?;
                return Ok(true);
            }
        }
        return Ok(false);
    }
    if let Some(finalization) = step.get("finalization") {
        if finalization.is_object() {
            let failed = items(&finalization["errors"]).next().is_some();
            writeln!(
                out,
                "\n日常提交与活跃宝箱 · {}",
                if failed { "失败" } else { "已核对" }
            )?;
            if failed {
                for error in items(&finalization["errors"]) {
                    part(out, error)?;
                    out.write_char('\n')?;
                }
            } else {
                out.write_str("已领取宝箱：")?;
                for (index, chest) in items(&finalization["chests"]).enumerate() {
                    if index > 0 {
                        out.write_char('、')?;
                    }
                    part(out, chest)?;
                }
                out.write_char('\n')?;
            }
            return Ok(true);
        }
        return Ok(false);
    }
    let key = key.unwrap_or_else(|| line(&step["key"], ""));
    let finalizing = step["phase"].as_str() == Some("daily_finalization");
    if key.is_empty() && !finalizing {
        return Ok(false);
    }
    let name = if finalizing {
        "日常收尾"
    } else {
        catalog
            .iter()
            .find(|task| task.key == key)
            .map_or("未识别步骤", |task| task.name.as_str())
    };
    let remaining = step["remainingRewards"].as_u64().unwrap_or(0);
    let flag = |key: &str| step[key].as_bool() == Some(true);
    let status = if flag("manual") {
        "待手动"
    } else if flag("skipped") {
        if flag("ok") {
            "已跳过"
        } else {
            "未执行"
        }
    } else if step["ok"].as_bool() == Some(false) {
        "失败"
    } else if remaining > 0 || flag("deferred") {
        "待领取"
    } else {
        line(
            &step["status"],
            if flag("idle") {
                "暂无操作"
            } else {
                "已完成"
            },
        )
    };
    writeln!(
        out,
        "\n{} · {status}\n{}",
        line(&step["name"], name),
        line(&step["detail"], "未提供步骤说明")
    )?;
    if remaining > 0 {
        writeln!(out, "仍有 {remaining} 项奖励待领取")?;
    }
    Ok(true)
}

fn render_report(record: &Record) -> Result<Report, fmt::Error> {
    let result = &record.details["result"];
    let daily = &result["daily"];
    let catalog = nvshen_core::tasks().unwrap_or_default();
    let state = line(&result["state"], "等待");
    let mut out = Report::default();
    writeln!(
        out,
        "{} · 执行详情\n{state}",
        line(&record.details["label"], "")
    )?;
    if let Some(detail) = result["detail"]
        .as_str()
        .filter(|detail| !detail.is_empty())
    {
        writeln!(out, "{detail}")?;
    }
    let mut written = false;
    let mut details = HashSet::new();
    if let Some(steps) = daily["tasks"].as_array() {
        for step in steps {
            if report_step(&mut out, step, None, &catalog)? {
                details.insert(line(&step["detail"], ""));
                written = true;
            }
        }
    } else if let Some(steps) = result["taskResults"].as_object() {
        for (key, step) in steps {
            if report_step(&mut out, step, Some(key.as_str()), &catalog)? {
                details.insert(line(&step["detail"], ""));
                written = true;
            }
        }
    }
    for pending in items(&daily["pending"]).filter(|pending| pending.is_object()) {
        writeln!(out, "\n{} · 待办", line(&pending["name"], "日常待办"))?;
        if items(&pending["progress"]).next().is_some() {
            for (index, progress) in items(&pending["progress"]).enumerate() {
                if index > 0 {
                    out.write_char('、')?;
                }
                part(&mut out, &progress["value"])?;
                out.write_char('/')?;
                part(&mut out, &progress["target"])?;
            }
            out.write_char('\n')?;
        } else if let Some(remaining) = pending["remaining"].as_u64().filter(|n| *n > 0) {
            writeln!(out, "待领取 {remaining} 项")?;
        } else {
            writeln!(out, "尚未达成或提交")?;
        }
        written = true;
    }
    for error in items(&daily["errors"]) {
        if error.as_str().is_some_and(|text| details.contains(text)) {
            continue;
        }
        out.write_str("\n日常收尾 · 失败\n")?;
        part(&mut out, error)?;
        out.write_char('\n')?;
        written = true;
    }
    if !written {
        writeln!(
            out,
            "\n登录与执行状态 · {state}\n{}",
            line(&result["detail"], "尚无步骤结果")
        )?;
    }
    out.write_str("\n账号日志\n")?;
    for log in items(&record.details["logs"]) {
        part(&mut out, log)?;
        out.write_char('\n')?;
    }
    Ok(out)
}

fn prepare_copy(
    folder: &Path,
    settings: &SettingsStore,
    key: &str,
    revision: Option<&str>,
    digest: &str,
) -> Result<(Source, PreparedSessionRows<String>), String> {
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(COPY_ERROR.into());
    }
    let original = bound_source(settings).map_err(|_| COPY_ERROR)?;
    let record = read_record(&original, key, revision).map_err(|_| COPY_ERROR)?;
    if !record.decoded_sha256.eq_ignore_ascii_case(digest) {
        return Err(COPY_ERROR.into());
    }
    let accounts = AccountStore::new(folder.join("accounts-v1.json"));
    let report = prepare_session_rows(&accounts, original.legacy.as_deref(), |redact| {
        let raw = render_report(&record).map_err(|_| COPY_LIMIT)?;
        let text = redact(raw.0.as_str());
        if text.len() > crate::application_tools::CLIPBOARD_BYTES {
            return Err(COPY_LIMIT.into());
        }
        if text.is_empty() || text.contains('\0') {
            return Err(COPY_ERROR.into());
        }
        Ok(text)
    })
    .map_err(|err| {
        if err == COPY_LIMIT {
            err
        } else {
            COPY_ERROR.into()
        }
    })?;
    Ok((original, report))
}

#[tauri::command]
pub async fn legacy_execution_history(app: AppHandle, query: Query) -> Result<LegacyPage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        read_current(
            || crate::data_generation::folder(&app),
            |_, settings| page_from(settings, &query),
        )
    })
    .await
    .map_err(|_| "旧版执行记录读取未完成".to_owned())?
}

#[tauri::command]
pub async fn legacy_execution_history_record(
    app: AppHandle,
    source: String,
    revision: Option<String>,
) -> Result<Record, String> {
    tauri::async_runtime::spawn_blocking(move || {
        read_current(
            || crate::data_generation::folder(&app),
            |_, settings| record_from(settings, &source, revision.as_deref()),
        )
    })
    .await
    .map_err(|_| "旧版记录详情读取未完成".to_owned())?
}

#[tauri::command]
pub async fn legacy_execution_history_copy(
    window: tauri::Window,
    app: AppHandle,
    source: String,
    revision: Option<String>,
    decoded_sha256: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err(COPY_ERROR.into());
    }
    crate::migration_transfer::admit_new_work(&app)?;
    let host = app.state::<crate::desktop_lifecycle::Controller>();
    let epoch = host.foreground_epoch()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = app
            .state::<crate::migration_transfer::Gate>()
            .begin_local_write()?;
        read_current(
            || crate::data_generation::folder(&app),
            |folder, settings| {
                let (original, report) = prepare_copy(
                    folder,
                    settings,
                    &source,
                    revision.as_deref(),
                    &decoded_sha256,
                )?;
                app.state::<crate::desktop_lifecycle::Controller>()
                    .while_foreground(epoch, || {
                        if bound_source(settings).map_err(|_| COPY_ERROR)? != original {
                            return Err(COPY_ERROR.into());
                        }
                        report.current().map_err(|_| COPY_ERROR)?;
                        Ok(report.rendered)
                    })
            },
        )
    })
    .await
    .map_err(|_| COPY_ERROR)?
}

#[tauri::command]
pub async fn legacy_execution_history_archive(
    app: AppHandle,
    revision: String,
) -> Result<usize, String> {
    if !cfg!(any(windows, target_os = "android")) {
        return Err("此平台不支持归档旧版记录".into());
    }
    if revision.len() != 64 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("旧版目录设置已变化，请重新读取记录".into());
    }
    crate::migration_transfer::admit_new_work(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        use nvshen_core::migration::generation::{source_hold, Exclusive};
        let root = crate::data_generation::root(&app)?;
        let _generation = Exclusive::acquire(&root)?;
        if source_hold(&root)? {
            return Err("原数据正在等待迁移确认，未归档旧版记录".into());
        }
        crate::migration_transfer::admit_new_work(&app)?;
        crate::settings::store(&app)?
            .archive_legacy_history(&revision)
            .map(|report| report.archived)
    })
    .await
    .map_err(|_| "旧版执行记录归档未完成".to_owned())?
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn query() -> Query {
        Query {
            limit: 20,
            ..Default::default()
        }
    }

    fn imported(root: &std::path::Path, source: &std::path::Path) -> SettingsStore {
        fs::create_dir_all(source.join("result_history")).unwrap();
        fs::write(source.join("task_params.json"), b"{}").unwrap();
        fs::write(
            source.join("result_history/fixture.json"),
            serde_json::to_vec(&json!({
                "schema":1, "at":"2026-11-05T01:00:00+08:00", "label":"Fixture",
                "kind":"daily", "result":{"state":"pending","token":"must-not-escape"},
                "logs":["password=must-not-escape"],
            }))
            .unwrap(),
        )
        .unwrap();
        let store = SettingsStore::new(root.join("settings.protected"));
        store.import_folder(None, source).unwrap();
        store
    }

    #[test]
    fn legacy_history_without_import_has_no_rows_and_never_creates_source_or_settings() {
        let temp = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(temp.path().join("settings.protected"));
        let page = page_from(&store, &query()).unwrap();
        assert!(!page.available);
        assert!(page.source_revision.is_none());
        assert!(page.page.rows.is_empty() && page.page.complete);
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
        assert!(record_from(&store, "fixture.json", None).is_err());
    }

    #[test]
    fn legacy_history_commands_bind_imported_source_revision_and_keep_original_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("legacy");
        let store = imported(temp.path(), &source);
        let before = fs::read(source.join("result_history/fixture.json")).unwrap();
        let page = page_from(&store, &query()).unwrap();
        assert!(page.available && page.page.rows.len() == 1);
        let record = record_from(
            &store,
            &page.page.rows[0].source,
            page.source_revision.as_deref(),
        )
        .unwrap();
        assert!(!serde_json::to_string(&record)
            .unwrap()
            .contains("must-not-escape"));
        assert_eq!(
            fs::read(source.join("result_history/fixture.json")).unwrap(),
            before
        );
        assert!(!source.join("diamond_spending.sqlite3").exists());
    }

    #[test]
    fn legacy_history_old_revision_is_refused_after_source_folder_changes() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        let store = imported(temp.path(), &first);
        let old = page_from(&store, &query()).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(second.join("task_params.json"), b"{}").unwrap();
        store
            .import_folder(old.source_revision.as_deref(), &second)
            .unwrap();
        assert!(record_from(&store, "fixture.json", old.source_revision.as_deref()).is_err());
        let latest = page_from(&store, &query()).unwrap();
        assert!(latest.page.rows.is_empty() && latest.page.complete);
        assert_ne!(old.source_revision, latest.source_revision);
        assert!(!second.join("result_history").exists());
    }

    #[test]
    fn legacy_history_archive_keeps_current_settings_and_refuses_a_stale_source() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let old_source = temp.path().join("old");
        let new_source = temp.path().join("current");
        let store = imported(&root, &old_source);
        let old = store.snapshot().unwrap().revision.unwrap();
        let old_bytes = fs::read(old_source.join("result_history/fixture.json")).unwrap();
        fs::create_dir_all(new_source.join("result_history")).unwrap();
        fs::write(new_source.join("task_params.json"), b"{}").unwrap();
        let raw = br#"{"schema":1,"at":"2000-01-01T00:00:00+08:00","label":"Fixture","kind":"daily","result":{"state":"pending"},"logs":["unknown write evidence"]}"#;
        fs::write(new_source.join("result_history/old.json"), raw).unwrap();
        let current = store
            .import_folder(Some(&old), &new_source)
            .unwrap()
            .revision
            .unwrap();
        let protected = fs::read(root.join("settings.protected")).unwrap();
        assert!(store.archive_legacy_history(&old).is_err());
        assert_eq!(
            fs::read(new_source.join("result_history/old.json")).unwrap(),
            raw
        );
        assert_eq!(store.archive_legacy_history(&current).unwrap().archived, 1);
        let page = page_from(&store, &query()).unwrap();
        assert_eq!(page.page.rows[0].source, "archive/old.json.gz");
        let record = record_from(&store, &page.page.rows[0].source, Some(&current)).unwrap();
        assert_eq!(record.details["logs"][0], "unknown write evidence");
        let (_, copied) = prepare_copy(
            &root,
            &store,
            &record.source,
            Some(&current),
            &record.decoded_sha256,
        )
        .unwrap();
        assert!(copied.rendered.contains("unknown write evidence"));
        assert_eq!(
            fs::read(root.join("settings.protected")).unwrap(),
            protected
        );
        assert_eq!(
            fs::read(old_source.join("result_history/fixture.json")).unwrap(),
            old_bytes
        );
    }

    #[test]
    fn legacy_history_detail_never_accepts_an_arbitrary_folder_or_escape_key() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("legacy");
        let store = imported(temp.path(), &source);
        let page = page_from(&store, &query()).unwrap();
        for key in [
            "../task_params.json",
            "C:/secret.json",
            "archive/../../task_params.json",
        ] {
            assert!(record_from(&store, key, page.source_revision.as_deref()).is_err());
        }
        let serialized = serde_json::to_string(&page).unwrap();
        assert!(!serialized.contains("legacy_source"));
        assert!(!serialized.contains(&temp.path().to_string_lossy().to_string()));
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), b"{}");
    }

    #[test]
    fn legacy_history_copy_keeps_steps_pending_and_full_logs_but_redacts_credentials() {
        const PRIVATE: &str = "fixture-copy-known-private-words";
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("legacy");
        let store = imported(temp.path(), &folder);
        let credentials = folder.join("accounts_saved.json");
        fs::write(&credentials, format!(r#"{{"fixture":"{PRIVATE}"}}"#)).unwrap();
        let row = json!({
            "schema": 1, "at": "2026-11-05T01:00:00+08:00", "label": format!("角色 {PRIVATE}"),
            "kind": "daily", "result": {
                "state": "待核实", "detail": "发送后未收到回包",
                "daily": {
                    "tasks": [
                        {"key":"fixture", "name":"已完成项", "ok":true, "detail":"结算已读回"},
                        {"key":"fixture", "name":"奖励", "remainingRewards": 2, "detail": format!("尚未领取 {PRIVATE}")},
                        {"finalization": {"chests": [1, 9_007_199_254_740_993_u64]}},
                    ],
                    "pending": [{"name":"任务进度", "progress":[{"value":1, "target":5}]}],
                    "errors": ["原收尾错误保留"],
                },
                "password": PRIVATE,
            },
            "logs": [format!("原账号日志 {PRIVATE}"), "显式 password=another-password", "最后一行"],
        });
        let path = folder.join("result_history/fixture.json");
        let bytes = serde_json::to_vec(&row).unwrap();
        fs::write(&path, &bytes).unwrap();
        let revision = store.snapshot().unwrap().revision;
        let record = record_from(&store, "fixture.json", revision.as_deref()).unwrap();
        let (_, report) = prepare_copy(
            temp.path(),
            &store,
            &record.source,
            revision.as_deref(),
            &record.decoded_sha256,
        )
        .unwrap();
        for fragment in [
            "角色 [redacted] · 执行详情",
            "待核实\n发送后未收到回包",
            "已完成项 · 已完成\n结算已读回",
            "奖励 · 待领取\n尚未领取 [redacted]",
            "仍有 2 项奖励待领取",
            "已领取宝箱：1、9007199254740993",
            "任务进度 · 待办\n1/5",
            "原收尾错误保留",
            "账号日志\n原账号日志 [redacted]",
            "最后一行",
        ] {
            assert!(report.rendered.contains(fragment), "missing: {fragment}");
        }
        assert!(!report.rendered.contains(PRIVATE));
        assert!(!report.rendered.contains("another-password"));
        assert!(report.current().is_ok());
        fs::write(credentials, b"{}").unwrap();
        assert!(report.current().is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert!(!temp.path().join("accounts-v1.json").exists());
    }

    #[test]
    fn legacy_history_copy_refuses_new_bytes_under_same_name_and_never_truncates() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("legacy");
        let store = imported(temp.path(), &folder);
        let revision = store.snapshot().unwrap().revision;
        let old = record_from(&store, "fixture.json", revision.as_deref()).unwrap();
        let path = folder.join("result_history/fixture.json");
        let mut replacement = old.details;
        replacement["logs"] =
            json!(["行".repeat(crate::application_tools::CLIPBOARD_BYTES / 3 + 1)]);
        let bytes = serde_json::to_vec(&replacement).unwrap();
        fs::write(&path, &bytes).unwrap();
        let current = record_from(&store, "fixture.json", revision.as_deref()).unwrap();
        let attempt = |digest: &str| {
            prepare_copy(
                temp.path(),
                &store,
                "fixture.json",
                revision.as_deref(),
                digest,
            )
            .err()
        };
        assert_eq!(attempt(&old.decoded_sha256).as_deref(), Some(COPY_ERROR));
        assert_eq!(
            attempt(&current.decoded_sha256).as_deref(),
            Some(COPY_LIMIT)
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn legacy_history_copy_expands_old_batch_steps_and_masks_native_credentials() {
        use nvshen_core::{accounts::NewAccount, login::Channel};

        const PRIVATE: &str = "synthetic-native-history-passphrase";
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("legacy");
        let store = imported(temp.path(), &folder);
        let accounts_path = temp.path().join("accounts-v1.json");
        let accounts = AccountStore::new(accounts_path.clone());
        accounts
            .add(
                None,
                NewAccount::temporary("copy-fixture".into(), PRIVATE.into(), Channel::H365),
            )
            .unwrap();
        let before = fs::read(&accounts_path).unwrap();
        fs::write(
            folder.join("result_history/fixture.json"),
            serde_json::to_vec(&json!({
                "schema": 1, "at": "2026-11-05T01:00:00+08:00", "label": "角色", "kind": "batch",
                "result": {"state":"原结束状态", "taskResults": {
                    "mail": {"ok":true, "detail":"邮件已读取"},
                    "sign": "[redacted]",
                    "fixture": {"name":"未执行的请求", "skipped":true, "ok":false, "detail":"原发送状态"},
                }},
                "logs": [format!("old note contains {PRIVATE}")],
            }))
            .unwrap(),
        )
        .unwrap();
        let revision = store.snapshot().unwrap().revision;
        let record = record_from(&store, "fixture.json", revision.as_deref()).unwrap();
        let (_, report) = prepare_copy(
            temp.path(),
            &store,
            &record.source,
            revision.as_deref(),
            &record.decoded_sha256,
        )
        .unwrap();
        let catalog = nvshen_core::tasks().unwrap();
        let mail = catalog.iter().find(|task| task.key == "mail").unwrap();
        let sign = catalog.iter().find(|task| task.key == "sign").unwrap();
        assert!(report
            .rendered
            .contains(&format!("{} · 已完成\n邮件已读取", mail.name)));
        assert!(report.rendered.contains(&format!("{} · 已脱敏", sign.name)));
        assert!(report
            .rendered
            .contains("未执行的请求 · 未执行\n原发送状态"));
        assert!(report.rendered.contains("old note contains [redacted]"));
        assert!(!report.rendered.contains(PRIVATE));
        assert_eq!(fs::read(accounts_path).unwrap(), before);
    }

    #[test]
    fn legacy_history_read_rejects_a_reply_from_the_replaced_data_generation() {
        let temp = tempfile::tempdir().unwrap();
        let before = temp.path().join("before");
        let after = temp.path().join("after");
        let active = std::cell::Cell::new(&before);
        let read = read_current(
            || Ok(active.get().clone()),
            |folder, _| {
                assert_eq!(folder, before);
                active.set(&after);
                Ok("previous generation")
            },
        );
        assert_eq!(read.unwrap_err(), SOURCE_CHANGED);
    }
}
