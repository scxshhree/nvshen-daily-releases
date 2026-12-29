use nvshen_core::batch::{caretaking::{
    HistoryPage, HistoryQuery, LegacyReconciliationRequest, ReadRecoveryOptions,
    ReadRecoveryRequest, StartRequest, StatusQueryRequest, StopRequest, Stores, View,
}, Controller};
use tauri::Manager;

pub(crate) fn stores(app: &tauri::AppHandle) -> Result<Stores, String> {
    let folder = if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
        std::env::current_exe().map_err(|_| "托管目录不可用")?
            .parent().ok_or("托管目录不可用")?.join("preview-check")
            .join(format!("accounts-{}", std::process::id()))
    } else {
        super::data_generation::folder(app)?
    };
    Stores::new(super::accounts::store(app)?, super::settings::store(app)?, folder)
}

#[cfg(any(all(desktop, target_os = "windows"), target_os = "android"))]
pub(crate) fn restore_saved_in_foreground(app: &tauri::AppHandle) {
    if super::migration_transfer::active(app)
        || app.state::<Controller>().power_care_owned()
        || (cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck"))
    {
        return;
    }
    let host = app.state::<super::desktop_lifecycle::Controller>();
    let Some(epoch) = host.saved_care_foreground_epoch() else { return; };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let restore = || -> Result<(), String> {
            let host = app.state::<super::desktop_lifecycle::Controller>();
            super::migration_transfer::admit_new_work(&app)?;
            let gate = app.state::<super::migration_transfer::Gate>();
            let _permit = gate.begin_local_write()?;
            let stores = stores(&app)?;
            host.while_foreground(epoch, || {
                if !super::shutdown::is_closing(&app) {
                    app.state::<Controller>().resume_saved_care(&stores)?;
                }
                Ok(())
            })
        };
        if let Err(error) = restore() {
            eprintln!("[caretaker-startup] {error}");
        }
    });
}

#[tauri::command]
pub async fn care_snapshot(app: tauri::AppHandle, controller: tauri::State<'_, Controller>) -> Result<View, String> {
    let controller = controller.inner().clone();
    tauri::async_runtime::spawn_blocking(move || match stores(&app) {
        Ok(stores) => controller.care_view(&stores),
        Err(error) => controller.care_unavailable_view(error),
    })
        .await.map_err(|_| "托管状态读取未完成")?
}

#[tauri::command]
pub async fn care_history(app: tauri::AppHandle, query: HistoryQuery) -> Result<HistoryPage, String> {
    tauri::async_runtime::spawn_blocking(move || stores(&app)?.history(&query))
        .await.map_err(|_| "托管历史查询未完成")?
}

#[tauri::command]
pub async fn care_read_recovery_options(app: tauri::AppHandle) -> Result<ReadRecoveryOptions, String> {
    tauri::async_runtime::spawn_blocking(move || stores(&app)?.read_recovery_options())
        .await.map_err(|_| "末态核查事项读取未完成")?
}

#[tauri::command]
pub async fn start_care_read_recovery(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    input: ReadRecoveryRequest,
) -> Result<String, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let controller = controller.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        let stores = stores(&app)?;
        super::migration_transfer::admit_new_work(&app)?;
        controller.start_care_read_recovery(&stores, input)
    })
    .await.map_err(|_| "末态核查启动未完成，请重新读取状态")?
}

#[tauri::command]
pub async fn start_care_status_query(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    input: StatusQueryRequest,
) -> Result<String, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let controller = controller.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        let stores = stores(&app)?;
        let host = app.state::<super::desktop_lifecycle::Controller>();
        let epoch = host.foreground_epoch()?;
        let gate = app.state::<super::migration_transfer::Gate>();
        let _permit = gate.begin_local_write()?;
        host.while_foreground(epoch, || controller.start_care_status_query(&stores, input))
    })
    .await.map_err(|_| "状态查询未启动，请重新读取托管状态")?
}

#[tauri::command]
pub async fn start_care_legacy_reconciliation(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    input: LegacyReconciliationRequest,
) -> Result<String, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let controller = controller.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        let stores = stores(&app)?;
        let host = app.state::<super::desktop_lifecycle::Controller>();
        let epoch = host.foreground_epoch()?;
        let gate = app.state::<super::migration_transfer::Gate>();
        let _permit = gate.begin_local_write()?;
        host.while_foreground(epoch, || controller.start_care_legacy_reconciliation(&stores, input))
    })
    .await.map_err(|_| "旧版记录核查启动未完成，请重新读取状态")?
}

#[tauri::command]
pub async fn start_care(app: tauri::AppHandle, controller: tauri::State<'_, Controller>, input: StartRequest) -> Result<String, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let controller = controller.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&app)?;
        let stores=stores(&app)?;
        super::migration_transfer::admit_new_work(&app)?;
        controller.start_care(&stores,input)
    })
        .await.map_err(|_| "托管启动未完成，请重新读取状态")?
}

#[tauri::command]
pub async fn stop_care(app: tauri::AppHandle, controller: tauri::State<'_, Controller>, input: StopRequest) -> Result<(), String> {
    if let StopRequest::Owner { id } = &input {
        return controller.stop_care_owner(id).await;
    }
    let stores = tauri::async_runtime::spawn_blocking(move || stores(&app))
        .await.map_err(|_| "托管停止资料读取未完成")??;
    controller.stop_care(&stores, input).await
}
