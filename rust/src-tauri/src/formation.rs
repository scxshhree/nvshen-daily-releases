//! Native formation commands expose typed plans, never command IDs, bytes or paths.
use nvshen_core::{
    formation::{Applied, Apply, Editor, HallowRefresh, Input, State},
    login::service::{ForegroundRequestId, LoginService},
    settings::formation::FormationPlan,
};
#[tauri::command]
pub async fn formation_query(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    input: Input,
    request_id: ForegroundRequestId,
) -> Result<Editor, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let settings = super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.query_formation(settings, input)).await
}
#[tauri::command]
pub async fn formation_query_hallows(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    input: Input,
    request_id: ForegroundRequestId,
) -> Result<HallowRefresh, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let settings = super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.query_formation_hallows(settings, input)).await
}
#[tauri::command]
pub async fn formation_preview(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    request: Apply,
    request_id: ForegroundRequestId,
) -> Result<State, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let settings = super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.preview_formation(settings, request)).await
}
#[tauri::command]
pub async fn formation_apply(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    request: Apply,
    request_id: ForegroundRequestId,
) -> Result<Applied, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let settings = super::settings::store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.apply_formation(settings, request)).await
}
#[tauri::command]
pub async fn formation_global_plan(app: tauri::AppHandle) -> Result<FormationPlan, String> {
    tauri::async_runtime::spawn_blocking(move || super::settings::store(&app)?.formation_plan())
        .await
        .map_err(|_| "全局阵容方案读取未完成")?
}
#[tauri::command]
pub async fn formation_save_global_plan(
    app: tauri::AppHandle,
    revision: Option<String>,
    plan: u8,
) -> Result<FormationPlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::settings::store(&app)?.save_formation_plan(revision.as_deref(), plan)
    })
    .await
    .map_err(|_| "全局阵容方案保存未完成")?
}
