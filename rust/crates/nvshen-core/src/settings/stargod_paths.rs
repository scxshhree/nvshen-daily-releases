//! Child of settings; protected settings path never becomes a JS argument.
use super::*;

const RULE_LEAF: &str = "stargod_equipment_cfg.json";

#[derive(Clone)]
pub(crate) struct RuleSource {
    directory: source_files::Directory,
    legacy_copy: Option<source_files::SourceFile>,
}

impl RuleSource {
    pub(crate) fn capture(path: &Path) -> Result<Self> {
        let invalid = || crate::stargod::Error::Rules.to_string();
        let directory = source_files::Directory::capture(path).map_err(|_| invalid())?;
        let legacy_copy = source_files::SourceFile::capture(&path.join(RULE_LEAF), 1024 * 1024)
            .map_err(|_| invalid())?;
        // Packaged and transferred workspaces need no writable copy of the bundled rules.
        if legacy_copy.as_ref().is_some_and(|file|
            file.raw() != include_bytes!("../stargod/rules.json"))
        {
            return Err(invalid());
        }
        let source = Self { directory, legacy_copy };
        source.check_current()?;
        Ok(source)
    }

    pub(crate) fn check_current(&self) -> Result<()> {
        let check = || {
            self.directory.recheck()?;
            source_files::recheck_file(
                &self.directory.path().join(RULE_LEAF), self.legacy_copy.as_ref(),
            )?;
            self.directory.recheck()
        };
        check().map_err(|_| crate::stargod::Error::Custody.to_string())
    }
}

impl Store {
    pub(crate) fn stargod_source_custody(
        &self,
        expected: Option<&str>,
    ) -> Result<account_source::Custody> {
        let snapshot = self.snapshot()?;
        if snapshot.revision.as_deref() != expected {
            return Err("星神穿戴原设置已变化".into());
        }
        let revision = expected.ok_or("星神穿戴需要原始已保存设置")?;
        let custody = account_source::Custody::capture(&self.path, MAX_BYTES as u64)?;
        custody.require_revision(revision)?;
        custody.check_current()?;
        Ok(custody)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stargod_rule_source_retains_absence_and_refuses_unrecognized_copy() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(RULE_LEAF);
        let original = RuleSource::capture(root.path()).unwrap();
        assert!(!path.exists());
        fs::write(&path, b"{}").unwrap();
        assert!(original.check_current().is_err());
        assert!(RuleSource::capture(root.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{}");
    }

    #[test]
    fn stargod_rule_source_refuses_equal_byte_legacy_copy_replacement() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(RULE_LEAF);
        let bundled = include_bytes!("../stargod/rules.json");
        fs::write(&path, bundled).unwrap();
        let original = RuleSource::capture(root.path()).unwrap();
        original.check_current().unwrap();
        fs::rename(&path, root.path().join("retained.json")).unwrap();
        fs::write(&path, bundled).unwrap();
        assert!(original.check_current().is_err());
        RuleSource::capture(root.path()).unwrap();
    }
}
