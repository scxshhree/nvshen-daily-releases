use fs2::FileExt;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

pub struct Lease {
    _file: std::sync::Arc<File>,
    read_life: std::sync::Arc<dispatch_read_life::ReadLife>,
}

pub fn default_root() -> PathBuf {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(root)
            .join("NvshenDaily")
            .join("session-leases-v1");
    }
    std::env::temp_dir().join("nvshen-session-leases-v1")
}

impl Lease {
    pub fn account(root: &Path, account: &str, channel: super::Channel) -> Result<Self, String> {
        Self::acquire(
            root,
            &serde_json::json!(["account", channel.id(), account]).to_string(),
        )
    }
    pub fn role(root: &Path, rid: u32, server: &str) -> Result<Self, String> {
        Self::acquire(root, &serde_json::json!(["role", rid, server]).to_string())
    }
    fn acquire(root: &Path, key: &str) -> Result<Self, String> {
        crate::accounts::no_redirect(root).map_err(|_| "会话占用目录不可用")?;
        fs::create_dir_all(root).map_err(|_| "会话占用目录不可用")?;
        let path = root.join(format!("{:x}.lock", Sha256::digest(key.as_bytes())));
        crate::accounts::no_redirect(&path).map_err(|_| "会话占用文件不可用")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|_| "会话占用文件不可用")?;
        file.try_lock_exclusive()
            .map_err(|_| "该账号或角色正在其他窗口中使用，请先断开原连接")?;
        Ok(Self {
            _file: std::sync::Arc::new(file),
            read_life: dispatch_read_life::ReadLife::acquired(key),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_and_role_locks_are_process_owned_not_stale_file_flags() {
        let folder = tempfile::tempdir().unwrap();
        let lease = Lease::account(folder.path(), "fixture", super::super::Channel::Gjx).unwrap();
        assert!(Lease::account(folder.path(), "fixture", super::super::Channel::Gjx).is_err());
        assert!(Lease::account(folder.path(), "other", super::super::Channel::Gjx).is_ok());
        assert!(Lease::account(folder.path(), "fixture", super::super::Channel::H365).is_ok());
        drop(lease);
        assert!(Lease::account(folder.path(), "fixture", super::super::Channel::Gjx).is_ok());
        let lease = Lease::role(folder.path(), 7, "ns_300").unwrap();
        assert!(Lease::role(folder.path(), 7, "ns_300").is_err());
        assert!(Lease::role(folder.path(), 7, "ns_471").is_ok());
        drop(lease);
        assert!(Lease::role(folder.path(), 7, "ns_300").is_ok());
    }

    #[test]
    fn process_exit_releases_os_lock_without_deleting_or_trusting_lock_files() {
        let folder = tempfile::tempdir().unwrap();
        let lease =
            Lease::account(folder.path(), "fixture-process", super::super::Channel::Gjx).unwrap();
        let run = |blocked: bool| {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "login::lease::tests::subprocess_lease_probe",
                    "--ignored",
                ])
                .env("NVSHEN_TEST_LEASE_ROOT", folder.path())
                .env("NVSHEN_TEST_LEASE_BLOCKED", if blocked { "1" } else { "0" })
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(run(true));
        drop(lease);
        assert!(run(false));
        assert!(
            Lease::account(folder.path(), "fixture-process", super::super::Channel::Gjx).is_ok()
        );
    }

    #[test]
    #[ignore = "launched by process ownership regression"]
    fn subprocess_lease_probe() {
        let root = PathBuf::from(std::env::var_os("NVSHEN_TEST_LEASE_ROOT").unwrap());
        let blocked = std::env::var("NVSHEN_TEST_LEASE_BLOCKED").unwrap() == "1";
        let lease = Lease::account(&root, "fixture-process", super::super::Channel::Gjx);
        assert_eq!(lease.is_err(), blocked);
        // The successful case exits without Drop to exercise OS cleanup after process loss.
        if !blocked {
            std::process::exit(0);
        }
    }
}

#[path = "dispatch_read_lease.rs"]
pub(crate) mod dispatch_read_life;
