#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn update_error(message: &str) -> ! {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Nvshen Daily".encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
    std::process::exit(1);
}

fn main() {
    #[cfg(windows)]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref() == Some(std::ffi::OsStr::new("--tauri-release-selfcheck")) {
            let passed = match (args.next(), args.next(), args.next()) {
                (Some(report), Some(nonce), None) if !cfg!(debug_assertions) && !tauri::is_dev() => {
                    let context: tauri::Context<tauri::Wry> = tauri::generate_context!();
                    nonce.to_str().is_some_and(|nonce| nvshen_core::updater::release_selfcheck(
                        std::path::Path::new(&report), nonce, &context.config().identifier,
                    ).is_ok())
                }
                _ => false,
            };
            std::process::exit(if passed { 0 } else { 1 });
        }
    }
    if let Some(code) = nvshen_core::updater::run_cli_mode(std::env::args_os()) {
        #[cfg(windows)]
        if code != 0 && std::env::args_os().nth(1).is_some_and(|arg| arg == "--recover-tauri-update") {
            update_error("Interrupted update recovery stopped. The backup was kept; restart the application to try again.");
        }
        std::process::exit(code);
    }
    #[cfg(windows)]
    {
        use nvshen_core::updater::{finish_interrupted_replacement, StartupRecovery};
        match finish_interrupted_replacement() {
            Ok(StartupRecovery::Continue) => {}
            Ok(StartupRecovery::RestoreStarted) => std::process::exit(0),
            Ok(StartupRecovery::LegacyUncommitted) => std::process::exit(1),
            Err(error) => update_error(&error),
        }
    }
    nvshen_desktop_lib::run();
}
