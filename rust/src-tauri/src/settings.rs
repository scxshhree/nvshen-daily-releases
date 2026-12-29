use crate::{desktop_lifecycle, migration_transfer};
use nvshen_core::{
    login::service::LoginService,
    settings::{DateTierEdit, HotelDateEditorState, ParameterPresetScope, Snapshot, Store, Workspace},
};
use serde_json::Value;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub async fn shop_plan_edit(query:nvshen_core::shop_editor::EditQuery)->Result<nvshen_core::shop_editor::EditView,String>{
    tauri::async_runtime::spawn_blocking(move||nvshen_core::shop_editor::edit(query))
        .await.map_err(|_|"商店清单未能读取")?
}
#[tauri::command]
pub async fn shop_item_search(keyword:String)->Result<Vec<nvshen_core::shop_editor::Choice>,String>{
    tauri::async_runtime::spawn_blocking(move||nvshen_core::shop_editor::items(&keyword))
        .await.map_err(|_|"本地道具目录未能读取")?
}

#[tauri::command]
pub async fn dispatch_order_catalog()->Result<Vec<nvshen_core::dispatch_catalog::Order>,String>{
    tauri::async_runtime::spawn_blocking(nvshen_core::dispatch_catalog::orders)
        .await.map_err(|_|"派遣订单目录读取未完成")?
}

#[derive(serde::Serialize)]
pub struct DispatchEditorState{revision:Option<String>,fields:Value}
#[tauri::command]
pub async fn dispatch_editor_state(app:tauri::AppHandle,revision:Option<String>)->Result<DispatchEditorState,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let fields=store(&app)?.dispatch_editor_fields(revision.as_deref())?;
        Ok(DispatchEditorState{revision,fields})
    }).await.map_err(|_|"派遣原参数读取未完成")?
}

#[tauri::command]
pub async fn hotel_date_editor_state(
    app: tauri::AppHandle, revision: Option<String>,
) -> Result<HotelDateEditorState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        store(&app)?.hotel_date_editor_state(revision.as_deref())
    }).await.map_err(|_| "酒店約會档位读取未完成".to_owned())?
}

#[tauri::command]
pub async fn save_hotel_date_tier_settings(
    app: tauri::AppHandle, revision: Option<String>, edit: DateTierEdit,
) -> Result<Snapshot, String> {
    write_settings(&app, true, "酒店約會档位保存未完成", move |app| {
        store(app)?.save_hotel_date_tier_settings(revision.as_deref(), edit)
    }).await
}

#[tauri::command]
pub async fn donation_parameter_state(
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<nvshen_core::settings::DonationParameterState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        store(&app)?.donation_parameter_state(revision.as_deref())
    })
    .await
    .map_err(|_| "捐献参数读取未完成".to_owned())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CareProfile {
    revision: Option<String>,
    profile_key: Option<String>,
    value: Value,
}

fn verify_profile(current: Option<&str>, expected: Option<&str>) -> Result<(), String> {
    if current != expected {
        return Err("账号绑定角色已变化，请重新读取方案".into());
    }
    Ok(())
}

pub fn store(app: &tauri::AppHandle) -> Result<Store, String> {
    let folder =
        if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
            std::env::current_exe()
                .map_err(|_| "设置目录不可用")?
                .parent()
                .ok_or("设置目录不可用")?
                .join("preview-check")
                .join(format!("accounts-{}", std::process::id()))
        } else {
            super::data_generation::folder(app)?
        };
    Ok(Store::new(folder.join("settings-v1.protected")))
}

fn commit_settings<T>(
    gate: &migration_transfer::Gate,
    host: &desktop_lifecycle::Controller,
    epoch: u64,
    write: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let _permit = gate.begin_local_write()?;
    host.while_foreground(epoch, write)
}

pub(super) async fn write_settings<T: Send + 'static>(
    app: &AppHandle,
    idle_only: bool,
    failure: &'static str,
    write: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    migration_transfer::admit_new_work(app)?;
    let epoch = app.state::<desktop_lifecycle::Controller>().foreground_epoch()?;
    if idle_only {
        admit_idle_settings_change(app).await?;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        commit_settings(
            &app.state::<migration_transfer::Gate>(),
            &app.state::<desktop_lifecycle::Controller>(),
            epoch,
            || write(&app),
        )
    }).await.map_err(|_| failure.to_owned())?
}

pub(super) struct LoginNameTarget {
    store: Store,
    revision: Option<String>,
    epoch: u64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LoginNameSaved {
    pub previous_revision: Option<String>,
    pub settings: Snapshot,
}

impl LoginNameTarget {
    pub(super) async fn capture(app: &AppHandle) -> Option<Self> {
        let epoch = app.state::<desktop_lifecycle::Controller>().foreground_epoch().ok()?;
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let store = store(&app).ok()?;
            let revision = store.snapshot().ok()?.revision;
            Some(Self { store, revision, epoch })
        }).await.ok().flatten()
    }

    fn commit(
        self,
        gate: &migration_transfer::Gate,
        host: &desktop_lifecycle::Controller,
        account: &str,
        is_current: impl FnOnce() -> bool,
    ) -> Result<Option<LoginNameSaved>, String> {
        commit_settings(gate, host, self.epoch, || {
            if !is_current() { return Ok(None); }
            let settings = self.store.save_last_login_name(self.revision.as_deref(), account)?;
            if settings.revision == self.revision { return Ok(None); }
            Ok(Some(LoginNameSaved { previous_revision: self.revision, settings }))
        })
    }

    pub(super) async fn remember(
        self, app: &AppHandle, service: std::sync::Arc<LoginService>,
        operation: u64, account: String,
    ) -> Option<LoginNameSaved> {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            self.commit(&app.state::<migration_transfer::Gate>(),
                &app.state::<desktop_lifecycle::Controller>(), &account,
                || service.operation_revision() == operation).ok().flatten()
        }).await.ok().flatten()
    }
}

fn identity(app: &tauri::AppHandle, account_id: Option<&str>) -> Result<Option<String>, String> {
    let Some(account_id) = account_id else {
        return Ok(None);
    };
    let rows = super::accounts::store(app)?
        .snapshot()
        .map_err(|e| e.to_string())?;
    let account = rows
        .accounts
        .iter()
        .find(|row| row.id == account_id)
        .ok_or("所选账号已变化，请刷新")?;
    let role = account
        .primary_role
        .as_ref()
        .ok_or("请先为此账号绑定托管角色")?;
    nvshen_core::spending::identity(
        &account.account,
        account.channel.id(),
        role.rid,
        &role.server_id,
    )
    .map(Some)
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn workspace_settings(app: tauri::AppHandle) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || default_workspace(&app))
        .await
        .map_err(|_| "设置读取未完成".to_owned())?
}

#[tauri::command]
pub async fn create_local_workspace(app: AppHandle, revision: Option<String>) -> Result<Snapshot, String> {
    write_settings(&app, true, "本机工作区创建未完成", move |app| {
        store(app)?.create_local_workspace(revision.as_deref())
    }).await
}

pub(super) fn default_workspace(app: &AppHandle) -> Result<Snapshot, String> {
    let store = store(app)?;
    let saved = store.snapshot()?;
    if saved.task_source.is_some()
        || (cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck"))
    {
        return Ok(saved);
    }
    let gate = app.state::<migration_transfer::Gate>();
    if gate.active() {
        return Ok(saved);
    }
    let host = app.state::<desktop_lifecycle::Controller>();
    let epoch = host.foreground_epoch()?;
    match commit_settings(&gate, &host, epoch, || store.ensure_local_workspace()) {
        Ok(snapshot) => Ok(snapshot),
        Err(error) => match store.snapshot() {
            Ok(current) if current.task_source.is_some() => Ok(current),
            _ => Err(error),
        },
    }
}

#[tauri::command]
pub async fn save_activity_discovery_enabled(
    app: tauri::AppHandle,
    revision: Option<String>,
    enabled: bool,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "活动发现设置保存未完成", move |app| {
        store(app)?.save_activity_discovery_enabled(revision.as_deref(), enabled)
    }).await
}

#[tauri::command]
pub async fn set_full_approval(
    app: tauri::AppHandle,
    enabled: bool,
    revision: Option<String>,
) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        migration_transfer::admit_new_work(&app)?;
        let store = store(&app)?;
        let snapshot = store.snapshot()?;
        let mut workspace = snapshot.workspace;
        workspace.full_approval = enabled;
        store.save_workspace(revision.as_deref(), workspace, snapshot.selected)
    })
    .await
    .map_err(|_| "完全审批设置保存未完成".to_owned())?
}

#[tauri::command]
pub async fn save_workspace_settings(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    revision: Option<String>,
    workspace: Workspace,
    selected: Vec<String>,
) -> Result<Snapshot, String> {
    let service = service.inner().clone();
    write_settings(&app, false, "设置保存未完成", move |app| {
        let saved = store(app)?.save_workspace(revision.as_deref(), workspace, selected)?;
        tauri::async_runtime::block_on(service.set_auto_reconnect(saved.workspace.auto_reconnect));
        Ok(saved)
    }).await
}

#[tauri::command]
pub async fn save_task_parameters(
    app: tauri::AppHandle,
    revision: Option<String>,
    key: String,
    patch: Value,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "参数保存未完成", move |app| {
        store(app)?.save_task(revision.as_deref(), &key, patch)
    }).await
}

#[tauri::command]
pub async fn preview_gift_codes(
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<nvshen_core::free_rewards::ResultSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        gift_code_preview(&store(&app)?, revision.as_deref())
    })
    .await
    .map_err(|_| "禮包碼清单预览未完成".to_owned())?
}

fn gift_code_preview(
    store: &Store,
    revision: Option<&str>,
) -> Result<nvshen_core::free_rewards::ResultSummary, String> {
    let (snapshot, source) = store.task_admission(revision)?;
    let options = nvshen_core::giftcode_sources::Options::from_saved(
        snapshot
            .params
            .get("giftcode")
            .ok_or("缺少禮包碼已保存参数")?,
    )?;
    let source = source.ok_or("请先导入旧版设置或创建本机工作区，礼包码文件目录尚未确认")?;
    let plan = nvshen_core::giftcode_sources::load_plan(&source, &options)?;
    Ok(nvshen_core::giftcode_sources::preview(&plan))
}

fn gift_code_editor_owner(
    app: &AppHandle,
    revision: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let folder = crate::data_generation::folder(app)?;
    Store::new(folder.join("settings-v1.protected")).task_admission(revision)?;
    Ok(folder)
}

#[tauri::command]
pub async fn pick_gift_codes(
    window: tauri::Window,
    app: AppHandle,
    revision: Option<String>,
    codes: String,
) -> Result<Option<String>, String> {
    use crate::settings_backup;
    use nvshen_core::giftcode_sources::{merge_selected_text, CODE_TEXT_MAX_BYTES};
    use tauri_plugin_dialog::FilePath;

    settings_backup::main_window(&window)?;
    if codes.len() > CODE_TEXT_MAX_BYTES {
        return Err("礼包码清单超过64KB".into());
    }
    migration_transfer::admit_new_work(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin()?;
    let result = async {
        settings_backup::require_idle(&app).await?;
        let owner = app.clone();
        let before = revision.clone();
        let folder = tauri::async_runtime::spawn_blocking(move || {
            gift_code_editor_owner(&owner, before.as_deref())
        })
        .await
        .map_err(|_| "礼包码参数读取未完成")??;
        let ticket = desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker = app.clone();
        let selected = tauri::async_runtime::spawn_blocking(move || {
            Ok::<_, String>(settings_backup::main_file_dialog(&picker)?
                .set_title("选择礼包码文本文件")
                .add_filter("文本文件", &["txt"])
                .blocking_pick_file())
        })
        .await
        .map_err(|_| "系统文件选择未完成")??;
        let Some(selected) = selected else { return Ok(None) };
        let epoch = settings_backup::picker_ready(&app, ticket).await?;
        let host = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            desktop_lifecycle::transfer_picker_recheck(&host, ticket, epoch)?;
            let bytes = match selected {
                #[cfg(target_os = "android")]
                FilePath::Url(uri) => tauri_plugin_nvshen_keystore::documents::read_content(
                    uri.as_str(), CODE_TEXT_MAX_BYTES,
                ),
                #[cfg(not(target_os = "android"))]
                FilePath::Path(path) => migration_transfer::read_document(&path, CODE_TEXT_MAX_BYTES),
                _ => return Err("请选择系统文件窗口提供的文本文件".into()),
            }.map_err(|_| "未能读取所选文本文件，文件须小于或等于64KB")?;
            let draft = merge_selected_text(&bytes, &codes)?;
            host.state::<desktop_lifecycle::Controller>().while_picker_foreground(ticket, epoch, || {
                if gift_code_editor_owner(&host, revision.as_deref())? != folder {
                    return Err("设置来源已变化，未载入礼包码".into());
                }
                Ok(Some(draft))
            })
        })
        .await
        .map_err(|_| "礼包码文本读取未完成")?
    }.await;
    drop(permit);
    migration_transfer::release_picker(&app).await;
    #[cfg(target_os = "android")]
    if result.as_ref().is_ok_and(Option::is_some) {
        settings_backup::wait_picker_foreground(&app).await?;
    }
    result
}

#[tauri::command]
pub async fn save_gift_preset_codes(
    window: tauri::Window,
    app: AppHandle,
    revision: Option<String>,
    key: String,
    codes: String,
) -> Result<Snapshot, String> {
    crate::settings_backup::main_window(&window)?;
    crate::settings_backup::require_idle(&app).await?;
    write_settings(&app, true, "预设码表未能保存", move |app| {
        store(app)?.save_gift_preset_codes(revision.as_deref(), &key, &codes)
    })
    .await
}

#[tauri::command]
pub async fn care_profile(
    app: tauri::AppHandle,
    account_id: Option<String>,
) -> Result<CareProfile, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = store(&app)?.snapshot()?;
        let profile_key = identity(&app, account_id.as_deref())?;
        let value = if let Some(key) = &profile_key {
            nvshen_core::care::for_identity(&snapshot.care, key)?
        } else {
            snapshot.care
        };
        Ok(CareProfile {
            revision: snapshot.revision,
            profile_key,
            value,
        })
    })
    .await
    .map_err(|_| "单号设置读取未完成".to_owned())?
}

#[tauri::command]
pub async fn save_care_profile(
    app: tauri::AppHandle,
    revision: Option<String>,
    account_id: Option<String>,
    profile_key: Option<String>,
    value: Value,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "托管设置保存未完成", move |app| {
        let identity = identity(app, account_id.as_deref())?;
        verify_profile(identity.as_deref(), profile_key.as_deref())?;
        store(app)?.save_care(revision.as_deref(), identity.as_deref(), value)
    }).await
}

#[tauri::command]
pub async fn clear_care_profile(
    app: tauri::AppHandle,
    revision: Option<String>,
    account_id: String,
    profile_key: String,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "单号方案清除未完成", move |app| {
        let identity = identity(app, Some(&account_id))?.ok_or("单号方案身份无效")?;
        verify_profile(Some(&identity), Some(&profile_key))?;
        store(app)?.clear_profile(revision.as_deref(), &identity)
    }).await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn import_legacy_settings(
    window: tauri::Window,
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<Option<Snapshot>, String> {
    import_legacy_directory(window, app, revision, false).await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn import_legacy_presets(
    window: tauri::Window,
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<Option<Snapshot>, String> {
    import_legacy_directory(window, app, revision, true).await
}

#[cfg(desktop)]
async fn import_legacy_directory(
    window: tauri::Window,
    app: tauri::AppHandle,
    revision: Option<String>,
    presets_only: bool,
) -> Result<Option<Snapshot>, String> {
    use super::settings_backup;

    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin()?;
    let result = async {
        settings_backup::require_idle(&app).await?;
        let ticket = desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker = app.clone();
        let title = if presets_only { "选择旧版预设所在目录" } else { "选择旧版程序目录" };
        let folder = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
            Ok(settings_backup::main_file_dialog(&picker)?.set_title(title).blocking_pick_folder())
        }).await.map_err(|_| "系统目录选择未完成")??;
        let Some(folder) = folder else {
            return Ok(None);
        };
        let path = folder.into_path().map_err(|_| "请选择本地目录")?;
        let epoch = settings_backup::picker_ready(&app, ticket).await?;
        settings_backup::require_idle(&app).await?;
        let owner = app.clone();
        let snapshot = tauri::async_runtime::spawn_blocking(move || {
            owner.state::<desktop_lifecycle::Controller>().while_picker_foreground(ticket, epoch, || {
                let settings = store(&owner)?;
                if presets_only {
                    return settings.import_legacy_presets(revision.as_deref(), &path);
                }
                let saved = settings.import_folder_preserving_records(revision.as_deref(), &path)?;
                let service = owner.state::<std::sync::Arc<LoginService>>();
                tauri::async_runtime::block_on(service.set_auto_reconnect(saved.workspace.auto_reconnect));
                Ok::<_, String>(saved)
            })
        }).await.map_err(|_| "设置导入未完成")??;
        if !presets_only {
            let next = app.clone();
            let _ = app.run_on_main_thread(move || desktop_lifecycle::reload(&next));
        }
        Ok(Some(snapshot))
    }.await;
    drop(permit);
    migration_transfer::release_picker(&app).await;
    result
}

// Android's picker returns content URIs and has no desktop folder API.
// Never reinterpret a URI as a local source directory or downgrade DPAPI.
#[cfg(mobile)]
#[tauri::command]
pub async fn import_legacy_settings(
    app:tauri::AppHandle,
    revision:Option<String>,
)->Result<Option<Snapshot>,String>{let _=(app,revision);Err("移动版请在设置的跨设备迁移中导入加密包，保留原设置、角色绑定和交易记录".into())}

#[cfg(mobile)]
#[tauri::command]
pub async fn import_legacy_presets(revision: Option<String>) -> Result<Option<Snapshot>, String> {
    let _ = revision;
    Err("移动版请从设置的跨设备迁移导入加密包".into())
}

#[tauri::command]
pub async fn apply_task_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
    key: String,
    parameters_only: Option<bool>,
) -> Result<Snapshot, String> {
    write_settings(&app, true, "预设保存未完成", move |app| {
        let store = store(app)?;
        if parameters_only == Some(true) {
            store.apply_preset_parameters(revision.as_deref(), &key)
        } else {
            store.apply_preset(revision.as_deref(), &key)
        }
    }).await
}

pub(super) async fn require_current_preset_run(
    app: &AppHandle, revision: Option<&str>, key: &str, keys: &[String],
) -> Result<(), String> {
    let plan = nvshen_core::ordered_preset_plan(keys)?;
    if !plan.runnable {
        return Err(plan.reason.into());
    }
    let (app, revision, key, keys) = (app.clone(), revision.map(str::to_owned), key.to_owned(), keys.to_vec());
    tauri::async_runtime::spawn_blocking(move || {
        store(&app)?.snapshot()?.require_preset_run(revision.as_deref(), &key, &keys)
    }).await.map_err(|_| "预设清单读取未完成".to_owned())?
}

pub(super) async fn admit_idle_settings_change(app: &tauri::AppHandle) -> Result<(), String> {
    super::migration_transfer::admit_new_work(app)?;
    let login = app.state::<std::sync::Arc<LoginService>>();
    let batch = app.state::<nvshen_core::batch::Controller>();
    let current = batch.snapshot().await;
    if login.snapshot().await.phase != "idle" || current.active || current.stopping
        || current.holds_sessions || batch.care_unavailable_view(String::new())?.owner.is_some()
    {
        return Err("任务或连接正在处理，请在收尾后再修改设置".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn revert_daily_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<Snapshot, String> {
    write_settings(&app, true, "撤销日常方案未完成", move |app| {
        store(app)?.revert_preset(revision.as_deref())
    }).await
}

#[tauri::command]
pub async fn save_task_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
    name: String,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "预设保存未完成", move |app| {
        store(app)?.save_preset(revision.as_deref(), name)
    }).await
}

#[tauri::command]
pub async fn save_parameter_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
    name: String,
    task: String,
    patch: Value,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "参数预设保存未完成", move |app| {
        store(app)?.save_parameter_preset(revision.as_deref(), &name, &task, patch)
    }).await
}

#[tauri::command]
pub async fn save_bulk_parameter_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
    name: String,
    keys: Vec<String>,
) -> Result<ParameterPresetScope, String> {
    write_settings(&app, true, "批量预设保存未完成", move |app| {
        store(app)?.save_parameter_preset_scope(revision.as_deref(), &name, &keys)
    }).await
}

#[tauri::command]
pub async fn apply_bulk_parameter_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
    key: String,
    keys: Vec<String>,
) -> Result<ParameterPresetScope, String> {
    write_settings(&app, true, "批量预设套用未完成", move |app| {
        store(app)?.apply_parameter_preset_scope(revision.as_deref(), &key, &keys)
    }).await
}

#[tauri::command]
pub async fn reset_task_parameter_defaults(
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<ParameterPresetScope, String> {
    write_settings(&app, true, "恢复默认任务参数未完成", move |app| {
        store(app)?.reset_task_parameter_defaults(revision.as_deref())
    }).await
}

#[tauri::command]
pub async fn delete_task_preset(
    app: tauri::AppHandle,
    revision: Option<String>,
    key: String,
) -> Result<Snapshot, String> {
    write_settings(&app, false, "预设删除未完成", move |app| {
        store(app)?.delete_preset(revision.as_deref(), &key)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn last_login_name_preference_only_commits_on_the_captured_current_scope() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings-v1.protected");
        let store = Store::new(path.clone());
        let gate = migration_transfer::Gate::default();
        let host = desktop_lifecycle::Controller::default();
        let epoch = host.foreground_epoch().unwrap();
        let target = |epoch| LoginNameTarget { store: store.clone(), revision: None, epoch };
        let picker = gate.begin().unwrap();
        assert!(target(epoch).commit(&gate, &host, "fixture", || true).is_err());
        drop(picker);
        assert!(target(epoch.wrapping_add(1)).commit(&gate, &host, "fixture", || true).is_err());
        assert!(target(epoch).commit(&gate, &host, "fixture", || false).unwrap().is_none());
        assert!(!path.exists());
        let saved = target(epoch).commit(&gate, &host, "fixture", || true).unwrap().unwrap();
        assert!(saved.previous_revision.is_none());
        assert_eq!(saved.settings.last_login_name.as_deref(), Some("fixture"));
        assert!(target(epoch).commit(&gate, &host, "stale", || true).is_err());
        assert_eq!(Store::new(path).snapshot().unwrap().revision, saved.settings.revision);
    }

    #[cfg(windows)]
    #[test]
    fn settings_commit_rejects_migration_and_stale_foreground_without_writing() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings-v1.protected");
        let store = Store::new(path.clone());
        let gate = migration_transfer::Gate::default();
        let host = desktop_lifecycle::Controller::default();
        let epoch = host.foreground_epoch().unwrap();
        let save = || {
            assert!(gate.active() && !gate.busy());
            assert!(gate.begin().is_err());
            store.save_activity_discovery_enabled(None, false)
        };
        let picker = gate.begin().unwrap();
        assert!(commit_settings(&gate, &host, epoch, save).is_err());
        drop(picker);
        assert!(commit_settings(&gate, &host, epoch.wrapping_add(1), save).is_err());
        assert!(!path.exists());
        let saved = commit_settings(&gate, &host, epoch, save).unwrap();
        assert!(!saved.activity_discovery_enabled);
        let bytes = std::fs::read(&path).unwrap();
        gate.restore_pause(None);
        assert!(commit_settings(&gate, &host, epoch, || {
            store.save_activity_discovery_enabled(saved.revision.as_deref(), true)
        }).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(Store::new(path).snapshot().unwrap().revision, saved.revision);
    }

    #[cfg(windows)]
    #[test]
    fn confirmed_selection_commits_only_the_checked_list_before_start() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings-v1.protected");
        let store = Store::new(path.clone());
        let first = store.save_workspace(
            None, Workspace { dense: false, auto_reconnect: false, full_approval: false }, vec!["sign".into()],
        ).unwrap();
        let original = store.save_activity_discovery_enabled(first.revision.as_deref(), false).unwrap();
        let revision = original.revision.as_deref();
        let keys = vec!["mail".into(), "sign".into()];
        let gate = migration_transfer::Gate::default();
        let host = desktop_lifecycle::Controller::default();
        let epoch = host.foreground_epoch().unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(commit_settings(&gate, &host, epoch, || {
            store.remember_task_selection(revision, &keys, || Err("角色已变化".into()))
        }).is_err());
        assert!(store.remember_task_selection(first.revision.as_deref(), &keys, || Ok(())).is_err());
        assert!(store.remember_task_selection(revision, &["sign".into(), "sign".into()], || Ok(())).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);

        let saved = commit_settings(&gate, &host, epoch, || {
            store.remember_task_selection(revision, &keys, || Ok(()))
        }).unwrap();
        let reopened = Store::new(path.clone()).snapshot().unwrap();
        assert_eq!(reopened.selected, keys);
        assert_eq!(reopened.revision, saved.revision);
        assert_eq!(reopened.workspace, original.workspace);
        assert_eq!(reopened.params, original.params);
        assert_eq!(reopened.care, original.care);
        assert!(!reopened.activity_discovery_enabled);
        let after = std::fs::read(&path).unwrap();
        store.remember_task_selection(saved.revision.as_deref(), &keys, || Ok(())).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), after);
    }

    #[cfg(windows)]
    #[test]
    fn optional_update_preference_cannot_write_during_migration_or_with_a_stale_foreground() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings-v1.protected");
        let store = Store::new(path.clone());
        let gate = migration_transfer::Gate::default();
        let host = desktop_lifecycle::Controller::default();
        let epoch = host.foreground_epoch().unwrap();
        let original = store.update_download_preference().unwrap();
        let save = || {
            store.save_update_download_preference(
                original.revision.as_deref(),
                !original.optional_auto_download,
            )
        };
        let picker = gate.begin().unwrap();
        assert!(commit_settings(&gate, &host, epoch, save).is_err());
        drop(picker);
        assert!(commit_settings(&gate, &host, epoch.wrapping_add(1), save).is_err());
        assert!(!path.exists());

        let committed = commit_settings(&gate, &host, epoch, save).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        gate.restore_pause(None);
        assert!(commit_settings(&gate, &host, epoch, || {
            store.save_update_download_preference(committed.revision.as_deref(), original.optional_auto_download)
        }).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let reopened = Store::new(path).update_download_preference().unwrap();
        assert_eq!(reopened.revision, committed.revision);
        assert_ne!(original.optional_auto_download, reopened.optional_auto_download);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "compares native preset operations to original Python operations on temporary settings"]
    fn preset121_matches_original_merge_and_delete() {
        let path = std::env::var_os("NVSHEN_PRESET121_COMPARISON").unwrap();
        let reference: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        std::fs::create_dir(&source).unwrap();
        let original = serde_json::to_vec(&reference["before"]).unwrap();
        let source_file = source.join("task_param_presets.json");
        std::fs::write(&source_file, &original).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let imported = store.import_folder(None, &source).unwrap();
        let mut revision = imported.revision.clone();
        for step in reference["steps"].as_array().unwrap() {
            let name = step["name"].as_str().unwrap();
            let key = format!("parameters:{name}");
            let next = if let Some(task) = step["task"].as_str() {
                store.save_parameter_preset(revision.as_deref(), name, task, step["patch"].clone())
            } else {
                store.delete_preset(revision.as_deref(), &key)
            }.unwrap();
            let actual: serde_json::Map<String,Value> = next.presets.iter()
                .filter_map(|(key, preset)| key.strip_prefix("parameters:").map(|name| {
                    (name.to_owned(), serde_json::to_value(&preset.params).unwrap())
                })).collect();
            assert_eq!(Value::Object(actual), step["expected"]);
            assert_eq!(next.selected, imported.selected);
            assert_eq!(next.params, imported.params);
            assert_eq!(next.workspace.auto_reconnect, imported.workspace.auto_reconnect);
            assert_eq!(next.care, imported.care);
            revision = next.revision;
        }
        assert_eq!(std::fs::read(source_file).unwrap(), original);
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn shop119_original_preferences_and_draft_codec(){
        use std::{fs,path::PathBuf,env};
        let root=PathBuf::from(env::var_os("NVSHEN_SHOP_ROOT").unwrap());
        let path=PathBuf::from(env::var_os("NVSHEN_SHOP_COMPARISON").unwrap());
        assert!(fs::metadata(&path).unwrap().len()<100_000);
        let reference:Value=serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let folder=nvshen_core::migration::generation::folder(&root).unwrap();
        let store=Store::new(folder.join("settings-v1.protected"));
        let revision=env::var("NVSHEN_SHOP_REV").unwrap();
        let (settings,_)=store.task_admission(Some(&revision)).unwrap();
        let mut fields=0;
        for task in ["blackshop","exchange"] {
            for (key,v) in reference[task].as_object().unwrap(){
                assert!(settings.params[task].get(key)==Some(v),"original {task} field {key} changed");
                fields+=1;
            }
        }
        assert!(fields>=12);
        let cases=reference["cases"].as_array().unwrap();assert!(cases.len()>=6);
        for case in cases {
            let query=serde_json::from_value(case["query"].clone()).unwrap();
            let draft=tauri::async_runtime::block_on(shop_plan_edit(query)).unwrap();
            let rows:Vec<_>=draft.rows.iter().map(|r|serde_json::json!([r.kind,r.owner,r.id,r.amount])).collect();
            assert!(draft.text==case["text"].as_str().unwrap() && serde_json::json!(rows)==case["rows"],"draft differs from legacy parser");
        }
        assert_eq!(store.snapshot().unwrap().revision.as_deref(),Some(revision.as_str()));
        println!("SHOP119 originalPreferenceFields={fields} comparedDraftOperations={}",cases.len());
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn dispatch117_original_catalog_and_settings(){
        use std::{env,fs,path::PathBuf};
        let reference=PathBuf::from(env::var_os("NVSHEN_DISPATCH_REFERENCE").expect("original GUI comparison"));
        assert!(fs::metadata(&reference).unwrap().len()<500_000);
        let original:Value=serde_json::from_slice(&fs::read(reference).unwrap()).unwrap();
        let catalog=tauri::async_runtime::block_on(dispatch_order_catalog()).unwrap();
        assert_eq!(catalog.len(),86);
        assert!(serde_json::to_value(&catalog).unwrap()==original["catalog"],"catalog differs from original GUI data");
        let root=PathBuf::from(env::var_os("NVSHEN_DISPATCH_ROOT").expect("device root"));
        let rev=env::var("NVSHEN_DISPATCH_REV").unwrap();
        let active=nvshen_core::migration::generation::folder(&root).unwrap();
        let source=Store::new(active.join("settings-v1.protected"));
        let fields=source.dispatch_editor_fields(Some(&rev)).unwrap();
        let expected=original["params"].as_object().unwrap();assert!(expected.len()>=10);
        for (key,value) in expected {assert!(fields.get(key)==Some(value),"original dispatch preference differs: {key}");}
        let possible=fields.as_object().unwrap();
        assert!(!possible.contains_key("account")&&!possible.contains_key("legacySource"));

        let scratch=tempfile::tempdir().unwrap();let path=scratch.path().join("settings-v1.protected");
        let prefs=Store::new(path.clone());
        let selected=catalog[0].id.to_string();
        let change=serde_json::json!({"pick_mode":"white","want_ids":selected,"auto_refresh":true,"stop_on_coin":true,"refresh_first":false});
        let updated=prefs.save_task(None,"dispatch",change.clone()).unwrap();
        let reopened=Store::new(path).dispatch_editor_fields(updated.revision.as_deref()).unwrap();
        for(k,v)in change.as_object().unwrap(){assert_eq!(reopened.get(k),Some(v));}
        assert!(source.dispatch_editor_fields(Some(&rev)).unwrap()==fields);
        assert!(!scratch.path().join("accounts-v1.json").exists()&&!scratch.path().join("diamond_spending.sqlite3").exists());
        println!("DISPATCH117 originalOrders={} originalSettings={} isolatedSavedFields={}",catalog.len(),expected.len(),change.as_object().unwrap().len());
    }

    #[test]
    fn caretaker_save_requires_the_exact_loaded_role_scope() {
        assert!(verify_profile(None, None).is_ok());
        assert!(verify_profile(Some("role-a"), Some("role-a")).is_ok());
        assert!(verify_profile(Some("role-b"), Some("role-a")).is_err());
        assert!(verify_profile(Some("role-a"), None).is_err());
        assert!(verify_profile(None, Some("role-a")).is_err());
    }

    #[test]
    fn local_workspace_reopens_validates_gift_preview_and_transfers_accounts_and_pending_diamonds() {
        use nvshen_core::{accounts, diamond_ledger, login::Channel, migration, settings::TaskSource, spending};
        use std::fs;

        const NOW: i64 = 1_794_796_200;
        const PASSPHRASE: &str = "offline-workspace-roundtrip";
        let from = tempfile::tempdir().unwrap();
        let root = from.path().canonicalize().unwrap();
        let settings_file = root.join("settings-v1.protected");
        let accounts_file = root.join("accounts-v1.json");
        let store = Store::new(settings_file.clone());
        assert_eq!(store.snapshot().unwrap().task_source, None);
        assert!(!root.join("legacy").exists());

        let mut account = accounts::NewAccount::temporary("offline-local-workspace".into(), "fixture-only".into(), Channel::Gjx);
        account.binding = Some(accounts::Binding { rid: 42, server_id: "ns_42".into(), name: "Fixture".into() });
        let saved_account = accounts::Store::new(accounts_file.clone()).add(None, account).unwrap();
        let account_bytes = fs::read(&accounts_file).unwrap();
        let workspace = store.save_workspace(None, Workspace { dense: false, auto_reconnect: false, full_approval: false }, vec!["sign".into()]).unwrap();
        let mut care = workspace.care;
        care["gem"]["target_name"] = serde_json::json!("Before local setup");
        let before = store.save_care(workspace.revision.as_deref(), None, care).unwrap();
        assert!(store.create_local_workspace(None).is_err());
        assert!(!root.join("legacy").exists());
        let created = store.create_local_workspace(before.revision.as_deref()).unwrap();
        assert_eq!(created.task_source, Some(TaskSource::Local));
        assert_eq!(created.workspace, before.workspace);
        assert_eq!(created.selected, before.selected);
        let mut expected = before.params.clone();
        // A new workspace has no explicit purchase authorization.
        for task in ["blackshop", "helper", "mallbuy", "mallbuy_daily"] {
            expected.get_mut(task).unwrap()["dry_run"] = serde_json::json!(true);
        }
        assert_eq!(created.params, expected);
        assert_eq!(created.care, before.care);
        assert_eq!(fs::read(&accounts_file).unwrap(), account_bytes);
        let reopened = Store::new(settings_file.clone());
        let current = reopened.snapshot().unwrap();
        assert_eq!(current.revision, created.revision);
        assert_eq!(current.task_source, Some(TaskSource::Local));
        let source = reopened.legacy_source().unwrap().unwrap();
        assert_eq!(source, root.join("legacy"));
        assert!(!source.join("task_params.json").exists());
        let journal = source.join("diamond_spending.sqlite3");
        let codes = nvshen_core::giftcode_sources::merge_selected_text(
            b"PORTABLE_FIRST\nPORTABLE_SECOND\n", "PORTABLE_INLINE",
        ).unwrap();
        let current = reopened.save_task(current.revision.as_deref(), "giftcode",
            serde_json::json!({"codes":codes,"codes_file":"","dry_run":true}),
        ).unwrap();
        let preview = gift_code_preview(&reopened, current.revision.as_deref()).unwrap();
        assert_eq!(preview.evidence[0]["loginRequested"], false);
        assert_eq!(preview.evidence[0]["gameplayWrites"], 0);
        assert!(!journal.exists());
        assert!(reopened.create_local_workspace(current.revision.as_deref()).is_err());

        let spend = spending::Gate::new(&journal, "offline-local-workspace", "gjx", 42, "ns_42", spending::Policy::default()).unwrap();
        let mut pending = spend.begin("dispatch", 40, 5000, NOW, spending::Options::default()).unwrap();
        pending.mark_sent(NOW).unwrap();
        drop(pending);
        let ledger_bytes = fs::read(&journal).unwrap();
        let donor_settings = fs::read(&settings_file).unwrap();
        let unrelated = tempfile::tempdir().unwrap();
        fs::write(unrelated.path().join("task_params.json"), b"{}").unwrap();
        assert!(reopened.import_folder(current.revision.as_deref(), unrelated.path()).is_err());
        let mut package = Vec::new();
        migration::export(&root, PASSPHRASE, |bytes| { package.extend_from_slice(bytes); Ok(()) }).unwrap();
        assert!(migration::generation::source_hold(&root).unwrap());
        let to = tempfile::tempdir().unwrap();
        let receiver = to.path().canonicalize().unwrap();
        migration::import(&receiver, &package, PASSPHRASE).unwrap();
        let received = migration::generation::folder(&receiver).unwrap().canonicalize().unwrap();
        let received_settings = Store::new(received.join("settings-v1.protected"));
        let received_view = received_settings.snapshot().unwrap();
        assert_eq!(received_view.task_source, Some(TaskSource::Local));
        assert_eq!(received_view.workspace, before.workspace);
        assert_eq!(received_view.selected, before.selected);
        assert_eq!(received_view.care, before.care);
        assert_eq!(received_view.params, current.params);
        let received_preview = gift_code_preview(&received_settings, received_view.revision.as_deref()).unwrap();
        assert_eq!(received_preview.evidence[0]["codes"], preview.evidence[0]["codes"]);
        let relocated = received_settings.legacy_source().unwrap().unwrap();
        assert_eq!(relocated, received.join("legacy"));
        let accounts = accounts::Store::new(received.join("accounts-v1.json")).snapshot().unwrap();
        assert_eq!(accounts.accounts[0].id, saved_account.accounts[0].id);
        assert_eq!(accounts.accounts[0].primary_role.as_ref().unwrap().rid, 42);
        let received_journal = relocated.join("diamond_spending.sqlite3");
        assert_eq!(fs::read(&received_journal).unwrap(), ledger_bytes);
        assert_eq!(diamond_ledger::read(&received_journal, &accounts.accounts, NOW).unwrap().rows[0].totals.pending, 40);
        assert_eq!(fs::read(&journal).unwrap(), ledger_bytes);
        assert_eq!(fs::read(&settings_file).unwrap(), donor_settings);
        assert_eq!(fs::read(&accounts_file).unwrap(), account_bytes);
    }

    #[test]
    fn local_workspace_refuses_existing_unbound_data_and_later_directory_replacement() {
        use std::fs;
        let existing = tempfile::tempdir().unwrap();
        let store = Store::new(existing.path().join("settings-v1.protected"));
        let unrelated = existing.path().join("diamond_spending.sqlite3");
        fs::write(&unrelated, b"keep original ledger").unwrap();
        assert!(store.create_local_workspace(None).is_err());
        assert_eq!(fs::read(unrelated).unwrap(), b"keep original ledger");
        assert!(!existing.path().join("legacy").exists());

        let fresh = tempfile::tempdir().unwrap();
        let store = Store::new(fresh.path().join("settings-v1.protected"));
        let snapshot = store.create_local_workspace(None).unwrap();
        let original = store.legacy_source().unwrap().unwrap();
        let displaced = fresh.path().join("original-source");
        fs::rename(&original, &displaced).unwrap();
        fs::create_dir(&original).unwrap();
        fs::write(original.join("unattended.lock"), []).unwrap();
        assert!(store.snapshot().is_err());
        assert!(store.task_admission(snapshot.revision.as_deref()).is_err());
        assert!(store.create_local_workspace(snapshot.revision.as_deref()).is_err());
        assert!(displaced.join("unattended.lock").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn gift_preset_codes_keep_legacy_plan_and_follow_encrypted_transfer() {
        use nvshen_core::migration;
        use serde_json::json;
        use std::fs;

        const PASSWORD: &str = "offline-gift-preset";
        let donor = tempfile::tempdir().unwrap();
        let root = donor.path().canonicalize().unwrap();
        let source = tempfile::tempdir().unwrap();
        let original_daily = json!({"daily-gifts":{
            "name":"Gift day", "tasks":["giftcode","sign","giftcode"],
            "params":{"giftcode":{"codes":"EXTRA; SAME","codes_file":"custom/gifts.txt","dry_run":false},
                      "sign":{"dry_run":true}}
        }});
        let original_parameter = json!({"Gift parameters":{
            "giftcode":{"codes_file":"another.txt","dry_run":true},"bag":{"pages":3}
        }});
        let daily_file = source.path().join("daily_presets.json");
        let parameter_file = source.path().join("task_param_presets.json");
        let daily_bytes = serde_json::to_vec(&original_daily).unwrap();
        let parameter_bytes = serde_json::to_vec(&original_parameter).unwrap();
        fs::write(&daily_file, &daily_bytes).unwrap();
        fs::write(&parameter_file, &parameter_bytes).unwrap();
        fs::write(source.path().join("unattended.lock"), b"").unwrap();
        let path = root.join("settings-v1.protected");
        let store = Store::new(path.clone());
        let old = store.import_folder_preserving_records(None, source.path()).unwrap();
        let blocked = migration::export(&root, PASSWORD, |_| panic!("unportable preset was exported")).unwrap_err();
        assert!(blocked.contains("daily-gifts"), "{blocked}");
        let original = fs::read(&path).unwrap();
        let revision = old.revision.as_deref();
        assert!(store.save_gift_preset_codes(None, "daily-gifts", "VALID").is_err());
        assert!(store.save_gift_preset_codes(revision, "daily-gifts", "bad!").is_err());
        assert!(store.save_gift_preset_codes(revision, "missing", "VALID").is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        let daily = store.save_gift_preset_codes(revision, "daily-gifts", "FIRST\nsame\n").unwrap();
        let daily_preset = &daily.presets["daily-gifts"];
        assert_eq!(daily_preset.tasks, old.presets["daily-gifts"].tasks);
        assert_eq!(daily_preset.params["sign"], old.presets["daily-gifts"].params["sign"]);
        assert_eq!(daily_preset.params["giftcode"], json!({"codes":"FIRST\nSAME\nEXTRA","codes_file":"","dry_run":false,"read_directory_codes":true}));
        let key = "parameters:Gift parameters";
        assert_eq!(daily.presets[key].params, old.presets[key].params);
        let saved = store.save_gift_preset_codes(daily.revision.as_deref(), key, "PARAM_ONLY").unwrap();
        assert_eq!(saved.params, old.params);
        assert_eq!(saved.selected, old.selected);
        assert_eq!(saved.presets[key].params["bag"], old.presets[key].params["bag"]);
        assert_eq!(saved.presets[key].params["giftcode"], json!({"codes":"PARAM_ONLY","codes_file":"","dry_run":true,"read_directory_codes":true}));
        assert!(store.save_gift_preset_codes(saved.revision.as_deref(), key, "UNRELATED").is_err());
        let reread = store.import_folder_preserving_records(saved.revision.as_deref(), source.path()).unwrap();
        assert_eq!(reread.presets.len(), saved.presets.len());
        for key in ["daily-gifts", key] {
            assert_eq!(reread.presets[key].tasks, saved.presets[key].tasks);
            assert_eq!(reread.presets[key].params, saved.presets[key].params);
        }
        let mut package = Vec::new();
        migration::export(&root, PASSWORD, |bytes| { package.extend_from_slice(bytes); Ok(()) }).unwrap();
        let receiver = tempfile::tempdir().unwrap();
        migration::import(receiver.path(), &package, PASSWORD).unwrap();
        let data = migration::generation::folder(receiver.path()).unwrap();
        let received = Store::new(data.join("settings-v1.protected")).snapshot().unwrap();
        for key in ["daily-gifts", key] {
            assert_eq!(received.presets[key].tasks, saved.presets[key].tasks);
            assert_eq!(received.presets[key].params, saved.presets[key].params);
        }
        assert_eq!(received.params, old.params);
        assert_eq!(fs::read(daily_file).unwrap(), daily_bytes);
        assert_eq!(fs::read(parameter_file).unwrap(), parameter_bytes);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_transfer_after_partial_source_switch_keeps_earlier_settings() {
        use nvshen_core::{migration, settings::TaskSource};
        use std::fs;

        const PASSWORD: &str = "offline-partial-source";
        let donor = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let original_gui = br#"{"checked":["sign","bag"],"account":"offline-previous","concurrency":4,"formation_no":7}"#;
        let original_presets = br#"{"Bag preset":{"bag":{"min_num":3}}}"#;
        let second_params = br#"{"bag":{"pages":2}}"#;
        fs::write(first.path().join("gui_state.json"), original_gui).unwrap();
        fs::write(first.path().join("task_param_presets.json"), original_presets).unwrap();
        fs::write(first.path().join("unattended.lock"), b"").unwrap();
        fs::write(second.path().join("task_params.json"), second_params).unwrap();
        fs::write(second.path().join("unattended.lock"), b"").unwrap();
        let settings = donor.path().join("settings-v1.protected");
        let store = Store::new(settings.clone());
        let old = store.import_folder(None, first.path()).unwrap();
        let current = store.import_folder(old.revision.as_deref(), second.path()).unwrap();
        assert_eq!(current.params["bag"]["pages"], 2);
        assert_eq!(current.selected, old.selected);
        assert_eq!(current.batch_concurrency, 4);
        assert_eq!(current.last_login_name.as_deref(), Some("offline-previous"));
        assert_eq!(current.presets["parameters:Bag preset"].params["bag"]["min_num"], 3);

        fs::write(second.path().join("task_params.json"), br#"{ "bag":{"pages":2}}"#).unwrap();
        assert!(migration::export(donor.path(), PASSWORD, |_| panic!("changed source was exported")).is_err());
        assert!(!migration::generation::source_hold(donor.path()).unwrap());
        fs::write(second.path().join("task_params.json"), second_params).unwrap();
        // Restore the original import proof after the deliberate file change.
        let current = store.import_folder(current.revision.as_deref(), second.path()).unwrap();
        let settings_before_export = fs::read(&settings).unwrap();
        let mut package = Vec::new();
        migration::export(donor.path(), PASSWORD, |bytes| { package.extend_from_slice(bytes); Ok(()) }).unwrap();
        let receiver = tempfile::tempdir().unwrap();
        migration::import(receiver.path(), &package, PASSWORD).unwrap();
        let data = migration::generation::folder(receiver.path()).unwrap();
        let restored = Store::new(data.join("settings-v1.protected"));
        let view = restored.snapshot().unwrap();
        assert_eq!(view.task_source, Some(TaskSource::Legacy));
        assert_eq!(view.params, current.params);
        assert_eq!(view.selected, current.selected);
        assert_eq!(view.batch_concurrency, current.batch_concurrency);
        assert_eq!(view.last_login_name, current.last_login_name);
        assert_eq!(view.presets["parameters:Bag preset"].params, current.presets["parameters:Bag preset"].params);
        let source = restored.legacy_source().unwrap().unwrap();
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), second_params);
        assert!(!source.join("gui_state.json").exists());
        assert!(!source.join("task_param_presets.json").exists());
        assert_eq!(fs::read(settings).unwrap(), settings_before_export);
        assert_eq!(fs::read(first.path().join("gui_state.json")).unwrap(), original_gui);
        assert_eq!(fs::read(first.path().join("task_param_presets.json")).unwrap(), original_presets);
    }

    #[test]
    fn gift_preview_requires_current_saved_revision_and_an_imported_source() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("settings.protected"));
        assert!(gift_code_preview(&store, None)
            .unwrap_err()
            .contains("请先导入旧版设置"));
        let initial = store.snapshot().unwrap();
        let saved = store
            .save_task(
                initial.revision.as_deref(),
                "giftcode",
                serde_json::json!({"codes":"FIXTURE_INLINE","codes_file":"","dry_run":false}),
            )
            .unwrap();
        assert!(gift_code_preview(&store, None)
            .unwrap_err()
            .contains("任务参数已变化"));
        assert!(gift_code_preview(&store, saved.revision.as_deref())
            .unwrap_err()
            .contains("请先导入旧版设置"));
    }

    #[test]
    fn gift_preview_loads_saved_sources_without_mutating_settings_or_runtime() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let settings_path = destination.path().join("settings.protected");
        let store = Store::new(settings_path.clone());
        let source_params =
            br#"{"giftcode":{"codes":"FIXTURE_INLINE","codes_file":"","dry_run":false}}"#;
        let source_codes = b"fixture_file\n";
        std::fs::write(source.path().join("task_params.json"), source_params).unwrap();
        std::fs::write(source.path().join("giftcodes.txt"), source_codes).unwrap();
        let saved = store.import_folder(None, source.path()).unwrap();
        let before = std::fs::read(&settings_path).unwrap();
        let destination_entries = || {
            let mut entries: Vec<_> = std::fs::read_dir(destination.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            entries.sort();
            entries
        };
        let before_entries = destination_entries();
        for _ in 0..2 {
            let result = gift_code_preview(&store, saved.revision.as_deref()).unwrap();
            assert_eq!(result.kind, nvshen_core::free_rewards::Kind::Skipped);
            assert_eq!(result.done, 0);
            let row = &result.evidence[0];
            let codes = row["codes"].as_array().unwrap();
            assert!(codes.contains(&serde_json::json!("FIXTURE_FILE")));
            assert_eq!(codes.last().unwrap(), "FIXTURE_INLINE");
            assert_eq!(row["loginRequested"], false);
            assert_eq!(row["gameplayWrites"], 0);
        }
        assert_eq!(std::fs::read(&settings_path).unwrap(), before);
        assert_eq!(
            std::fs::read(source.path().join("task_params.json")).unwrap(),
            source_params
        );
        assert_eq!(
            std::fs::read(source.path().join("giftcodes.txt")).unwrap(),
            source_codes
        );
        assert_eq!(std::fs::read_dir(source.path()).unwrap().count(), 2);
        assert_eq!(destination_entries(), before_entries);
    }
}
