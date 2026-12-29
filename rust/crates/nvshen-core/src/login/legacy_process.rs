//! Transitional gate for older frozen clients which cannot participate in shared leases.
fn is_legacy_name(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with("nvshendaily-python") && name.ends_with(".exe")
        || name == "nvshendaily.exe"
        || name == "女神日常.exe"
        || name == "女神转生脱机日常.exe"
        || name.starts_with("女神转生_脱机日常_v") && name.ends_with(".exe")
}

// An in-place update can retain the legacy filename. Exclude only this
// process, so another running client with the same filename still blocks.
fn has_other_legacy(rows: &[(u32, String)], own_pid: u32) -> bool {
    rows.iter()
        .any(|(pid, name)| *pid != own_pid && is_legacy_name(name))
}

pub fn ensure_absent() -> Result<(), String> {
    #[cfg(all(test, windows))]
    let _boss_cost_r3 = crate::bossrealm::cost_r3::span("process.ensure_absent.inclusive");

    #[cfg(all(test, windows))]
    let cost_r4_0 = crate::bossrealm::cost_r3::span("r4.process.full_names");
    let rows = names()?;
    #[cfg(all(test, windows))]
    drop(cost_r4_0);

    #[cfg(all(test, windows))]
    let cost_r4_1 = crate::bossrealm::cost_r3::span("r4.process.classification");
    if has_other_legacy(&rows, std::process::id()) {
        return Err("旧版程序仍在运行，请先退出旧版后再连接新版".into());
    }
    #[cfg(all(test, windows))]
    drop(cost_r4_1);

    Ok(())
}
#[cfg(not(windows))]
fn names() -> Result<Vec<(u32, String)>, String> {
    Ok(vec![])
}
#[cfg(all(windows, target_pointer_width = "64"))]
#[path = "legacy_process_native.rs"]
mod native;
#[cfg(all(windows, target_pointer_width = "64"))]
fn names() -> Result<Vec<(u32, String)>, String> {
    native::names(names_toolhelp)
}
#[cfg(all(windows, not(target_pointer_width = "64")))]
fn names() -> Result<Vec<(u32, String)>, String> {
    names_toolhelp()
}
#[cfg(windows)]
fn names_toolhelp() -> Result<Vec<(u32, String)>, String> {
    #[cfg(all(test, windows))]
    let _cost_r4 = crate::bossrealm::cost_r3::span("r4.process.toolhelp-fallback.inclusive");

    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
    };
    struct Handle(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    // ToolHelp returns process IDs and names without reading process memory.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err("旧版运行状态读取失败，未启动新连接".into());
        }
        let snapshot = Handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot.0, &mut entry) == 0 {
            return if GetLastError() == ERROR_NO_MORE_FILES {
                Ok(vec![])
            } else {
                Err("旧版运行状态读取失败，未启动新连接".into())
            };
        }
        let mut names = vec![];
        loop {
            let length = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            names.push((
                entry.th32ProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..length]),
            ));
            if Process32NextW(snapshot.0, &mut entry) == 0 {
                if GetLastError() != ERROR_NO_MORE_FILES {
                    return Err("旧版运行状态读取失败，未启动新连接".into());
                }
                break;
            }
        }
        Ok(names)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_frozen_clients_are_distinct_from_new_client_and_unrelated_processes() {
        for name in [
            "NvshenDaily-Python-20261031-reconnect.exe",
            "NVSHENDAILY-PYTHON.EXE",
            "NvshenDaily.exe",
            "女神日常.exe",
            "女神转生脱机日常.exe",
            "女神转生_脱机日常_v2.0.exe",
        ] {
            assert!(is_legacy_name(name));
        }
        for name in [
            "nvshen-desktop.exe",
            "python.exe",
            "NvshenDaily-Python-notes.txt",
            "NvshenDaily-update-helper.exe",
            "女神转生_脱机日常_v2.0.zip",
            "notepad.exe",
        ] {
            assert!(!is_legacy_name(name));
        }
    }
    #[test]
    fn in_place_replacement_ignores_only_its_own_legacy_named_process() {
        for legacy in ["NvshenDaily-Python-20261031-reconnect.exe", "NvshenDaily.exe", "女神转生_脱机日常_v2.0.exe"] {
            let mut rows = vec![(71, legacy.into()), (72, "nvshen-desktop.exe".into())];
            assert!(!has_other_legacy(&rows, 71));
            rows.push((73, legacy.to_ascii_uppercase()));
            assert!(has_other_legacy(&rows, 71));
            assert!(has_other_legacy(&rows, 73));
        }
    }
    #[test]
    fn actual_process_inventory_is_readable() {
        let rows = names().unwrap();
        assert!(!cfg!(windows) || rows.iter().any(|(pid, _)| *pid == std::process::id()));
    }
}
