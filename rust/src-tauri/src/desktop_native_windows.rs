//! Windows APIs are installed, updated and removed on Tauri's GUI thread.
use super::*;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED},
    UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
};
const TRAY: &str = "nvshen-desktop-tray";
const SUBCLASS: usize = 0x4e565348;
const WM_POWERBROADCAST: u32 = 0x218;
const WM_NCDESTROY: u32 = 0x82;
#[derive(Default)]
struct NativeState {
    menu: Mutex<Option<Checks>>,
    hook: Mutex<Option<(usize, usize)>>,
    care_polling:std::sync::atomic::AtomicBool,
}
struct Checks {
    care: CheckMenuItem<tauri::Wry>,
    close: CheckMenuItem<tauri::Wry>,
    sleep: CheckMenuItem<tauri::Wry>,
}
pub fn install(app: &tauri::AppHandle) -> Result<(), String> {
    app.manage(NativeState::default());
    let tray = install_tray(app);
    let hook = install_hook(app);
    match (tray, hook) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(a), Err(b)) => Err(format!("{a}；{b}")),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}
fn install_tray(app: &tauri::AppHandle) -> Result<(), String> {
    let open = MenuItem::with_id(app, "desktop-open", "打开女神日常", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let care = CheckMenuItem::with_id(app, "desktop-care", "全天托管", true, false, None::<&str>)
        .map_err(|e| e.to_string())?;
    let close = CheckMenuItem::with_id(
        app,
        "desktop-close-to-tray",
        "关闭到托盘",
        true,
        false,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let sleep = CheckMenuItem::with_id(
        app,
        "desktop-prevent-sleep",
        "托管时防止休眠",
        true,
        false,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let ledger = MenuItem::with_id(app, "desktop-ledger", "今日钻石账本", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let settings = MenuItem::with_id(app, "desktop-settings", "设置", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let exit = MenuItem::with_id(app, "desktop-exit", "退出", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(
        app,
        &[&open, &care, &close, &sleep, &ledger, &settings, &exit],
    )
    .map_err(|e| e.to_string())?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("程序图标不可用，关闭窗口将继续退出")?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .tooltip("女神日常")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            match event.id().as_ref() {
                "desktop-open" => show(app),
                "desktop-care" => {
                    navigate(app, "care");
                    // The shared UI handler rereads persisted enabled intent and
                    // current owner before deciding start versus stored-intent stop.
                    let _ = app.emit("desktop-toggle-care", ());
                }
                "desktop-ledger" => {
                    show(app);
                    let _ = app.emit("desktop-navigate", "ledger");
                }
                "desktop-settings" => navigate(app, "settings"),
                "desktop-close-to-tray" => toggle_preference(app, false),
                "desktop-prevent-sleep" => toggle_preference(app, true),
                "desktop-exit" => {
                    if let Err(error) = super::super::shutdown::request_exit(app) {
                        app.state::<Controller>().fail(error);
                        show(app);
                    }
                }
                _ => {}
            }
            sync_menu(app);
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                show(tray.app_handle());
            }
        })
        .build(app)
        .map_err(|e| format!("托盘未创建：{e}，关闭窗口将继续退出"))?;
    *app.state::<NativeState>()
        .menu
        .lock()
        .map_err(|_| "托盘菜单不可用")? = Some(Checks { care, close, sleep });
    app.state::<Controller>().tray_ready(true);
    sync_menu(app);
    Ok(())
}
fn install_hook(app: &tauri::AppHandle) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("主窗口不可用")?;
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as HWND;
    let context = Box::into_raw(Box::new(app.clone())) as usize;
    if unsafe { SetWindowSubclass(hwnd, Some(power_callback), SUBCLASS, context) } == 0 {
        unsafe {
            drop(Box::from_raw(context as *mut tauri::AppHandle));
        }
        return Err("系统电源通知未安装".into());
    }
    *app.state::<NativeState>()
        .hook
        .lock()
        .map_err(|_| "电源通知状态不可用")? = Some((hwnd as usize, context));
    app.state::<Controller>().hook_ready(true);
    Ok(())
}
unsafe extern "system" fn power_callback(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    context: usize,
) -> LRESULT {
    // Never unwind into the Windows ABI. The Box belongs to this one subclass and
    // is removed exactly once, either explicit shutdown or WM_NCDESTROY.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app = unsafe { &*(context as *const tauri::AppHandle) };
        if message == WM_POWERBROADCAST {
            match wparam {
                4 => power_event(app, false),
                7 | 18 => power_event(app, true),
                _ => {}
            }
        }
        if message == WM_NCDESTROY {
            unsafe {
                RemoveWindowSubclass(hwnd, Some(power_callback), id);
            }
            let owned = app.try_state::<NativeState>().and_then(|native| {
                native.hook.lock().ok().and_then(|mut hook| {
                    if hook.as_ref().is_some_and(|(_, value)| *value == context) {
                        hook.take()
                    } else {
                        None
                    }
                })
            });
            app.state::<Controller>().hook_ready(false);
            if owned.is_some() {
                unsafe {
                    drop(Box::from_raw(context as *mut tauri::AppHandle));
                }
            }
        }
    }));
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
pub fn execution_state(required: bool) -> bool {
    unsafe {
        SetThreadExecutionState(if required {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        }) != 0
    }
}
pub fn sync_menu(app: &tauri::AppHandle) {
    let Some(native) = app.try_state::<NativeState>() else {
        return;
    };
    let view = app.state::<Controller>().view();
    if let Ok(menu) = native.menu.lock() {
        if let Some(menu) = menu.as_ref() {

            let _ = menu.close.set_checked(view.options.close_to_tray);
            let _ = menu.sleep.set_checked(view.options.prevent_sleep);
        }
    };
    refresh_care_menu(app);
}
fn refresh_care_menu(app:&tauri::AppHandle){
 let native=app.state::<NativeState>();
 if native.care_polling.swap(true,std::sync::atomic::Ordering::SeqCst){return;}
 let app=app.clone();tauri::async_runtime::spawn(async move{
  let owner=app.clone();let result=tauri::async_runtime::spawn_blocking(move||{
   let batch=owner.state::<Batch>();let stores=super::super::caretaker::stores(&owner)?;batch.care_view(&stores)
  }).await;
  let next=app.clone();let _=app.run_on_main_thread(move||{
   let native=next.state::<NativeState>();native.care_polling.store(false,std::sync::atomic::Ordering::SeqCst);
   let check=match result{Ok(Ok(view)) if view.owner.is_some()=>Ok(true),Ok(Ok(view))=>view.runtime_enabled.ok_or_else(||view.read_error.unwrap_or_else(||"Caretaker enabled intent is unavailable".into())),Ok(Err(error))=>Err(error),Err(_)=>Err("Caretaker menu refresh did not finish".into())};
   let error = match native.menu.lock().ok().and_then(|menu| {
       let care = &menu.as_ref()?.care;
       Some(match check {
           Ok(checked) => {
               let _ = care.set_checked(checked);
               let _ = care.set_enabled(true);
               None
           }
           Err(error) => {
               let _ = care.set_enabled(false);
               Some(error)
           }
       })
   }) {
       Some(error) => error,
       None => return,
   };
   let changed = next.state::<Controller>().inner.lock()
       .is_ok_and(|mut state| state.observe_tray_care_error(error));
   if changed {
       let _ = next.emit("desktop-lifecycle-changed", ());
   }
  });
 });
}
pub fn close(app: &tauri::AppHandle) {
    let Some(native) = app.try_state::<NativeState>() else {
        return;
    };
    let owned = native.hook.lock().ok().and_then(|mut hook| hook.take());
    if let Some((hwnd, context)) = owned {
        if unsafe { RemoveWindowSubclass(hwnd as HWND, Some(power_callback), SUBCLASS) } != 0 {
            unsafe {
                drop(Box::from_raw(context as *mut tauri::AppHandle));
            }
        } else if let Ok(mut hook) = native.hook.lock() {
            *hook = Some((hwnd, context));
        }
    }
    let _ = app.remove_tray_by_id(TRAY);
    if let Ok(mut menu) = native.menu.lock() {
        menu.take();
    }
    app.state::<Controller>().tray_ready(false);
    app.state::<Controller>().hook_ready(false);
}
