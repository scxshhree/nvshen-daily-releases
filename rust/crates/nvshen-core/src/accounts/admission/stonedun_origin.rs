//! Immutable original account-library marker, never credentials or a send permit.
use super::{AccountGuard, Error, Role};
use std::{fmt, path::{Path, PathBuf}};

#[derive(Clone)]
pub(crate) struct AccountSourceMarker {
    owner: AccountGuard,
    path: PathBuf,
    sha256: String,
}

impl fmt::Debug for AccountSourceMarker {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_struct("AccountSourceMarker")
            .field("path", &self.path)
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}

impl AccountGuard {
    pub(crate) fn stonedun_source_marker(
        &self, account: &str, channel: &str, role: &Role,
    ) -> Result<AccountSourceMarker, Error> {
        self.require_original(account, channel, role)?;
        self.recheck()?;
        let marker = AccountSourceMarker {
            owner: self.clone(),
            path: self.origin.path.clone(),
            sha256: self.origin.revision.clone(),
        };
        marker.check_current(self, account, channel, role)?;
        Ok(marker)
    }
}

impl AccountSourceMarker {
    pub(crate) fn path(&self) -> &Path { &self.path }
    pub(crate) fn sha256(&self) -> &str { &self.sha256 }

    pub(crate) fn check_result_custody(
        &self, owner: &AccountGuard, account: &str, channel: &str, role: &Role,
    ) -> Result<(), Error> {
        if !self.owner.same(owner)
            || self.path != self.owner.origin.path
            || self.sha256 != self.owner.origin.revision
            || !self.path.is_absolute()
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|value|
                value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
        {
            return Err(Error::Changed);
        }
        self.owner.require_original(account, channel, role)?;
        owner.require_original(account, channel, role)
    }

    pub(crate) fn check_current(
        &self, owner: &AccountGuard, account: &str, channel: &str, role: &Role,
    ) -> Result<(), Error> {
        self.check_result_custody(owner, account, channel, role)?;
        owner.recheck()?;
        self.check_result_custody(owner, account, channel, role)
    }
}
