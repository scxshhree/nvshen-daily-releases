//! Opaque custody of the account source captured before resolving a selection.
use super::source_files::{Directory, SourceFile};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn invalid() -> String {
    "Original account-source custody changed; no source was reset".into()
}

struct Held {
    path: PathBuf,
    parent: Directory,
    source: SourceFile,
    maximum: u64,
}

/// Retains native source identity without exposing account bytes or credentials.
#[derive(Clone)]
pub(crate) struct Custody(Arc<Held>);

impl Custody {
    pub(crate) fn capture(path: &Path, maximum: u64) -> Result<Self, String> {
        if !path.is_absolute() || maximum == 0 || maximum == u64::MAX {
            return Err(invalid());
        }
        let parent =
            Directory::capture(path.parent().ok_or_else(invalid)?).map_err(|_| invalid())?;
        let source = SourceFile::capture(path, maximum)
            .map_err(|_| invalid())?
            .ok_or_else(invalid)?;
        let value = Self(Arc::new(Held {
            path: path.into(),
            parent,
            source,
            maximum,
        }));
        value.check_current()?;
        Ok(value)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0.path
    }

    pub(crate) fn sha256(&self) -> &str {
        self.0.source.mark().hash()
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Historical attribution checks retained facts only, never today's source.
    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("account_custody.original.inclusive");

        if !self.0.path.is_absolute()
            || self.0.path.parent() != Some(self.0.parent.path())
            || !self.0.source.mark().bounded(self.0.maximum)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn require_revision(&self, revision: &str) -> Result<(), String> {
        self.check_result_custody()?;
        if self.sha256() != revision {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn check_current(&self) -> Result<(), String> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("account_custody.current.inclusive");

        self.check_result_custody()?;
        super::source_files::recheck_account_source235(&self.0.parent,&self.0.source).map_err(|_|invalid())?;
        self.check_result_custody()
    }
}

#[cfg(all(test,windows))]
mod leaf235_tests {
    use super::*;
    use std::fs;
    struct Reset;
    impl Drop for Reset {fn drop(&mut self){crate::settings::source_files::clear_midset223();}}
    #[test]
    fn account235_leaf_current_retains_full_bytes_identity_revision_and_historical_custody() {
        let root=tempfile::tempdir().unwrap();let path=root.path().join("accounts.protected");fs::write(&path,b"original account ciphertext").unwrap();
        let custody=Custody::capture(&path,1024).unwrap();let hash=custody.sha256().to_owned();
        custody.check_current().unwrap();custody.require_revision(&hash).unwrap();
        assert_eq!(fs::read(&path).unwrap(),b"original account ciphertext");
        let old=path.with_extension("retained-account");fs::rename(&path,&old).unwrap();fs::write(&path,b"original account ciphertext").unwrap();
        assert_eq!(custody.check_current().unwrap_err(),invalid());
        custody.check_result_custody().unwrap();custody.require_revision(&hash).unwrap();
        assert_eq!(fs::read(&path).unwrap(),fs::read(old).unwrap());
    }
    #[test]
    fn account235_leaf_parent_replacement_after_byte_check_requires_original_final_directory() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("accounts");fs::create_dir(&parent).unwrap();
        let path=parent.join("accounts.protected");fs::write(&path,b"same ciphertext").unwrap();
        let custody=Custody::capture(&path,1024).unwrap();let retained=root.path().join("original-parent");
        let moved=root.path().join("held-account");let target=parent.clone();let path_read=path.clone();let retained_read=retained.clone();
        let fired=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let flag=fired.clone();
        let _reset=Reset;
        crate::settings::source_files::install_midset223(Box::new(move |_,name| {
            if name=="account-source"&&!flag.swap(true,std::sync::atomic::Ordering::SeqCst) {
                fs::rename(&path,&moved).unwrap();fs::rename(&target,&retained).unwrap();
                fs::rename(&moved,retained.join("accounts.protected")).unwrap();fs::create_dir(&target).unwrap();
                fs::write(target.join("accounts.protected"),b"same ciphertext").unwrap();
            }
        }));
        assert_eq!(custody.check_current().unwrap_err(),invalid());assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(fs::read(path_read).unwrap(),fs::read(retained_read.join("accounts.protected")).unwrap());custody.check_result_custody().unwrap();
    }
    #[test]
    fn account235_leaf_reparse_to_retained_same_ciphertext_still_refuses() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("accounts");fs::create_dir(&parent).unwrap();
        let path=parent.join("accounts.protected");fs::write(&path,b"same ciphertext").unwrap();let custody=Custody::capture(&path,1024).unwrap();
        let moved=root.path().join("original-accounts");let item=root.path().join("held-account");fs::rename(&path,&item).unwrap();
        fs::rename(&parent,&moved).unwrap();fs::rename(&item,moved.join("accounts.protected")).unwrap();
        let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"]).arg(&parent).arg(&moved).output().unwrap();assert!(output.status.success());
        let result=custody.check_current();fs::remove_dir(&parent).unwrap();assert_eq!(result.unwrap_err(),invalid());
        assert_eq!(fs::read(moved.join("accounts.protected")).unwrap(),b"same ciphertext");custody.check_result_custody().unwrap();
    }
}
