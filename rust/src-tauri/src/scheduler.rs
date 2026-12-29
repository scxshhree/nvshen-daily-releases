//! Native-only arbitrary scheduler roots and IPC. WebView chooses saved IDs,
//! never filesystem paths, transport commands, clocks or account credentials.
use nvshen_core::login::service::LoginService;
use nvshen_core::scheduler::{Controller, Edit, ProfileSnapshot, Snapshot};
use std::sync::Arc;
use tauri::Manager;
pub fn initialize(app: &tauri::AppHandle) -> Result<(), String> {
    let root = super::data_generation::root(app)?;
    let leases = if cfg!(target_os = "android") {
        root.join("session-leases-v1")
    } else {
        nvshen_core::login::lease::default_root()
    };
    let controller = app.state::<Controller>();
    controller.initialize(root, leases)?;
    controller.bind_foreground_service(app.state::<Arc<LoginService>>().inner().clone())?;
    let owner = app.clone();
    controller.set_host_admission(Arc::new(move || {
        super::migration_transfer::admit_new_work(&owner)
    }))?;
    if super::migration_transfer::active(app)
        || super::desktop_lifecycle::allow_new_work(app).is_err()
    {
        controller.begin_power_pause();
    }
    let native = controller.inner().clone();
    tauri::async_runtime::spawn(async move {
        let importer = native.clone();
        match tauri::async_runtime::spawn_blocking(move || importer.import_if_present()).await {
            Ok(Err(error)) => native.report_error(error),
            Err(_) => native.report_error("原定时文件检查未完成，未改写为空计划".into()),
            _ => {}
        }
        native.start_timer();
    });
    Ok(())
}
#[tauri::command]
pub async fn scheduler_snapshot(
    controller: tauri::State<'_, Controller>,
) -> Result<Snapshot, String> {
    controller.snapshot().await
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Save {
    revision: Option<String>,
    profile: Edit,
    #[serde(default)]
    use_current_accounts: bool,
}
#[tauri::command]
pub async fn scheduler_save(app: tauri::AppHandle, input: Save) -> Result<ProfileSnapshot, String> {
    super::migration_transfer::admit_new_work(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        let owner = app.state::<Controller>();
        if input.use_current_accounts {
            owner.save_following_current(input.revision.as_deref(), input.profile)
        } else {
            owner.save(input.revision.as_deref(), input.profile)
        }
    })
    .await
    .map_err(|_| "定时计划保存未完成")?
}
#[tauri::command]
pub async fn scheduler_remove(
    app: tauri::AppHandle,
    revision: Option<String>,
    id: String,
) -> Result<ProfileSnapshot, String> {
    super::migration_transfer::admit_new_work(&app)?;
    app.state::<Controller>()
        .remove(revision.as_deref(), &id)
        .await
}
#[tauri::command]
pub async fn scheduler_enable(
    app: tauri::AppHandle,
    revision: Option<String>,
    id: String,
    enabled: bool,
) -> Result<ProfileSnapshot, String> {
    super::migration_transfer::admit_new_work(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        app.state::<Controller>()
            .set_enabled(revision.as_deref(), &id, enabled)
    })
    .await
    .map_err(|_| "定时开关保存未完成")?
}
#[tauri::command]
pub async fn scheduler_import_legacy(
    app: tauri::AppHandle,
    revision: Option<String>,
) -> Result<ProfileSnapshot, String> {
    super::migration_transfer::admit_new_work(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        app.state::<Controller>().import_legacy(revision.as_deref())
    })
    .await
    .map_err(|_| "原定时计划导入未完成")?
}
#[tauri::command]
pub fn scheduler_bind_current(app: tauri::AppHandle, ids: Vec<String>) -> Result<(), String> {
    super::migration_transfer::admit_new_work(&app)?;
    app.state::<Controller>().bind_current(ids)
}
#[tauri::command]
pub async fn scheduler_run_once(
    app: tauri::AppHandle,
    id: String,
    revision: String,
    targets: Vec<nvshen_core::scheduler::Target>,
) -> Result<(), String> {
    super::migration_transfer::admit_new_work(&app)?;
    app.state::<Controller>()
        .run_once(&id, &revision, &targets)
        .await
}
#[tauri::command]
pub fn scheduler_stop(
    controller: tauri::State<'_, Controller>,
    id: String,
    run_id: String,
) -> Result<(), String> {
    controller.stop(&id, &run_id)
}

pub fn pause(app: &tauri::AppHandle) {
    if let Some(owner) = app.try_state::<Controller>() {
        owner.begin_power_pause();
    }
}
pub async fn drain(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(owner) = app.try_state::<Controller>() {
        owner.drain_power_pause().await?;
    }
    Ok(())
}
pub fn resume(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(owner) = app.try_state::<Controller>() {
        owner.resume_power()?;
    }
    Ok(())
}
pub fn begin_shutdown(app: &tauri::AppHandle) {
    if let Some(owner) = app.try_state::<Controller>() {
        owner.begin_shutdown();
    }
}
pub async fn shutdown(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(owner) = app.try_state::<Controller>() {
        owner.shutdown().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheduler_ipc_cannot_supply_roots_protocols_or_dispatch_outcomes() {
        let profile = serde_json::json!({"id":null,"name":"Schedule","enabled":false,"mode":"interval","time":"08:00","intervalMin":120,"days":[0],"tasks":["sign"],"accountIds":["saved-id"],"timezoneOffsetSeconds":28800,"catchUp":false});
        assert!(serde_json::from_value::<Save>(
            serde_json::json!({"revision":null,"profile":profile})
        )
        .is_ok());
        for key in [
            "path",
            "dataRoot",
            "protocol",
            "password",
            "dispatchState",
            "lastRun",
        ] {
            let mut changed = profile.clone();
            changed[key] = serde_json::json!("untrusted");
            assert!(serde_json::from_value::<Edit>(changed).is_err(), "{key}");
        }
        assert!(serde_json::from_value::<Save>(
            serde_json::json!({"revision":null,"profile":profile,"root":"outside"})
        )
        .is_err());
    }
}
