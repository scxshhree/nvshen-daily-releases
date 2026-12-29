#![recursion_limit = "256"]

use nvshen_core::login::{
    service::{ForegroundRequestId, LicenseStatus, LoginService, Snapshot},
    Channel,
};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::{Path, PathBuf}};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
mod accounts;
mod saved_account_import;
mod legacy_attach;
mod application_tools;
mod environment_selfcheck;
mod session_log;
mod shop_catalog;
mod public_profile;
mod formation;
mod data_generation;
mod batch;
mod manual_spend;
mod scheduler;
mod caretaker;
mod history;
mod diamond_ledger;
mod settings_backup;
mod diagnostics;
mod legacy_history;
mod settings;
mod desktop_lifecycle;
mod migration_transfer;
mod shutdown;
mod stargod;
mod holy_refine;
mod updater;
mod xigu_sdk;

#[tauri::command]
async fn query_login_roles(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    account: String,
    password: String,
    channel: Channel,
    server_id: Option<String>,
) -> Result<Snapshot, String> {
    let mut password=zeroize::Zeroizing::new(password);
    let preparing = app.clone();
    let sdk_dir = tauri::async_runtime::spawn_blocking(move || {
        migration_transfer::admit_new_work(&preparing)?;
        if channel == Channel::Xigu {
            Ok::<_, String>(Some(data_generation::folder(&preparing)?))
        } else {
            Ok(None)
        }
    })
    .await
    .map_err(|_| "登录环境检查未完成".to_owned())??;
    if let Some(dir) = sdk_dir {
        service.set_sdk_directory(dir)?;
    }
    service
        .query_roles(account, std::mem::take(&mut *password), channel, server_id)
        .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RoleEntry {
    #[serde(flatten)]
    snapshot: Snapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    login_name_saved: Option<settings::LoginNameSaved>,
}

#[tauri::command]
async fn enter_login_role(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    generation: u64,
    rid: u32,
    server_id: String,
) -> Result<RoleEntry, String> {
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "登录状态检查未完成".to_owned())??;
    let target = settings::LoginNameTarget::capture(&app).await;
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "登录状态检查未完成".to_owned())??;
    let operation = service.operation_revision().wrapping_add(1);
    let snapshot = service.enter(generation, rid, server_id.clone()).await?;
    let login_name_saved = match (target, &snapshot.account) {
        (Some(target), Some(account)) if snapshot.connected && snapshot.generation == generation
            && snapshot.selected.as_ref().is_some_and(|role| role.rid == rid && role.server_id == server_id)
            && service.operation_revision() == operation =>
        {
            target.remember(&app, service.inner().clone(), operation, account.clone()).await
        }
        _ => None,
    };
    Ok(RoleEntry { snapshot, login_name_saved })
}

#[tauri::command]
fn cancel_login(service: tauri::State<'_, std::sync::Arc<LoginService>>) {
    service.cancel();
}

#[tauri::command]
fn stop_foreground_request(service: tauri::State<'_, std::sync::Arc<LoginService>>, request_id: nvshen_core::login::service::ForegroundRequestId) -> Result<bool, String> {
    service.stop_foreground_request(request_id)
}

#[tauri::command]
async fn disconnect_login(service: tauri::State<'_, std::sync::Arc<LoginService>>) -> Result<(), String> {
    service.disconnect().await;
    Ok(())
}

#[tauri::command]
async fn login_snapshot(service: tauri::State<'_, std::sync::Arc<LoginService>>) -> Result<Snapshot, String> {
    Ok(service.snapshot().await)
}

#[tauri::command]
async fn execute_tasks(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    keys: Vec<String>,
    generation: u64,
    rid: u32,
    server_id: String,
    revision: Option<String>,
    dungeon_lobby: Option<bool>,
    gem_shortcut: Option<nvshen_core::tasks::GemShortcut>,
    activity_claim_token: Option<String>,
    spend_token: Option<String>,
    preset_key: Option<String>,
    progress_id: Option<String>,
    remember_selection: Option<bool>,
    selection_keys: Option<Vec<String>>,
) -> Result<nvshen_core::tasks::Batch, String> {
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "任务准入检查未完成".to_owned())??;
    let progress_id = progress_id
        .map(|id| uuid::Uuid::parse_str(&id).map(|id| id.to_string()))
        .transpose()
        .map_err(|_| "任务进度标识无效")?;
    let expected = service.operation_revision();
    if gem_shortcut.is_some() && keys != ["gemrealm"] {
        return Err("寶石專殺只允许当前角色单次手动执行".into());
    }
    if activity_claim_token.is_some() && (keys != ["actclaim"] || dungeon_lobby == Some(true) || gem_shortcut.is_some() || spend_token.is_some()) {
        return Err("活动领奖预览只能单独确认".into());
    }
    let remember_selection = remember_selection == Some(true);
    if remember_selection && (dungeon_lobby == Some(true) || gem_shortcut.is_some()
        || activity_claim_token.is_some() || preset_key.is_some()) {
        return Err("只有任务中心执行勾选项时才保存选择".into());
    }
    let selection = match (remember_selection, selection_keys.as_deref()) {
        (true, Some(selected)) if selected.len() <= 1000 && keys.iter().all(|key| selected.contains(key)) => Some(selected),
        (true, None) => Some(keys.as_slice()),
        (false, None) => None,
        _ => return Err("执行项不在勾选范围内，未保存或执行".into()),
    };
    if let Some(key) = preset_key.as_deref() {
        if dungeon_lobby == Some(true) || activity_claim_token.is_some() || gem_shortcut.is_some() {
            return Err("预设清单不能与单项确认或副本批次混用".into());
        }
        settings::require_current_preset_run(&app, revision.as_deref(), key, &keys).await?;
    } else {
        let plan = nvshen_core::plan(&keys)?;
        if !plan.runnable {
            return Err(plan.reason.into());
        }
    }
    let preparing=app.clone();
    let checked_revision = revision.clone();
    let admission = tauri::async_runtime::spawn_blocking(move || {
        migration_transfer::admit_new_work(&preparing)?;
        let admission=execution_task_admission(&preparing, checked_revision.as_deref())?;
        let admission=if let Some(shortcut)=gem_shortcut {admission.for_gem_shortcut(shortcut)?} else {admission};
        migration_transfer::admit_new_work(&preparing)?;
        Ok::<_,String>(admission)
    })
    .await
    .map_err(|_| "任务参数读取未完成")??;
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "任务准入检查未完成".to_owned())??;
    if let Some(token)=activity_claim_token {
        let token=token.parse().map_err(|_| "无效活动预览编号")?;
        return service.confirm_activity_claims(token,generation,rid,server_id,admission,expected).await;
    }
    let mut saved_selection = None;
    let admission = manual_spend::require_foreground(
        &app, service.inner(), expected, generation, rid, &server_id, revision.clone(), &keys,
        dungeon_lobby == Some(true), admission, spend_token.as_deref(),
        selection, &mut saved_selection,
    ).await;
    if let (Some(progress_id), Some(settings)) = (&progress_id, saved_selection) {
        use tauri::Emitter;
        #[derive(Clone, Serialize)]
        #[serde(rename_all = "camelCase")]
        struct SelectionSaved<'a> {
            progress_id: &'a str,
            previous_revision: Option<&'a str>,
            settings: &'a nvshen_core::settings::Snapshot,
        }
        let _ = app.emit_to("main", "task-selection-saved", SelectionSaved {
            progress_id, previous_revision: revision.as_deref(), settings: &settings,
        });
    }
    let admission = admission?;
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "任务准入检查未完成".to_owned())??;
    let admission = if dungeon_lobby == Some(true) {
        admission.for_daily_dungeon_lobby()
    } else {
        admission
    };
    let admission = observe_task_steps(&app, admission, progress_id);
    if preset_key.is_some() {
        return service.run_prepared_preset_after_preparation(keys, generation, rid, server_id, admission, expected).await;
    }
    service
        .run_prepared_tasks_after_preparation(keys, generation, rid, server_id, admission, Some(expected))
        .await
}

#[tauri::command]
async fn preview_activity_claims(
    app:tauri::AppHandle,service:tauri::State<'_,std::sync::Arc<LoginService>>,
    generation:u64,rid:u32,server_id:String,revision:Option<String>,request_id:ForegroundRequestId,
    requested_bids:Option<Vec<u32>>,
    requested_tier:Option<nvshen_core::login::service::ManualActivityTier>,
)->Result<nvshen_core::login::service::ClaimPreview,String>{
    let expected=service.operation_revision();
    let preparing=app.clone();
    let admission=tauri::async_runtime::spawn_blocking(move||{
        migration_transfer::admit_new_work(&preparing)?;
        let admission = execution_task_admission(&preparing,revision.as_deref())?;
        migration_transfer::admit_new_work(&preparing)?;
        Ok::<_, String>(admission)
    }).await.map_err(|_|"活动领奖设置读取未完成")??;
    request_id.run(service.preview_activity_claims(generation,rid,server_id,admission,expected,requested_bids,requested_tier)).await
}

async fn labyrinth_merchant_admission(
    app: &tauri::AppHandle,
    revision: String,
) -> Result<nvshen_core::tasks::ExecutionAdmission, String> {
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        migration_transfer::admit_new_work(&preparing)?;
        let folder = execution_data_folder(&preparing)?;
        let admission = execution_task_admission_in(&folder, Some(&revision))?;
        migration_transfer::admit_new_work(&preparing)?;
        if execution_data_folder(&preparing)? != folder {
            return Err("迷宫商店资料目录已切换，请重新查看货架".into());
        }
        Ok::<_, String>(admission)
    })
    .await
    .map_err(|_| "迷宫商店设置读取未完成".to_owned())?
}

#[tauri::command]
async fn labyrinth_merchant_snapshot(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    generation: u64,
    rid: u32,
    server_id: String,
    revision: String,
    request_id: ForegroundRequestId,
) -> Result<nvshen_core::login::service::LabyrinthMerchantSnapshot, String> {
    let expected = service.operation_revision();
    let admission = labyrinth_merchant_admission(&app, revision).await?;
    request_id.run(service.labyrinth_merchant_snapshot(generation, rid, server_id, admission, expected)).await
}

#[tauri::command]
async fn labyrinth_merchant_buy(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    generation: u64,
    rid: u32,
    server_id: String,
    revision: String,
    offer_id: String,
    row_id: u32,
    request_id: ForegroundRequestId,
) -> Result<nvshen_core::login::service::LabyrinthMerchantPurchase, String> {
    let offer_id = offer_id.parse().map_err(|_| "迷宫商店预览编号无效")?;
    let expected = service.operation_revision();
    let admission = labyrinth_merchant_admission(&app, revision).await?;
    request_id.run(service.labyrinth_merchant_buy(generation, rid, server_id, admission, expected, offer_id, row_id)).await
}

fn execution_task_admission(
    app: &tauri::AppHandle,
    revision: Option<&str>,
) -> Result<nvshen_core::tasks::ExecutionAdmission, String> {
    execution_task_admission_in(&execution_data_folder(app)?, revision)
}

fn execution_data_folder(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
        return data_generation::root(app);
    }
    data_generation::folder(app)
}

fn execution_task_admission_in(
    folder: &Path,
    revision: Option<&str>,
) -> Result<nvshen_core::tasks::ExecutionAdmission, String> {
    let store = nvshen_core::settings::Store::new(folder.join("settings-v1.protected"));
    nvshen_core::tasks::ExecutionAdmission::load(
        &store,
        revision,
        &folder.join("free-rewards-v1.sqlite3"),
    )
}

fn require_manual_daily_folder(prepared: &Path, active: &Path) -> Result<(), String> {
    if prepared != active {
        return Err("日常资料目录已变化，请刷新后重新确认".into());
    }
    Ok(())
}

#[tauri::command]
async fn execute_manual_daily(
    app:tauri::AppHandle,service:tauri::State<'_,std::sync::Arc<LoginService>>,generation:u64,rid:u32,
    server_id:String,revision:Option<String>,dispatch_refresh_diamonds:bool,
)->Result<nvshen_core::tasks::Batch,String>{
    let expected=service.operation_revision();
    let preparing=app.clone();
    let admission=tauri::async_runtime::spawn_blocking(move||{
        migration_transfer::admit_new_work(&preparing)?;
        let folder=execution_data_folder(&preparing)?;
        let admission=execution_task_admission_in(&folder,revision.as_deref())?;
        migration_transfer::admit_new_work(&preparing)?;
        require_manual_daily_folder(&folder,&execution_data_folder(&preparing)?)?;
        Ok::<_,String>(admission)
    }).await.map_err(|_|"日常设置读取未完成")??;
    let admission=observe_manual_daily(&app,admission);
    Box::pin(service.run_manual_daily_after_preparation(
        generation,rid,server_id,admission,dispatch_refresh_diamonds,Some(expected),
    )).await
}

#[cfg(test)]
#[test]
fn manual_daily_refuses_preflight_from_another_data_generation() {
    let prepared = Path::new("data-generations").join("source");
    assert!(require_manual_daily_folder(&prepared, &prepared).is_ok());
    let active = prepared.with_file_name("receiver");
    assert!(require_manual_daily_folder(&prepared, &active).is_err());
}

fn observe_manual_daily(
    app: &tauri::AppHandle,
    admission: nvshen_core::tasks::ExecutionAdmission,
) -> nvshen_core::tasks::ExecutionAdmission {
    observe_task_steps(app, admission, None)
}

fn observe_task_steps(
    app: &tauri::AppHandle,
    admission: nvshen_core::tasks::ExecutionAdmission,
    progress_id: Option<String>,
) -> nvshen_core::tasks::ExecutionAdmission {
    use nvshen_core::login::service::ManualDailyStep;
    use tauri::Emitter;

    #[derive(Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ScopedStep<'a> {
        progress_id: &'a str,
        #[serde(flatten)]
        step: &'a ManualDailyStep,
    }

    let app = app.clone();
    admission.observe_manual_daily(move |step| {
        if let Some(progress_id) = progress_id.as_deref().filter(|_| step.task_index.is_some()) {
            let _ = app.emit_to("main", "manual-daily-step", ScopedStep { progress_id, step: &step });
        } else {
            let _ = app.emit_to("main", "manual-daily-step", step);
        }
    })
}

#[tauri::command]
async fn query_activity_snapshot(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    generation: u64,
    rid: u32,
    server_id: String,
    force: bool,
    request_id: Option<ForegroundRequestId>,
) -> Result<nvshen_core::activities::Snapshot, String> {
    let work = async {
        let preparing = app.clone();
        let folder = tauri::async_runtime::spawn_blocking(move || {
            migration_transfer::admit_new_work(&preparing)?;
            data_generation::folder(&preparing)
        })
        .await
        .map_err(|_| "活动目录读取未完成".to_owned())??;
        let (result, channel) = service.query_activities_scoped(generation, rid, server_id, force).await?;
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            migration_transfer::admit_new_work(&app)?;
            if data_generation::folder(&app)? != folder {
                return Err("活动记录所用数据已切换，请刷新".into());
            }
            let store = settings::store(&app)?;
            let legacy = store.legacy_source();
            let mut result = result.with_saved_cadence(&store);
            if let Ok(legacy) = legacy {
                result = result.record_discovery(&folder, legacy.as_deref(), channel);
            } else {
                result.discovery_error = Some("活动发现未能读取旧记录目录".into());
            }
            Ok(result)
        }).await.map_err(|_| "活动周期读取未完成".to_owned())?
    };
    match request_id { Some(id) => id.run(work).await, None => work.await }
}

#[tauri::command]
async fn query_activity_detail(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    generation: u64,
    rid: u32,
    server_id: String,
    bid: u32,
    force: bool,
    request_id: Option<ForegroundRequestId>,
) -> Result<nvshen_core::activities::details::Snapshot, String> {
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "活动准入检查未完成".to_owned())??;
    let work = service.query_activity_detail(generation, rid, server_id, bid, force);
    match request_id { Some(id) => id.run(work).await, None => work.await }
}

#[tauri::command]
async fn reconnect_login(app:tauri::AppHandle,service: tauri::State<'_, std::sync::Arc<LoginService>>) -> Result<Snapshot, String> {
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || migration_transfer::admit_new_work(&preparing))
        .await
        .map_err(|_| "重连状态检查未完成".to_owned())??;
    service.reconnect(true).await
}

#[tauri::command]
async fn set_auto_reconnect(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    revision: Option<String>,
    enabled: bool,
) -> Result<nvshen_core::settings::Snapshot, String> {
    let saved = settings::write_settings(&app, false, "设置保存未完成", move |app| {
        let store = settings::store(app)?;
        let snapshot = store.snapshot()?;
        if snapshot.revision != revision {
            return Err("设置已变化，请重新读取后修改自动重连".into());
        }
        let mut workspace = snapshot.workspace;
        workspace.auto_reconnect = enabled;
        store.save_workspace(revision.as_deref(), workspace, snapshot.selected)
    }).await?;
    service.set_auto_reconnect(enabled).await;
    Ok(saved)
}

#[tauri::command]
fn hold_login_recovery(service: tauri::State<'_, std::sync::Arc<LoginService>>) {
    service.hold_recovery();
}

#[tauri::command]
fn core_status() -> Result<nvshen_core::CoreStatus, String> {
    nvshen_core::status()
}

#[tauri::command]
async fn license_status(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
) -> Result<LicenseStatus, String> {
    desktop_lifecycle::allow_new_work(&app)?;
    service.license_status().await
}

#[tauri::command]
fn task_catalog() -> Result<Vec<nvshen_core::TaskSpec>, String> {
    let mut tasks = nvshen_core::tasks().map_err(|e| e.to_string())?;
    if let Some(old) = tasks.iter_mut().find(|task| task.key == "guildrace") {
        old.name = "旧公会副本（已停用）".into();
        old.description = "普通挑战和扫荡请使用公会 Boss。".into();
        old.selected_by_default = false;
    }
    Ok(tasks)
}

#[tauri::command]
fn inspect_plan(keys: Vec<String>) -> Result<nvshen_core::Plan, String> {
    nvshen_core::plan(&keys)
}

#[derive(Debug, Deserialize)]
struct LegacyAccount {
    account: String,
    #[serde(default)]
    channel: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    primary_role: Option<LegacyRole>,
}

#[derive(Debug, Deserialize)]
struct LegacyRole {
    name: String,
    rid: u64,
    srv_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountSummary {
    id: String,
    account: String,
    channel: String,
    note: String,
    role: Option<String>,
    server: Option<String>,
}

fn account_summaries(raw: &[u8]) -> Result<Vec<AccountSummary>, String> {
    let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
    let rows: Vec<LegacyAccount> =
        serde_json::from_slice(raw).map_err(|_| "账号文件格式无法读取，原文件未修改")?;
    if rows.len() > 1000 {
        return Err("账号文件条目过多".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut output = Vec::new();
    for row in rows {
        if row.account.is_empty()
            || row.account.len() > 256
            || row.channel.len() > 40
            || row.note.len() > 2048
        {
            return Err("账号摘要字段无效，未导入".into());
        }
        let id = format!("{}:{}:{}", row.channel.len(), row.channel, row.account);
        if !seen.insert(id.clone()) {
            continue;
        }
        if row
            .primary_role
            .as_ref()
            .is_some_and(|r| r.name.len() > 512 || r.srv_id.len() > 128)
        {
            return Err("角色摘要字段过长，未导入".into());
        }
        let (role, server) = row
            .primary_role
            .filter(|r| r.rid > 0 && !r.srv_id.is_empty())
            .map(|r| (Some(r.name), Some(r.srv_id)))
            .unwrap_or_default();
        output.push(AccountSummary {
            id,
            account: row.account,
            channel: row.channel,
            note: row.note,
            role,
            server,
        });
    }
    Ok(output)
}

#[tauri::command]
async fn import_account_summaries(
    app: tauri::AppHandle,
) -> Result<Option<Vec<AccountSummary>>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let selected = app
            .dialog()
            .file()
            .set_title("读取账号摘要")
            .add_filter("账号文件", &["json"])
            .blocking_pick_file();
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|_| "请选择本地账号文件")?;
        let file = std::fs::File::open(path).map_err(|_| "账号文件无法读取，原文件未修改")?;
        let mut raw = Vec::new();
        file.take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut raw)
            .map_err(|_| "账号文件读取失败")?;
        if raw.len() > 4 * 1024 * 1024 {
            return Err("账号文件过大".into());
        }
        account_summaries(&raw).map(Some)
    })
    .await
    .map_err(|_| "读取任务未完成".to_string())?
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewCheck {
    core_connected: bool,
    catalog_matches: bool,
    execution_blocked: bool,
    invalid_task_rejected: bool,
    navigation_works: bool,
    no_horizontal_overflow: bool,
    login_boundary_verified: bool,
    account_store_verified: bool,
    #[serde(default)]
    account_diagnostics: Option<serde_json::Value>,
    settings_store_verified: bool,
    task_runtime_verified: bool,
    #[serde(default)]
    task_runtime_diagnostics: Option<serde_json::Value>,
    activity_boundary_verified: bool,
    batch_boundary_verified: bool,
    reward_parameters_verified: bool,
    module_parameters_verified: bool,
    gift_code_preview_verified: bool,
    #[serde(default)]
    stargod_boundary_verified: bool,
    #[serde(default)]
    diamond_ledger_verified: bool,
    #[serde(default)]
    desktop_lifecycle_verified: bool,
    #[serde(default)]
    migration_startup_verified: bool,
    #[serde(default)]
    migration_startup_diagnostics: Option<serde_json::Value>,
    #[serde(default)]
    desktop_diagnostics: Option<serde_json::Value>,
    #[serde(default)]
    stargod_diagnostics: Option<serde_json::Value>,
    #[serde(default)]
    reward_diagnostics: Option<serde_json::Value>,
    #[serde(default)]
    module_diagnostics: Option<serde_json::Value>,
}

#[tauri::command]
fn finish_preview_check(app: tauri::AppHandle, check: PreviewCheck) -> Result<(), String> {
    if !cfg!(debug_assertions) || !std::env::args().any(|arg| arg == "--preview-selfcheck") {
        return Err("验收接口未启用".into());
    }
    let passed = check.module_diagnostics.as_ref().is_none_or(|value| value.get("error").is_none())
        && check.core_connected
        && check.catalog_matches
        && check.execution_blocked
        && check.invalid_task_rejected
        && check.navigation_works
        && check.no_horizontal_overflow
        && check.login_boundary_verified
        && check.account_store_verified
        && check.settings_store_verified
        && check.task_runtime_verified
        && check.activity_boundary_verified
        && check.batch_boundary_verified
        && check.reward_parameters_verified
        && check.module_parameters_verified
        && check.gift_code_preview_verified
        && check.stargod_boundary_verified
        && check.diamond_ledger_verified
        && check.desktop_lifecycle_verified
        && check.migration_startup_verified;
    let folder = std::env::current_exe()
        .map_err(|_| "无法定位验收目录")?
        .parent()
        .ok_or("缺少验收目录")?
        .join("preview-check");
    std::fs::create_dir_all(&folder).map_err(|_| "无法建立验收目录")?;
    let value = serde_json::json!({"passed":passed,"checks":check,"gameplayRequested":false,
                                  "realAccountsRead":false,"runtime":"Tauri 2 WebView2 + Rust",
                                  "appIdentifier":app.config().identifier});
    std::fs::write(
        folder.join("native-selfcheck.json"),
        serde_json::to_vec_pretty(&value).unwrap(),
    )
    .map_err(|_| "无法写入验收记录")?;
    if passed {
        app.get_webview_window("main")
            .ok_or("验收窗口已关闭")?
            .close()
            .map_err(|_| "验收窗口关闭请求未完成")?;
    } else {
        app.exit(1);
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // The desktop command and the session actor can run on different workers.
    // Keep both on the same runtime with enough stack for daily settlement.
    #[cfg(windows)]
    let _desktop_runtime = {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .thread_stack_size(24 * 1024 * 1024)
            .enable_all()
            .build()
            .expect("无法启动日常工作线程");
        tauri::async_runtime::set(runtime.handle().clone());
        runtime
    };
    #[cfg(target_os = "android")]
    nvshen_core::migration::initialize_sqlite_open_diagnostics();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_nvshen_keystore::init());
    #[cfg(not(target_os = "android"))]
    let builder = builder.plugin(
        tauri::plugin::Builder::<_, ()>::new("nvshen-desktop-session")
            .setup(|app, _| {
                let foreground = LoginService::new().map_err(|err| {
                    std::io::Error::other(format!("前台登录服务初始化失败 (login service initialization failed): {err}"))
                })?;
                if !app.manage(std::sync::Arc::new(foreground))
                    || !app.manage(nvshen_core::batch::Controller::new())
                {
                    return Err(std::io::Error::other("桌面会话控制器重复初始化 (desktop session controllers already initialized)").into());
                }
                Ok(())
            })
            .build(),
    );
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri::plugin::Builder::<_, ()>::new("nvshen-session-owners")
        .setup(|app, _| {
            // Android <=12 has no writable process-global temp directory. Use a
            // stable app-private root for both manual and batch native owners.
            // It deliberately stays outside replaceable data generations.
            let (storage, leases) = data_generation::AndroidStorage::discover(app)
                .map_err(std::io::Error::other)?;
            let foreground = LoginService::with_lease_root(leases.clone())
                .map_err(std::io::Error::other)?;
            if !app.manage(storage)
                || !app.manage(std::sync::Arc::new(foreground))
                || !app.manage(nvshen_core::batch::Controller::with_lease_root(leases)) {
                return Err(std::io::Error::other("native session owners already initialized").into());
            }
            Ok(())
        }).build());
    builder
        .manage(shutdown::Gate::default())
        .manage(session_log::Controller::default())
        .manage(desktop_lifecycle::Controller::default())
        .manage(batch::AutoGemRepeat::default())
        .manage(manual_spend::Gate::default())
        .manage(migration_transfer::Gate::default())
        .manage(settings_backup::Pending::default())
        .manage(saved_account_import::Pending::default())
        .manage(nvshen_core::scheduler::Controller::default())
        .manage(nvshen_core::stargod::public::Controller::default())
        .plugin(updater::plugin())
        .on_window_event(|window,event| {
            desktop_lifecycle::on_window_event(window,event);
            if desktop_lifecycle::hide_on_close(window,event){return;}
            shutdown::on_window_event(window,event);
            if matches!(event,tauri::WindowEvent::Destroyed) {
                desktop_lifecycle::destroyed(window);
                let app=window.app_handle().clone();let label=window.label().to_string();
                tauri::async_runtime::spawn(async move {
                    if let Some(controller)=app.try_state::<nvshen_core::stargod::public::Controller>() {controller.close_owner(&label).await;}
                });
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            migration_transfer::initialize(app.handle());
            desktop_lifecycle::start(app.handle());
            #[cfg(target_os = "android")]
            if data_generation::root(app.handle()).is_err() {
                // Keep the conflict visible without starting native workers.
                return Ok(());
            }
            // The settings screen retries and displays any storage error.
            let _ = settings::default_workspace(app.handle());
            scheduler::initialize(app.handle()).map_err(std::io::Error::other)?;
            #[cfg(all(desktop, target_os = "windows"))]
            caretaker::restore_saved_in_foreground(app.handle());
            batch::start_auto_gem_timer(app.handle());
            updater::start(app.handle());
            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let app2=app.clone();
                if let Ok(Ok(snapshot))=tauri::async_runtime::spawn_blocking(move || settings::store(&app2)?.snapshot()).await {
                    app.state::<std::sync::Arc<LoginService>>().set_auto_reconnect(snapshot.workspace.auto_reconnect).await;
                }
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    if app.webview_windows().is_empty() { break; }
                    app.state::<std::sync::Arc<LoginService>>().recovery_tick().await;
                }
            });
            Ok(())
        })
        .on_page_load(|view, payload| {
            #[cfg(target_os = "android")]
            if view.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished {
                desktop_lifecycle::main_webview_loaded(view.app_handle());
            }
            if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck")
                && payload.event() == tauri::webview::PageLoadEvent::Finished {
                let _ = view.eval(include_str!("preview_selfcheck.js"));
            }
        })
        .invoke_handler(tauri::generate_handler![application_tools::application_tools_snapshot,application_tools::application_open_data_directory,shop_catalog::shop_catalog_query,public_profile::public_profile_catalog,public_profile::public_profile_query,public_profile::public_partner_query,public_profile::public_nickname_search,scheduler::scheduler_snapshot,scheduler::scheduler_save,scheduler::scheduler_enable,scheduler::scheduler_import_legacy,scheduler::scheduler_bind_current,scheduler::scheduler_run_once,scheduler::scheduler_stop,formation::formation_query,formation::formation_preview,formation::formation_apply,formation::formation_global_plan,formation::formation_save_global_plan,holy_refine::holy_refine_partners,holy_refine::holy_refine_equipment,holy_refine::holy_refine_save_options,holy_refine::holy_refine_execute,holy_refine::holy_refine_stop,migration_transfer::migration_snapshot,migration_transfer::export_migration_package,migration_transfer::import_migration_package,migration_transfer::migration_resume_device,desktop_lifecycle::desktop_lifecycle_snapshot,desktop_lifecycle::desktop_preferences,desktop_lifecycle::save_desktop_preferences,desktop_lifecycle::desktop_explicit_exit,stargod::stargod_open,stargod::stargod_unlock,stargod::stargod_query,stargod::stargod_receipts,stargod::stargod_preview,stargod::stargod_apply,stargod::stargod_restore,stargod::stargod_close,updater::update_check_now,updater::update_snapshot,updater::update_cancel,updater::update_download,updater::update_install_after_exit,core_status, task_catalog, inspect_plan, import_account_summaries, finish_preview_check,
            batch::start_account_batch,batch::start_manual_daily_batch,batch::start_auto_gem_batch,batch::account_batch_snapshot,batch::stop_account_batch,batch::disconnect_account_batch,
            batch::repeat::auto_gem_repeat_snapshot,batch::repeat::set_auto_gem_repeat,batch::repeat::stop_auto_gem_repeat,
            caretaker::care_snapshot,caretaker::care_history,caretaker::care_read_recovery_options,caretaker::start_care_read_recovery,
            caretaker::start_care_legacy_reconciliation,caretaker::start_care_status_query,
            caretaker::start_care,caretaker::stop_care,
            history::execution_history, history::execution_history_record, history::execution_history_copy,
            application_tools::application_write_clipboard,
            application_tools::export_session_log,
            environment_selfcheck::environment_selfcheck,
            session_log::append_session_log,
            license_status,
            scheduler::scheduler_remove,
            formation::formation_query_hallows,
            diamond_ledger::today_diamond_ledger,diamond_ledger::diamond_ledger_history,diamond_ledger::care_dispatch_summary,
            settings_backup::settings_backup_export,settings_backup::settings_backup_inspect,settings_backup::settings_backup_restore,settings_backup::settings_backup_discard,
            updater::update_set_auto_download_optional,
            updater::update_install_apk,
            diagnostics::export_diagnostic_package,
            legacy_history::legacy_execution_history,
            legacy_history::legacy_execution_history_record,
            legacy_history::legacy_execution_history_copy,
            legacy_history::legacy_execution_history_archive,
            query_login_roles,enter_login_role,cancel_login,stop_foreground_request,disconnect_login,login_snapshot,reconnect_login,set_auto_reconnect,hold_login_recovery,execute_tasks,preview_activity_claims,manual_spend::preview_manual_task_spending,execute_manual_daily,query_activity_snapshot,query_activity_detail,
            labyrinth_merchant_snapshot,labyrinth_merchant_buy,
            accounts::saved_accounts,accounts::add_saved_account,accounts::save_current_account,accounts::edit_saved_account,
            accounts::remove_saved_accounts,accounts::saved_account_role_cache,accounts::query_saved_account_roles,
            accounts::remove_saved_account,accounts::import_saved_accounts,accounts::query_saved_account,accounts::bind_saved_account,
            saved_account_import::confirm_saved_account_import,saved_account_import::discard_saved_account_import,
            xigu_sdk::import_xigu_sdk,
            legacy_attach::attach_legacy_workspace,legacy_attach::legacy_caretaker_available,legacy_attach::import_legacy_caretaker,
            settings::pick_gift_codes,settings::save_gift_preset_codes,
            settings::workspace_settings,settings::create_local_workspace,settings::save_activity_discovery_enabled,settings::set_full_approval,settings::save_workspace_settings,settings::save_task_parameters,settings::donation_parameter_state,settings::dispatch_order_catalog,settings::dispatch_editor_state,settings::hotel_date_editor_state,settings::save_hotel_date_tier_settings,settings::shop_plan_edit,settings::shop_item_search,settings::preview_gift_codes,settings::care_profile,
            settings::save_care_profile,settings::clear_care_profile,settings::import_legacy_settings,settings::import_legacy_presets,settings::apply_task_preset,
            settings::revert_daily_preset,settings::save_task_preset,settings::save_parameter_preset,
            settings::save_bulk_parameter_preset,settings::apply_bulk_parameter_preset,
            settings::reset_task_parameter_defaults,settings::delete_task_preset])
        .run(tauri::generate_context!())
        .expect("Tauri workbench startup failed");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_guild_entry_is_preserved_in_catalog_but_cannot_run() {
        let catalog = task_catalog().unwrap();
        let old = catalog.iter().find(|task| task.key == "guildrace").unwrap();
        assert!(!old.selected_by_default && old.name.contains("已停用"));
        let enabled = core_status().unwrap().executable_task_keys;
        assert!(!enabled.contains(&"guildrace"));
        assert!(inspect_plan(vec!["guildboss".into(), "guildwar".into()]).unwrap().runnable);
        let rejected = inspect_plan(vec!["guildboss".into(), "guildrace".into()]).unwrap();
        assert!(!rejected.runnable && rejected.reason.contains("公会 Boss"));
    }

    #[test]
    fn summary_never_returns_password_or_protected_credentials() {
        let raw = br#"[{"account":"fixture","channel":"gjx","password":"secret","password_protected":"encrypted","primary_role":{"rid":42,"name":"Fixture","srv_id":"fixture"}}]"#;
        let rows = account_summaries(raw).unwrap();
        let json = serde_json::to_string(&rows).unwrap();
        assert!(!json.contains("secret"));
        assert!(!json.contains("encrypted"));
        assert!(!json.contains("password"));
        assert_eq!(rows[0].role.as_deref(), Some("Fixture"));
    }
    #[test]
    fn invalid_files_do_not_silently_become_empty_accounts() {
        assert!(account_summaries(br#"{"accounts":[]}"#).is_err());
        assert!(account_summaries(br#"[{"account":""}]"#).is_err());
    }

    #[test]
    fn summaries_accept_utf8_bom_and_deduplicate_without_merging_channels() {
        let mut raw = vec![0xef, 0xbb, 0xbf];
        raw.extend(br#"[{"account":"fixture","channel":"gjx"},{"account":"fixture","channel":"gjx"},{"account":"fixture","channel":"h365"}]"#);
        let rows = account_summaries(&raw).unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].id, rows[1].id);
        assert!(rows.iter().all(|r| r.role.is_none()));
    }
}
