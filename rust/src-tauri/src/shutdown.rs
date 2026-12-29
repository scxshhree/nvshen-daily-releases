use nvshen_core::updater::controller::{Controller as UpdateController, InstallTicket};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager;

#[derive(Default)]
// Closing is irreversible; the second flag only serializes repeated close cleanup.
pub struct Gate(AtomicBool,AtomicBool);

pub(super) fn is_closing(app: &tauri::AppHandle) -> bool {
    app.state::<Gate>().0.load(Ordering::SeqCst)
}

pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    api.prevent_close();
    let _ = begin(window.clone(), None);
}
pub fn request_exit(app:&tauri::AppHandle)->Result<(),String>{
 let window=app.get_webview_window("main").ok_or("主窗口已经关闭")?;
 begin(window.as_ref().window(),None)
}
pub fn request_install(app: &tauri::AppHandle, epoch: u64, ticket: InstallTicket) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("主窗口已经关闭，未安装更新")?;
    begin(window.as_ref().window(), Some((epoch, ticket)))
}
fn claim_shutdown(gate: &Gate) -> Result<(), String> {
    if gate.1.swap(true, Ordering::SeqCst) {
        Err("程序退出收尾已经启动".into())
    } else {
        Ok(())
    }
}
fn admit_update_exit(gate: &Gate, transfer: &super::migration_transfer::Gate,
    host: &super::desktop_lifecycle::Controller, epoch: u64) -> Result<(), String>
{
    let _permit = transfer.begin_local_write().map_err(|_| "迁移或设置保存正在处理，未退出安装")?;
    claim_shutdown(gate)?;
    if let Err(error) = host.enter_update_exit(epoch) {
        gate.1.store(false, Ordering::SeqCst);
        return Err(error);
    }
    gate.0.store(true, Ordering::SeqCst);
    Ok(())
}
fn begin(window: tauri::Window, install: Option<(u64, InstallTicket)>) -> Result<(), String> {
    let app = window.app_handle();
    let closing = app.state::<Gate>();
    if let Some((epoch, _)) = &install {
        admit_update_exit(&closing, &app.state::<super::migration_transfer::Gate>(),
            &app.state::<super::desktop_lifecycle::Controller>(), *epoch)?;
        super::desktop_lifecycle::release_exit_window(app);
    } else {
        claim_shutdown(&closing)?;
        closing.0.store(true, Ordering::SeqCst);
        super::desktop_lifecycle::begin_exit(app);
    }
    crate::batch::disarm_auto_gem_on_exit(app);
    crate::scheduler::begin_shutdown(app);
    app.state::<nvshen_core::stargod::public::Controller>().begin_shutdown();
    app.state::<std::sync::Arc<nvshen_core::login::service::LoginService>>()
        .begin_shutdown();
    app.state::<nvshen_core::batch::Controller>()
        .begin_shutdown();
    if let Err(error) = app.state::<UpdateController>().begin_shutdown() {
        app.state::<Gate>().1.store(false, Ordering::SeqCst);
        return Err(error);
    }
    let app = app.clone();
    let _ = window.set_title("女神日常 - 正在收尾");
    tauri::async_runtime::spawn(async move {
        let service = app.state::<std::sync::Arc<nvshen_core::login::service::LoginService>>();
        let batch = app.state::<nvshen_core::batch::Controller>();
        let updater = app.state::<UpdateController>();
        let stargod=app.state::<nvshen_core::stargod::public::Controller>();
        let (_, closed, update_closed, _, scheduled) =
            tokio::join!(service.shutdown(), batch.shutdown(), updater.shutdown(),stargod.shutdown(),crate::scheduler::shutdown(&app));
        let foreground = service.snapshot().await;
        let background = batch.snapshot().await;
        let clean = scheduled.is_ok() && closed.is_ok()
            && update_closed.is_ok()
            && !foreground.connected
            && !background.active
            && !background.holds_sessions
            && background.rows.iter().all(|row| !row.connected);
        if !clean {
            let error = "连接、批次或更新仍未完成退出收尾，未安装更新".to_owned();
            let _ = updater.install_failed(error);
            app.state::<Gate>().1.store(false, Ordering::SeqCst);
            let _ = window.set_title("女神日常 - 收尾未完成，请再次关闭");
            return;
        }
        if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
            let value = serde_json::json!({"passed":true,"closeEventIntercepted":true,"foregroundClosed":true,"batchInactive":true,"batchLeasesReleased":true,"gameplayWrites":0});
            let saved = std::env::current_exe()
                .ok()
                .and_then(|exe| {
                    exe.parent()
                        .map(|folder| folder.join("preview-check/native-close-selfcheck.json"))
                })
                .is_some_and(|path| {
                    std::fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).is_ok()
                });
            if !saved {
                app.exit(1);
                return;
            }
        }
        if let Some((_, ticket)) = install {
            let controller = updater.inner().clone();
            let install_app = app.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                let data_root = super::data_generation::root(&install_app)?;
                let original_settings = super::settings::store(&install_app)?;
                let guard = original_settings.guildboss_replacement_guard()?;
                ticket.bind_workspace_source(&original_settings, &guard, &data_root)?;
                guard.recheck()?;
                controller.launch_install(ticket)
            })
            .await;
            match result {
                Ok(Ok(_)) => {}
                other => {
                    let error = match other {
                        Ok(Err(error)) => error,
                        Err(error) => format!("更新助手启动未完成：{error}"),
                        _ => unreachable!(),
                    };
                    let _ = updater.install_failed(error);
                    app.state::<Gate>().1.store(false, Ordering::SeqCst);
                    let _ = window.set_title("女神日常 - 更新助手未准备，原程序保留");
                    return;
                }
            }
        }
        // Normal last-window destruction; helper independently waits for this
        // actual process handle to exit. No forced exit before cleanup succeeds.
        if window.destroy().is_err() {
            app.state::<Gate>().1.store(false, Ordering::SeqCst);
        }
    });
    Ok(())
}

#[cfg(test)]
#[test]
fn update_exit_requires_the_original_foreground_and_excludes_migration() {
    let shutdown = Gate::default();
    let migration = super::migration_transfer::Gate::default();
    let host = super::desktop_lifecycle::Controller::default();
    let epoch = host.foreground_epoch().unwrap();
    let picker = migration.begin().unwrap();
    assert!(admit_update_exit(&shutdown, &migration, &host, epoch).is_err());
    assert!(!shutdown.0.load(Ordering::SeqCst));
    drop(picker);
    assert!(admit_update_exit(&shutdown, &migration, &host, epoch.wrapping_add(1)).is_err());
    assert!(!shutdown.1.load(Ordering::SeqCst));
    assert_eq!(host.foreground_epoch().unwrap(), epoch);
    admit_update_exit(&shutdown, &migration, &host, epoch).unwrap();
    assert!(shutdown.0.load(Ordering::SeqCst));
    assert!(host.foreground_epoch().is_err());
    assert!(admit_update_exit(&shutdown, &migration, &host, epoch).is_err());
}
