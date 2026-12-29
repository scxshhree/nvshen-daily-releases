use nvshen_core::updater::controller::{Controller, Snapshot};
use nvshen_core::settings::desktop::UpdateDownloadPreference;
use tauri::Manager;

#[cfg(all(windows, debug_assertions))]
fn manual_picker_build(app: &tauri::AppHandle) -> bool {
    app.config().identifier == "com.nvshen.workbench.pickercheck"
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("nvshen-update-owner").setup(|app, _| {
        #[cfg(target_os = "android")]
        let controller = {
            use nvshen_core::updater::android;
            let installed = tauri_plugin_nvshen_keystore::installed_package_sync(app)
                .ok_or_else(|| std::io::Error::other("Android installed package unavailable"))?;
            let controller = if let Some(sequence) = installed.release_sequence.as_deref()
                .and_then(|value| value.parse::<u64>().ok()) {
                nvshen_core::updater::bind_android_build_sequence(sequence)
                    .map_err(std::io::Error::other)?;
                let version_code = installed.version_code.parse::<u64>()?;
                android::initialize(
                    &app.path().app_data_dir()?.join("files"), &installed.package_name, version_code,
                ).map_err(std::io::Error::other)?
            } else {
                None
            };
            let supported = controller.is_some();
            app.manage(AndroidUpdate { installed, supported });
            match controller {
                Some(controller) => Ok(controller),
                None => Controller::mobile_unavailable(),
            }
        };
        #[cfg(all(mobile, not(target_os = "android")))]
        let controller = Controller::mobile_unavailable();
        #[cfg(desktop)]
        let controller = Controller::native();
        app.manage(controller.map_err(std::io::Error::other)?);
        Ok(())
    }).build()
}

#[cfg(not(target_os = "android"))]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopUpdateView {
    #[serde(flatten)]
    snapshot: Snapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_download_optional: Option<bool>,
    preference_revision: Option<String>,
}

#[cfg(not(target_os = "android"))]
impl DesktopUpdateView {
    fn new(snapshot: Snapshot, preference: Option<UpdateDownloadPreference>) -> Self {
        Self {
            snapshot,
            auto_download_optional: preference.as_ref().map(|p| p.optional_auto_download),
            preference_revision: preference.and_then(|p| p.revision),
        }
    }
}

#[tauri::command]
pub async fn update_set_auto_download_optional(
    app: tauri::AppHandle, controller: tauri::State<'_, Controller>,
    revision: Option<String>, enabled: bool,
) -> Result<serde_json::Value, String> {
    if !cfg!(target_os = "windows") {
        return Err("此平台没有桌面更新下载设置".into());
    }
    #[cfg(not(target_os = "android"))]
    {
        let saved = super::settings::write_settings(&app, false, "更新设置保存未完成", move |app| {
            super::settings::store(app)?.save_update_download_preference(revision.as_deref(), enabled)
        }).await?;
        serde_json::to_value(DesktopUpdateView::new(controller.snapshot()?, Some(saved)))
            .map_err(|_| "更新设置已保存，状态读取未完成".into())
    }
    #[cfg(target_os = "android")]
    { let _ = (app, controller, revision, enabled); Err("此平台没有桌面更新下载设置".into()) }
}

#[tauri::command]
pub async fn update_check_now(
    app:tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
) -> Result<Snapshot, String> {
    #[cfg(all(windows, debug_assertions))]
    if manual_picker_build(&app) {
        return Err("文件窗口验收版不连接更新服务器".into());
    }
    super::desktop_lifecycle::allow_new_work(&app)?;
    controller.check_now().await
}
#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn update_snapshot(app: tauri::AppHandle, controller: tauri::State<'_, Controller>)
    -> Result<DesktopUpdateView, String>
{
    let preference = if cfg!(target_os = "windows") {
        tauri::async_runtime::spawn_blocking(move ||
            super::settings::store(&app).and_then(|store| store.update_download_preference()).ok()
        ).await.ok().flatten()
    } else { None };
    Ok(DesktopUpdateView::new(controller.snapshot()?, preference))
}
#[cfg(target_os = "android")]
pub(super) struct AndroidUpdate {
    installed: tauri_plugin_nvshen_keystore::InstalledPackage,
    supported: bool,
}
#[cfg(target_os = "android")]
#[derive(serde::Serialize)]
pub struct AndroidUpdateView {
    platform: &'static str,
    installed: tauri_plugin_nvshen_keystore::InstalledPackage,
    snapshot: Option<Snapshot>,
}
#[cfg(target_os = "android")]
#[tauri::command]
pub fn update_snapshot(
    android: tauri::State<'_, AndroidUpdate>, controller: tauri::State<'_, Controller>,
) -> Result<AndroidUpdateView, String> {
    Ok(AndroidUpdateView {
        platform: "android",
        installed: android.installed.clone(),
        snapshot: if android.supported { Some(controller.snapshot()?) } else { None },
    })
}
#[tauri::command]
pub fn update_cancel(controller: tauri::State<'_, Controller>) -> Result<Snapshot, String> {
    controller.cancel()
}
#[tauri::command]
pub async fn update_download(
    app:tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    generation: u64,
    sequence: u64,
    sha256: String,
) -> Result<Snapshot, String> {
    super::desktop_lifecycle::allow_new_work(&app)?;
    controller.download(generation, sequence, &sha256).await
}
#[tauri::command]
pub async fn update_install_after_exit(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    generation: u64,
    sequence: u64,
    sha256: String,
    restart: bool,
) -> Result<(), String> {
    if cfg!(target_os = "android") {
        return Err("Android 更新须使用系统安装窗口".into());
    }
    super::migration_transfer::admit_new_work(&app)?;
    let epoch = app.state::<super::desktop_lifecycle::Controller>().foreground_epoch()?;
    let ticket = controller
        .prepare_install(generation, sequence, &sha256, restart)
        .await?;
    super::shutdown::request_install(&app, epoch, ticket)
}

#[tauri::command]
pub async fn update_install_apk(
    app: tauri::AppHandle, controller: tauri::State<'_, Controller>,
    generation: u64, sequence: u64, sha256: String,
) -> Result<&'static str, String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, controller, generation, sequence, sha256);
        Err("此系统不支持 APK 安装".into())
    }
    #[cfg(target_os = "android")]
    {
        use super::{desktop_lifecycle as lifecycle, migration_transfer};
        use nvshen_core::{
            batch::Controller as Batch, login::service::LoginService,
            stargod::public::Controller as StarGod, updater::android,
        };
        use tauri_plugin_nvshen_keystore::ApkInstallStatus;

        migration_transfer::admit_new_work(&app)?;
        let host = app.state::<lifecycle::Controller>();
        let epoch = host.foreground_epoch()?;
        let ticket = controller.prepare_install(generation, sequence, &sha256, false).await?;
        let candidate = ticket.android_candidate()?;
        let version_code = candidate.version_code;
        let release_sequence = candidate.sequence;
        let file = tauri::async_runtime::spawn_blocking(move || android::prepare_file(&candidate))
            .await.map_err(|_| "未能核对暂存 APK")??;
        let permit = app.state::<migration_transfer::Gate>().begin_local_write()?;
        let login = app.state::<std::sync::Arc<LoginService>>();
        let batch = app.state::<Batch>();
        let star = app.state::<StarGod>();
        host.while_foreground(epoch, || {
            login.begin_power_pause();
            batch.begin_power_pause();
            star.begin_power_pause();
            super::scheduler::pause(&app);
            Ok(())
        })?;
        let result = async {
            let (_, closed, (), scheduled) = tokio::join!(
                login.drain_power_pause(), batch.drain_power_pause(),
                star.drain_power_pause(), super::scheduler::drain(&app),
            );
            closed.and(scheduled)?;
            if batch.power_care_owned() {
                return Err("全天托管仍持有原运行请求，请先停止后再安装".into());
            }
            host.while_foreground(epoch, || Ok(()))?;
            tauri_plugin_nvshen_keystore::install_update_apk(
                &app, file.path(), version_code, release_sequence, &sha256,
            ).await.map(|status| match status {
                ApkInstallStatus::SettingsOpened => "settingsOpened",
                ApkInstallStatus::InstallerOpened => "installerOpened",
            })
        }.await;

        // Serialize reopening against onPause, including failure before a
        // system window could open. No earlier operation or connection resumes.
        if host.while_foreground(epoch, || {
            let resumed = login.resume_after_power()
                .and_then(|_| batch.resume_after_power())
                .and_then(|_| super::scheduler::resume(&app));
            if let Err(error) = resumed {
                login.begin_power_pause();
                batch.begin_power_pause();
                super::scheduler::pause(&app);
                return Err(error);
            }
            star.resume_after_power();
            Ok(())
        }).is_err() {
            lifecycle::reattempt_mobile_resume(&app, epoch);
        }
        drop(permit);
        let next = app.clone();
        let _ = app.run_on_main_thread(move || lifecycle::transfer_released(&next));
        drop(ticket);
        result
    }
}
#[cfg(mobile)]
pub fn start(_app:&tauri::AppHandle){}

#[cfg(desktop)]
pub fn start(app: &tauri::AppHandle) {
    #[cfg(all(windows, debug_assertions))]
    if manual_picker_build(app) {
        return;
    }
    // Native GUI selfchecks must remain deterministic and offline. This flag
    // exists only in debug builds and does not weaken release version policy.
    if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
        return;
    }
    let controller = app.state::<Controller>().inner().clone();
    let app = app.clone();
    let periodic = controller.clone();
    tauri::async_runtime::spawn(async move {
        periodic.run_periodic(|| {
            let app = app.clone();
            let controller = controller.clone();
            async move {
                let Ok(checked) = controller.check_now().await else { return };
                if checked.phase != nvshen_core::updater::controller::Phase::Available { return; }
                let owner = app.clone();
                let enabled = tauri::async_runtime::spawn_blocking(move ||
                    super::settings::store(&owner).and_then(|store| store.update_download_preference())
                        .is_ok_and(|preference| preference.optional_auto_download)
                ).await.unwrap_or(false);
                if super::desktop_lifecycle::allow_new_work(&app).is_ok() {
                    let _ = controller.stage_periodic_release(checked, enabled).await;
                }
            }
        }).await;
    });
}
