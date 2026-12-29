//! Tauri adapters accept display/input identifiers, never Grant, Plan or file paths.
use nvshen_core::{
    login::service::LoginService,
    stargod::public::{Applied, Catalog, Controller, Input, Opened, Preview, SavedReceipt},
};
#[derive(serde::Serialize)]
#[serde(rename_all="camelCase")]
pub struct WindowOpened {
    #[serde(flatten)]
    opened: Opened,
    #[cfg(target_os="android")]
    foreground_epoch: u64,
}

#[tauri::command]
pub async fn stargod_open(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    revision: Option<String>,
) -> Result<WindowOpened, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let store=super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    #[cfg(target_os="android")]
    let lifecycle=tauri::Manager::state::<super::desktop_lifecycle::Controller>(&app);
    #[cfg(target_os="android")]
    let foreground_epoch=lifecycle.foreground_epoch()?;
    let opened=controller
        .open(
            &service,
            &store,
            window.label(),
            revision.as_deref(),
        )
        .await?;
    #[cfg(target_os="android")]
    if lifecycle.foreground_epoch()!=Ok(foreground_epoch) {
        let _=controller.close(window.label(),&opened.handle).await;
        return Err("打开星神穿戴时应用已离开前台，请重新打开".into());
    }
    Ok(WindowOpened { opened, #[cfg(target_os="android")] foreground_epoch })
}

#[tauri::command]
pub async fn stargod_unlock(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    handle: String,
    password: String,
) -> Result<(), String> {
    let mut password=zeroize::Zeroizing::new(password);
    super::migration_transfer::admit_new_work(&app)?;
    let store=super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    controller
        .unlock(
            &service,
            &store,
            window.label(),
            &handle,
            std::mem::take(&mut *password),
        )
        .await
}
#[tauri::command]
pub async fn stargod_query(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    handle: String,
) -> Result<Catalog, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let store=super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    controller
        .query(
            &service,
            &store,
            window.label(),
            &handle,
        )
        .await
}
#[tauri::command]
pub async fn stargod_receipts(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    handle: String,
) -> Result<Vec<SavedReceipt>, String> {
    controller
        .receipts(
            &service,
            &super::settings::store(&app)?,
            window.label(),
            &handle,
        )
        .await
}
#[tauri::command]
pub async fn stargod_preview(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    handle: String,
    input: Input,
) -> Result<Preview, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let store=super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    controller
        .preview(
            &service,
            &store,
            window.label(),
            &handle,
            input,
        )
        .await
}
#[tauri::command]
pub async fn stargod_apply(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    handle: String,
    preview_id: String,
) -> Result<Applied, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let store=super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    controller
        .apply(
            &service,
            &store,
            window.label(),
            &handle,
            &preview_id,
        )
        .await
}
#[tauri::command]
pub async fn stargod_restore(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    handle: String,
    receipt_id: String,
) -> Result<(), String> {
    super::migration_transfer::admit_new_work(&app)?;
    let store=super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    controller
        .restore(
            &service,
            &store,
            window.label(),
            &handle,
            &receipt_id,
        )
        .await
}
#[tauri::command]
pub async fn stargod_close(
    window: tauri::WebviewWindow,
    controller: tauri::State<'_, Controller>,
    handle: String,
) -> Result<(), String> {
    controller.close(window.label(), &handle).await
}
