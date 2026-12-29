//! Fixed normal foreground API. Paths, protocols and persisted criteria stay native.
use nvshen_core::{holy_refine::public::{Catalog,EquipmentCatalog,Input,SavedOptions,ResultSummary},login::service::LoginService};
#[tauri::command]
pub async fn holy_refine_partners(app:tauri::AppHandle,service:tauri::State<'_,std::sync::Arc<LoginService>>,generation:u64,revision:Option<String>)->Result<Catalog,String>{
 super::migration_transfer::admit_new_work(&app)?;let store=super::settings::store(&app)?;super::migration_transfer::admit_new_work(&app)?;
 service.holy_refine_partners(generation,&store,revision.as_deref()).await
}
#[tauri::command]
pub async fn holy_refine_equipment(app:tauri::AppHandle,service:tauri::State<'_,std::sync::Arc<LoginService>>,generation:u64,revision:Option<String>,partner:u32)->Result<EquipmentCatalog,String>{
 super::migration_transfer::admit_new_work(&app)?;let store=super::settings::store(&app)?;super::migration_transfer::admit_new_work(&app)?;
 service.holy_refine_equipment(generation,&store,revision.as_deref(),partner).await
}
#[tauri::command]
pub async fn holy_refine_save_options(app:tauri::AppHandle,revision:Option<String>,input:Input)->Result<SavedOptions,String>{
 super::migration_transfer::admit_new_work(&app)?;
 tauri::async_runtime::spawn_blocking(move||{super::migration_transfer::admit_new_work(&app)?;super::settings::store(&app)?.save_holy_refine_options(revision.as_deref(),input)}).await.map_err(|_|"洗練设置保存未完成")?
}
#[tauri::command]
pub async fn holy_refine_execute(app:tauri::AppHandle,service:tauri::State<'_,std::sync::Arc<LoginService>>,generation:u64,revision:Option<String>,partner:u32,ident:u32,original:serde_json::Value)->Result<ResultSummary,String>{
 super::migration_transfer::admit_new_work(&app)?;let store=super::settings::store(&app)?;super::migration_transfer::admit_new_work(&app)?;
 service.holy_refine_execute(generation,&store,revision.as_deref(),partner,ident,original).await
}
#[tauri::command]
pub fn holy_refine_stop(service:tauri::State<'_,std::sync::Arc<LoginService>>)->Result<(),String>{service.stop_holy_refine()}
