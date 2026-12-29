use nvshen_core::{
    login::service::{ForegroundRequestId, LoginService},
    shop_catalog::{Query, Snapshot},
};

#[tauri::command]
pub async fn shop_catalog_query(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    request_id: ForegroundRequestId,
    query: Query,
) -> Result<Snapshot, String> {
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.query_shop_catalog(query)).await
}
