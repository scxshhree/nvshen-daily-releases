use nvshen_core::login::xigu::{Profile, Summary};
use tauri::Manager;
use tauri_plugin_dialog::FilePath;

#[tauri::command]
pub async fn import_xigu_sdk(
    window: tauri::Window,
    app: tauri::AppHandle,
) -> Result<Option<Summary>, String> {
    use super::{desktop_lifecycle, migration_transfer, settings_backup};
    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin()?;
    let result = async {
        settings_backup::require_idle(&app).await?;
        let ticket = desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker = app.clone();
        let selected = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
            // Some download managers append .1; let the parser inspect the file.
            Ok(settings_backup::main_file_dialog(&picker)?
                .set_title("选择女神魅之章渠道包")
                .blocking_pick_file())
        })
        .await
        .map_err(|_| "渠道包选择未完成")??;
        let Some(selected) = selected else {
            return Ok(None);
        };
        let epoch = settings_backup::picker_ready(&app, ticket).await?;
        settings_backup::require_idle(&app).await?;
        let owner = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            desktop_lifecycle::transfer_picker_recheck(&owner, ticket, epoch)?;
            let input = match selected {
                #[cfg(target_os = "android")]
                FilePath::Url(uri) => {
                    tauri_plugin_nvshen_keystore::documents::open_sdk_archive(uri.as_str())
                        .map_err(|_| "无法读取所选渠道包，请选择设备上的 APK 文件")?
                }
                #[cfg(not(target_os = "android"))]
                FilePath::Path(path) => std::fs::File::open(path).map_err(|_| "渠道包读取失败")?,
                #[allow(unreachable_patterns)]
                _ => return Err("请使用系统文件窗口选择渠道包".into()),
            };
            let profile = Profile::from_apk(input)?;
            let data = super::data_generation::folder(&owner)?;
            owner
                .state::<desktop_lifecycle::Controller>()
                .while_picker_foreground(ticket, epoch, || profile.install(&data).map(Some))
        })
        .await
        .map_err(|_| "渠道包导入未完成")?
    }
    .await;
    drop(permit);
    migration_transfer::release_picker(&app).await;
    result
}
