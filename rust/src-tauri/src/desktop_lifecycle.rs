//! Native lifecycle barriers with desktop tray/power integration. Game owners stay in core.
use nvshen_core::{
    batch::Controller as Batch,
    login::service::LoginService,
    settings::desktop::{Options, Snapshot as PreferenceSnapshot},
    stargod::public::Controller as StarGod,
};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};
#[path = "desktop_model.rs"]
mod model;
use model::{Model, Phase};
#[cfg(all(desktop, target_os = "windows"))]
#[path = "desktop_native_windows.rs"]
mod native;
#[cfg(not(all(desktop, target_os = "windows")))]
mod native {
    pub fn install(_app: &tauri::AppHandle) -> Result<(), String> {
        Ok(())
    }
    pub fn execution_state(_required: bool) -> bool {
        false
    }
    pub fn close(_app: &tauri::AppHandle) {}
    pub fn sync_menu(_app: &tauri::AppHandle) {}
}
#[derive(Clone, Default)]
pub struct Controller {
    inner: Arc<Mutex<Model>>,
}
pub(super) struct ForegroundPublication<'a> {
    _guard: std::sync::MutexGuard<'a, Model>,
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub supported: bool,
    pub options: Options,
    pub tray_available: bool,
    pub power_notifications: bool,
    pub phase: &'static str,
    pub sleep_held: bool,
    pub error: Option<String>,
}
impl Controller {
    pub(super) fn while_picker_foreground<T>(
        &self, ticket: TransferPicker, epoch: u64, work: impl FnOnce() -> Result<T,String>,
    ) -> Result<T,String> {
        let _foreground=self.picker_publication_guard(ticket,epoch)?;
        work()
    }
    pub(super) fn picker_publication_guard(
        &self,ticket:TransferPicker,epoch:u64,
    )->Result<ForegroundPublication<'_>,String>{
        let state = self.inner.lock().map_err(|_| "原生前台状态不可用")?;
        state.picker_recheck(ticket.0, epoch)?;
        Ok(ForegroundPublication{_guard:state})
    }
    pub(super) fn while_foreground<T>(&self,epoch:u64,work:impl FnOnce()->Result<T,String>)->Result<T,String>{
        let _foreground = self.foreground_publication_guard(epoch)?;
        work()
    }
    pub(super) fn foreground_publication_guard(&self, epoch: u64) -> Result<ForegroundPublication<'_>, String> {
        let state=self.inner.lock().map_err(|_|"无法读取窗口状态")?;
        if state.phase!=Phase::Running||state.epoch!=epoch{return Err("前台状态已变化，未提交更改".into());}
        Ok(ForegroundPublication { _guard: state })
    }
    pub(super) fn foreground_epoch(&self) -> Result<u64, String> {
        let state=self.inner.lock().map_err(|_|"无法读取前台窗口状态")?;
        if state.phase!=Phase::Running {return Err("应用当前不在可操作的前台状态".into());}
        Ok(state.epoch)
    }
    #[cfg(any(all(desktop, target_os = "windows"), target_os = "android"))]
    pub(super) fn saved_care_foreground_epoch(&self) -> Option<u64> {
        let state = self.inner.lock().ok()?;
        #[cfg(target_os = "android")]
        if !state.activity_foreground_seen || !state.main_webview_loaded {
            return None;
        }
        (state.phase == Phase::Running).then_some(state.epoch)
    }
    pub(super) fn enter_update_exit(&self, epoch: u64) -> Result<(), String> {
        let mut state = self.inner.lock().map_err(|_| "无法读取前台窗口状态")?;
        if state.phase != Phase::Running || state.epoch != epoch {
            return Err("检查更新期间前台状态已变化，未退出安装".into());
        }
        state.exit();
        Ok(())
    }
    pub fn view(&self) -> View {
        let value = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        View {
            supported: cfg!(all(desktop, target_os = "windows")),
            options: value.options,
            tray_available: value.tray,
            power_notifications: value.hook,
            phase: value.phase.label(),
            sleep_held: value.sleep_held,
            error: value.visible_error(),
        }
    }
    fn fail(&self, error: String) {
        if let Ok(mut state) = self.inner.lock() {
            state.error = Some(error);
        }
    }
    pub(super) fn tray_ready(&self, value: bool) {
        if let Ok(mut state) = self.inner.lock() {
            state.tray = value;
        }
    }
    pub(super) fn hook_ready(&self, value: bool) {
        if let Ok(mut state) = self.inner.lock() {
            state.hook = value;
        }
    }
    fn apply_power(&self, app: &tauri::AppHandle) {
        // Activity lifecycle uses the same operation barriers, never the Windows
        // execution-state option or a background-service/keep-awake grant.
        if !cfg!(all(desktop, target_os = "windows")) {
            return;
        }
        let care = app.state::<Batch>().power_care_active();
        let desired = self
            .inner
            .lock()
            .map(|state| state.needs_sleep(care))
            .unwrap_or(false);
        let held = self
            .inner
            .lock()
            .map(|state| state.sleep_held)
            .unwrap_or(false);
        if desired == held {
            return;
        }
        if native::execution_state(desired) {
            if let Ok(mut state) = self.inner.lock() {
                state.sleep_held = desired;
            }
        } else {
            self.fail("阻止自动休眠请求未完成，原设置保留".into());
        }
    }
}
pub fn allow_new_work(app: &tauri::AppHandle) -> Result<(), String> {
    if super::migration_transfer::active(app) { return Err("本机处于迁移暂停或正在传输，请查看跨设备迁移状态".into()); }
    let Some(host) = app.try_state::<Controller>() else {
        return Ok(());
    };
    let state = host.inner.lock().map_err(|_| "桌面生命周期状态不可用")?;
    if state.phase != Phase::Running {
        #[cfg(target_os = "android")]
        return Err(match state.phase {
            Phase::Suspended => "应用已暂停，请切回前台后重试",
            Phase::Resuming => "正在恢复前台连接，请稍后重试",
            Phase::Exiting => "程序正在退出，未启动新操作",
            Phase::Running => unreachable!(),
        }.into());
        #[cfg(not(target_os = "android"))]
        return Err("系统电源暂停或程序正在收尾，未启动新操作".into());
    }
    Ok(())
}
pub fn reload(app: &tauri::AppHandle) {
    let host = app.state::<Controller>();
    match super::settings::store(app).and_then(|store| store.desktop_preferences()) {
        Ok(view) => {
            if let Ok(mut state) = host.inner.lock() {
                state.options = view.options;
            }
        }
        Err(error) => {
            if let Ok(mut state) = host.inner.lock() {
                state.options = Options {
                    close_to_tray: false,
                    prevent_sleep: false,
                };
                state.error = Some(error);
            }
        }
    }
    host.apply_power(app);
    native::sync_menu(app);
    let _ = app.emit("desktop-lifecycle-changed", ());
}
pub fn start(app: &tauri::AppHandle) {
    if !cfg!(any(all(desktop, target_os = "windows"), target_os = "android")) {
        return;
    }
    if cfg!(all(desktop, target_os = "windows")) {
        reload(app);
        if let Err(error) = native::install(app) {
            app.state::<Controller>().fail(error);
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if app.webview_windows().is_empty() {
                break;
            }
            let next = app.clone();
            if app.run_on_main_thread(move || tick(&next)).is_err() {
                break;
            }
        }
    });
}
fn tick(app: &tauri::AppHandle) {
    let gap = {
        let host = app.state::<Controller>();
        let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
        let gap = state.last_tick.elapsed() > std::time::Duration::from_secs(180);
        state.last_tick = std::time::Instant::now();
        gap
    };
    // Android can run timers while its Activity remains paused. Only a native
    // Activity Resumed event may release that foreground barrier.
    if gap && cfg!(all(desktop, target_os = "windows")) {
        power_event(app, true);
    }
    app.state::<Controller>().apply_power(app);
    native::sync_menu(app);
    #[cfg(target_os = "android")]
    recover_android_foreground(app);
    let retry = app
        .state::<Controller>()
        .inner
        .lock()
        .map(|state| {
            state.phase != Phase::Running && state.phase != Phase::Exiting && state.worker.is_none()
        })
        .unwrap_or(false);
    if retry {
        spawn_cleanup(app);
    }
}
// Only events from the native Activity can confirm foreground execution.
pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    #[cfg(target_os = "android")]
    {
        if window.label() != "main" {
            return;
        }
        let app = window.app_handle();
        let resume = match event {
            tauri::WindowEvent::Suspended => false,
            tauri::WindowEvent::Resumed => true,
            tauri::WindowEvent::Focused(true) => {
                // The first Resume can arrive before the main window is registered.
                // Focus alone cannot release a real suspend/resume epoch.
                if note_activity_foreground(app, true) {
                    crate::caretaker::restore_saved_in_foreground(app);
                }
                recover_android_foreground(app);
                return;
            }
            _ => return,
        };
        let restore = resume && note_activity_foreground(app, false);
        power_event_with_policy(app, resume, false);
        if restore {
            crate::caretaker::restore_saved_in_foreground(app);
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (window, event);
}
#[cfg(target_os = "android")]
fn recover_android_foreground(app: &tauri::AppHandle) {
    let recovered = {
        let host = app.state::<Controller>();
        let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
        let epoch = state.epoch;
        let native_resumed = tauri_plugin_nvshen_keystore::activity_resumed();
        (native_resumed && state.phase == Phase::Resuming && state.worker.is_none())
            || state.recover_mobile_foreground(epoch, native_resumed)
    };
    if recovered {
        note_activity_foreground(app, false);
        spawn_cleanup(app);
        let _ = app.emit("desktop-lifecycle-changed", ());
    }
}
#[cfg(target_os = "android")]
fn note_activity_foreground(app: &tauri::AppHandle, initial_focus: bool) -> bool {
    let host = app.state::<Controller>();
    let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
    if initial_focus && (state.epoch != 0 || state.phase != Phase::Running) {
        return false;
    }
    !std::mem::replace(&mut state.activity_foreground_seen, true) && state.main_webview_loaded
}
#[cfg(target_os = "android")]
pub(super) fn main_webview_loaded(app: &tauri::AppHandle) {
    let restore = {
        let host = app.state::<Controller>();
        let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
        !std::mem::replace(&mut state.main_webview_loaded, true) && state.activity_foreground_seen
    };
    if restore {
        crate::caretaker::restore_saved_in_foreground(app);
    }
}
// Called on the window thread by the native Windows power broadcast callback.
pub(super) fn power_event(app: &tauri::AppHandle, resume: bool) {
    power_event_with_policy(app, resume, true);
}
fn power_event_with_policy(app: &tauri::AppHandle, resume: bool, infer_suspend: bool) {
    let (fresh, _epoch) = {
        let host = app.state::<Controller>();
        let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
        (state.power_signal(resume, infer_suspend), state.epoch)
    };
    if fresh {
        app.state::<std::sync::Arc<LoginService>>().begin_power_pause();
        app.state::<Batch>().begin_power_pause();
        crate::scheduler::pause(app);
        app.state::<StarGod>().begin_power_pause();
        #[cfg(target_os = "android")]
        let _ = app.emit_to("main", "android-foreground-revoked", _epoch);
        let _ = app
            .state::<nvshen_core::updater::controller::Controller>()
            .cancel();
    }
    app.state::<Controller>().apply_power(app);
    spawn_cleanup(app);
    let _ = app.emit("desktop-lifecycle-changed", ());
}
fn finish_cleanup(app: &tauri::AppHandle, epoch: u64, error: Option<String>) {
    let host = app.state::<Controller>();
    let newer = if let Ok(mut state) = host.inner.lock() {
        state.finish_worker(epoch);
        if state.epoch == epoch {
            if let Some(error) = error {
                state.error = Some(error);
            }
        }
        state.epoch != epoch
    } else {
        false
    };
    if !newer {
        return;
    }
    // A newer suspend owns its own epoch; it starts only after this old worker left.
    let next = app.clone();
    let _ = app.run_on_main_thread(move || spawn_cleanup(&next));
}
fn spawn_cleanup(app: &tauri::AppHandle) {
    let epoch = {
        let host = app.state::<Controller>();
        let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
        if state.phase == Phase::Running
            || state.phase == Phase::Exiting
            || state.worker.is_some()
            || (state.phase == Phase::Suspended && state.clean)
        {
            return;
        }
        let epoch = state.epoch;
        state.worker = Some(epoch);
        epoch
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let star = app.state::<StarGod>();
        let login = app.state::<std::sync::Arc<LoginService>>();
        let batch = app.state::<Batch>();
        star.drain_power_pause().await;
        let (_, closed,scheduled) = tokio::join!(login.drain_power_pause(), batch.drain_power_pause(),crate::scheduler::drain(&app));
        if let Err(error) = closed.and(scheduled) {
            finish_cleanup(&app, epoch, Some(error));
            return;
        }
        let resume = {
            let host = app.state::<Controller>();
            let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
            if state.epoch != epoch || state.phase == Phase::Exiting {
                drop(state);
                finish_cleanup(&app, epoch, None);
                return;
            }
            state.clean = true;
            let resume = state.resume_requested;
            if !resume {
                state.finish_worker(epoch);
            }
            resume
        };
        if !resume {
            return;
        }
        #[cfg(not(target_os = "android"))]
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let next = app.clone();
        if app
            .run_on_main_thread(move || finish_resume(&next, epoch))
            .is_err()
        {
            finish_cleanup(&app, epoch, Some("电源恢复窗口线程不可用".into()));
        }
    });
}
fn finish_resume(app: &tauri::AppHandle, epoch: u64) {
    let host = app.state::<Controller>();
    let mut state = host.inner.lock().unwrap_or_else(|p| p.into_inner());
    if state.epoch != epoch || state.phase != Phase::Resuming || !state.resume_requested {
        state.finish_worker(epoch);
        drop(state);
        spawn_cleanup(app);
        return;
    }
    #[cfg(target_os = "android")]
    if !tauri_plugin_nvshen_keystore::activity_resumed() {
        // The Activity callback may follow Tauri's queued Resume. Retain this
        // epoch for its picker; a later native focus/tick retries after confirmation.
        state.finish_worker(epoch);
        return;
    }
    if let Some(gate)=app.try_state::<super::migration_transfer::Gate>().filter(|gate|gate.active()) {
        // The physical Activity can finish foregrounding under a stable hold.
        // Native service barriers and the durable migration hold remain intact;
        // only explicit migration_resume_device may release those later.
        let settled=gate.stable_hold() && state.settle_held_foreground(epoch,false);
        if !settled {state.finish_worker(epoch);return;}
        drop(state);
        host.apply_power(app);
        native::sync_menu(app);
        let _=app.emit("desktop-lifecycle-changed",());
        return;
    }
    // No await: GUI power broadcasts and the resume commit are serialized on this
    // thread; a second suspend cannot reopen a controller after its pause barrier.
    let result = app
        .state::<std::sync::Arc<LoginService>>()
        .resume_after_power()
        .and_then(|_| app.state::<Batch>().resume_after_power()).and_then(|_|crate::scheduler::resume(app));
    if let Err(error) = result {
        app.state::<std::sync::Arc<LoginService>>().begin_power_pause();
        app.state::<Batch>().begin_power_pause();
        crate::scheduler::pause(app);
        state.finish_worker(epoch);
        state.error = Some(error);
        return;
    }
    app.state::<StarGod>().resume_after_power();
    state.running(epoch);
    state.finish_worker(epoch);
    drop(state);
    #[cfg(target_os = "android")]
    crate::caretaker::restore_saved_in_foreground(app);
    host.apply_power(app);
    native::sync_menu(app);
    let _ = app.emit("desktop-lifecycle-changed", ());
}
pub fn hide_on_close(window: &tauri::Window, event: &tauri::WindowEvent) -> bool {
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return false;
    };
    if window.label() != "main" {
        return false;
    }
    let app = window.app_handle();
    let Some(host) = app.try_state::<Controller>() else {
        return false;
    };
    let star = app.state::<StarGod>().has_open_owner(window.label());
    let selfcheck =
        cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck");
    let hide = host
        .inner
        .lock()
        .map(|state| state.hide_on_close(star, selfcheck))
        .unwrap_or(false);
    if hide {
        match window.hide() {
            Ok(()) => {
                api.prevent_close();
                true
            }
            Err(error) => {
                host.fail(format!("隐藏主窗口未完成：{error}"));
                false
            }
        }
    } else {
        false
    }
}
pub fn begin_exit(app: &tauri::AppHandle) {
    if let Some(host) = app.try_state::<Controller>() {
        if let Ok(mut state) = host.inner.lock() {
            state.exit();
        }
    }
    release_exit_window(app);
}
pub(super) fn release_exit_window(app: &tauri::AppHandle) {
    // Updater and IPC shutdown may run on a worker. The execution-state hold and
    // native subclass are owned and released exclusively by the GUI thread.
    let next = app.clone();
    let _ = app.run_on_main_thread(move || {
        // Failed original cleanup must leave a reachable window for retry.
        show(&next);
        if let Some(host) = next.try_state::<Controller>() {
            host.apply_power(&next);
        }
        native::close(&next);
    });
}
pub fn destroyed(window: &tauri::Window) {
    if window.label() == "main" {
        begin_exit(window.app_handle());
    }
}
pub(super) fn show(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        #[cfg(desktop)]
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
pub(super) fn navigate(app: &tauri::AppHandle, page: &'static str) {
    show(app);
    let _ = app.emit("desktop-navigate", page);
}
#[tauri::command]
pub fn desktop_lifecycle_snapshot(app:tauri::AppHandle,host: tauri::State<'_, Controller>) -> View {
    let next=app.clone();let _=app.run_on_main_thread(move||native::sync_menu(&next));
    host.view()
}
#[tauri::command]
pub async fn desktop_preferences(app: tauri::AppHandle) -> Result<PreferenceSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::settings::store(&app)?.desktop_preferences()
    })
    .await
    .map_err(|_| "桌面设置读取未完成")?
}

fn commit_desktop_preferences(
    gate: &super::migration_transfer::Gate,
    host: &Controller,
    epoch: u64,
    save: impl FnOnce() -> Result<PreferenceSnapshot, String>,
) -> Result<PreferenceSnapshot, String> {
    let _permit = gate.begin_local_write()?;
    host.while_foreground(epoch, save)
}

#[tauri::command]
pub async fn save_desktop_preferences(
    app: tauri::AppHandle,
    revision: Option<String>,
    options: Options,
) -> Result<PreferenceSnapshot, String> {
    if !cfg!(all(desktop, target_os = "windows")) {
        return Err("当前设备没有Windows桌面常驻接口".into());
    }
    super::migration_transfer::admit_new_work(&app)?;
    let epoch = app.state::<Controller>().foreground_epoch()?;
    let read = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let store = super::settings::store(&read)?;
        commit_desktop_preferences(
            &read.state::<super::migration_transfer::Gate>(),
            &read.state::<Controller>(),
            epoch,
            || store.save_desktop_preferences(revision.as_deref(), options),
        )
    })
    .await
    .map_err(|_| "桌面设置保存未完成")??;
    let next = app.clone();
    app.run_on_main_thread(move || reload(&next))
        .map_err(|_| "桌面设置已保存，界面刷新未完成")?;
    Ok(saved)
}
#[tauri::command]
pub fn desktop_explicit_exit(app: tauri::AppHandle) -> Result<(), String> {
    super::shutdown::request_exit(&app)
}

pub(super) fn toggle_preference(app: &tauri::AppHandle, prevent_sleep: bool) {
    let host = app.state::<Controller>();
    let epoch = match super::migration_transfer::admit_new_work(app)
        .and_then(|()| host.foreground_epoch())
    {
        Ok(epoch) => epoch,
        Err(error) => {
            host.fail(error);
            let _ = app.emit("desktop-lifecycle-changed", ());
            return;
        }
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let owner = app.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            let store = super::settings::store(&owner)?;
            let current = store.desktop_preferences()?;
            let mut options = current.options;
            if prevent_sleep {
                options.prevent_sleep = !options.prevent_sleep;
            } else {
                options.close_to_tray = !options.close_to_tray;
            }
            commit_desktop_preferences(
                &owner.state::<super::migration_transfer::Gate>(),
                &owner.state::<Controller>(),
                epoch,
                || store.save_desktop_preferences(current.revision.as_deref(), options),
            )
            .map(|_| ())
        })
        .await;
        if let Ok(Err(error)) = result {
            app.state::<Controller>().fail(error);
        } else if result.is_err() {
            app.state::<Controller>().fail("桌面设置保存未完成".into());
        }
        let next = app.clone();
        let _ = app.run_on_main_thread(move || reload(&next));
        let _ = app.emit("desktop-lifecycle-changed", ());
    });
}

#[cfg(test)]
#[test]
fn desktop_preference_commit_rejects_a_stale_foreground_or_migration() {
    let host = Controller::default();
    let gate = super::migration_transfer::Gate::default();
    let epoch = host.foreground_epoch().unwrap();
    let permit = gate.begin().unwrap();
    assert!(commit_desktop_preferences(&gate, &host, epoch, || panic!("migration owns publication")).is_err());
    drop(permit);
    host.inner.lock().unwrap().suspend();
    assert!(commit_desktop_preferences(&gate, &host, epoch, || panic!("stale preference write")).is_err());
    assert!(!gate.active());
}

// Native picker admission remains separate from allowing gameplay work.
#[derive(Clone,Copy)]
pub(super) struct TransferPicker(model::PickerEpoch);
pub(super) fn transfer_picker_begin(app:&tauri::AppHandle)->Result<TransferPicker,String>{
    app.state::<Controller>().inner.lock().map_err(|_|"原生前台状态不可用")?
        .picker_begin(cfg!(target_os="android")).map(TransferPicker)
}
pub(super) fn transfer_picker_foreground(app:&tauri::AppHandle,ticket:TransferPicker)->Result<Option<u64>,String>{
    app.state::<Controller>().inner.lock().map_err(|_|"原生前台状态不可用")?.picker_foreground(ticket.0)
}
pub(super) fn transfer_picker_recheck(app:&tauri::AppHandle,ticket:TransferPicker,epoch:u64)->Result<(),String>{
    app.state::<Controller>().while_picker_foreground(ticket,epoch,||Ok(()))
}

#[cfg(test)]
#[test]
fn picker_commit_keeps_the_foreground_fence_until_publication() {
    let host = Controller::default();
    let (ticket, epoch) = {
        let state = host.inner.lock().unwrap();
        (TransferPicker(state.picker_begin(false).unwrap()), state.epoch)
    };
    assert_eq!(host.while_picker_foreground(ticket, epoch, || {
        assert!(matches!(host.inner.try_lock(), Err(std::sync::TryLockError::WouldBlock)));
        Ok(7)
    }).unwrap(), 7);
    host.inner.lock().unwrap().suspend();
    assert!(host.while_picker_foreground(ticket, epoch, || -> Result<(),String> {
        panic!("a stale selection must not publish account changes")
    }).is_err());
}

// All transfer pause/resume commits run on the GUI thread with OS power events.
pub(super) fn transfer_running(app: &tauri::AppHandle) -> bool {
    app.state::<Controller>().inner.lock().map(|state|state.phase==Phase::Running).unwrap_or(false)
}
pub(super) fn transfer_resume(app: &tauri::AppHandle) -> Result<(),String> {
    let host=app.state::<Controller>();
    let state=host.inner.lock().map_err(|_|"电源状态不可用")?;
    let resumed=transfer_resume_services(&state,&app.state::<std::sync::Arc<LoginService>>(),&app.state::<Batch>(),&app.state::<StarGod>())?;
    drop(state);if resumed{if let Err(error)=crate::scheduler::resume(app){app.state::<std::sync::Arc<LoginService>>().begin_power_pause();app.state::<Batch>().begin_power_pause();app.state::<StarGod>().begin_power_pause();crate::scheduler::pause(app);return Err(error);}host.apply_power(app);}Ok(())
}
fn transfer_resume_services(state:&Model,login:&LoginService,batch:&Batch,star:&StarGod)->Result<bool,String>{
    match state.phase {
        Phase::Suspended|Phase::Exiting=>return Err("系统仍在暂停或退出，本机迁移暂停保留".into()),
        // The original power worker owns its resume epoch. Releasing the
        // transfer gate lets that worker retry; do not bypass its clean check.
        Phase::Resuming=>return Ok(false),
        Phase::Running=>{},
    }
    let result=login.resume_after_power().and_then(|_|batch.resume_after_power());
    if let Err(error)=result {
        login.begin_power_pause();batch.begin_power_pause();return Err(error);
    }
    star.resume_after_power();Ok(true)
}
pub(super) fn transfer_released(app:&tauri::AppHandle){
    spawn_cleanup(app);
    #[cfg(target_os = "android")]
    crate::caretaker::restore_saved_in_foreground(app);
}

#[cfg(target_os = "android")]
pub(super) fn reattempt_mobile_resume(app: &tauri::AppHandle, epoch: u64) {
    let host = app.state::<Controller>();
    if let Ok(mut state) = host.inner.lock() {
        if state.phase == Phase::Running && state.epoch == epoch {
            state.suspend();
            state.resume();
        }
    };
}
#[cfg(all(test,windows))]
#[path="migration_resume_hold_tests.rs"]
mod migration_resume_hold_tests;
