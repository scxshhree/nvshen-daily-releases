//! Public inspection is read-only; targets never select the saved login role.
use nvshen_core::{
    login::service::{ForegroundRequestId, LoginService},
    public_profile::{Catalog, Current, Detail, PartnerQuery, Profile, Query, Search, SearchQuery},
};
#[tauri::command]
pub async fn public_profile_catalog(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    current: Current,
) -> Result<Catalog, String> {
    super::migration_transfer::admit_new_work(&app)?;
    service.public_profile_catalog(current).await
}
#[tauri::command]
pub async fn public_profile_query(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    query: Query,
    request_id: ForegroundRequestId,
) -> Result<Profile, String> {
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.query_public_profile(query)).await
}
#[tauri::command]
pub async fn public_partner_query(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    query: PartnerQuery,
    request_id: ForegroundRequestId,
) -> Result<Detail, String> {
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.query_public_partner(query)).await
}
#[tauri::command]
pub async fn public_nickname_search(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    query: SearchQuery,
    request_id: ForegroundRequestId,
) -> Result<Search, String> {
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.search_public_nickname(query)).await
}
