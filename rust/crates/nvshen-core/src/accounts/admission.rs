use super::{digest, no_redirect, read_file, Error, LoginAccount, Store, Summary};
#[cfg(all(test, windows))]
use super::document;
use crate::{login::gateway::Role, settings::account_source::Custody};
use fs2::FileExt;
use std::{
    fs::{File, OpenOptions},
    ops::Deref,
    path::PathBuf,
    sync::Arc,
};

#[path = "admission/stonedun_origin.rs"]
pub(crate) mod stonedun_origin;
#[path="admission/festivalclaim_aliases.rs"]
pub(crate) mod festivalclaim_aliases;

// Public rows and opaque source custody never expose decrypted credentials.
struct Origin {
    path: PathBuf,
    revision: String,
    rows: Vec<Summary>,
    role_alias_rows: Vec<Summary>,
    recruit_source: Result<Custody, String>,
}

impl Origin {
    fn recheck(&self) -> Result<(), Error> {
        #[cfg(all(test,windows))] let deep_deadline_r1_account_original=crate::transport::arena235::cost235_test("account.origin.current");
        #[cfg(all(test,windows))] let deep_deadline_r1_account_read=crate::transport::arena235::cost235_test("account.origin.read");
        let raw = read_file(&self.path)?.ok_or(Error::Changed)?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_account_read);
        #[cfg(all(test,windows))] let deep_deadline_r1_account_digest=crate::transport::arena235::cost235_test("account.origin.digest");
        if digest(&raw) != self.revision {
            return Err(Error::Changed);
        }
        // resolve_selected mints this immutable owner only from resolve_batch's
        // fully validated document and the SHA of those same bytes. Every call
        // still physically reads and hashes the whole current file above.
        // The matched original revision fixes that document and its selected summaries.
        Ok(())
    }
}

/// An immutable selection minted from a single original account-library document.
#[derive(Default)]
pub struct BatchSelection {
    origin: Option<Arc<Origin>>,
    accounts: Vec<(Summary, LoginAccount)>,
}

impl BatchSelection {
    pub(super) fn select(
        store: &Store,
        expected: Option<&str>,
        ids: &[String],
    ) -> Result<Self, Error> {
        no_redirect(&store.path)?;
        let path = std::path::absolute(&store.path).map_err(|_| Error::Storage)?;
        no_redirect(&path)?;
        let recruit_source = Custody::capture(&path, super::MAX_BYTES as u64);
        Self::resolve_selected(store, expected, ids, path, recruit_source)
    }

    fn resolve_selected(
        store: &Store,
        expected: Option<&str>,
        ids: &[String],
        path: PathBuf,
        recruit_source: Result<Custody, String>,
    ) -> Result<Self, Error> {
        let (revision, accounts, role_alias_rows) = store.resolve_batch_with_summaries(&path, expected, ids)?;
        Self::from_resolved(path, revision, accounts, role_alias_rows, recruit_source)
    }

    pub(super) fn select_for_role_lookup(
        store: &Store,
        expected: Option<&str>,
        ids: &[String],
    ) -> Result<Self, Error> {
        no_redirect(&store.path)?;
        let path = std::path::absolute(&store.path).map_err(|_| Error::Storage)?;
        no_redirect(&path)?;
        let (revision, accounts, _) = store.resolve_selection(&path, expected, ids, false)?;
        Self::from_resolved(path, revision, accounts, Vec::new(), Err("read-only role lookup".into()))
    }

    fn from_resolved(
        path: PathBuf,
        revision: Option<String>,
        accounts: Vec<(Summary, LoginAccount)>,
        role_alias_rows: Vec<Summary>,
        recruit_source: Result<Custody, String>,
    ) -> Result<Self, Error> {
        let revision = revision.ok_or(Error::Changed)?;
        let rows = accounts.iter().map(|(row, _)| row.clone()).collect();
        // A capture failure fences recruit only; it never changes the original
        // account-operation contract or gets replaced with a later capture.
        let recruit_source = recruit_source.and_then(|source| {
            source.require_revision(&revision)?;
            source.check_current()?;
            Ok(source)
        });
        Ok(Self {
            origin: Some(Arc::new(Origin {
                path,
                revision,
                rows,
                role_alias_rows,
                recruit_source,
            })),
            accounts,
        })
    }

    pub fn recheck(&self) -> Result<(), Error> {
        let Some(origin) = &self.origin else {
            return if self.accounts.is_empty() || cfg!(test) {
                Ok(())
            } else {
                Err(Error::Changed)
            };
        };
        if self.accounts.len() != origin.rows.len()
            || self
                .accounts
                .iter()
                .zip(&origin.rows)
                .any(|((summary, account), original)| {
                    summary != original || !matches_original(account, original)
                })
        {
            return Err(Error::Changed);
        }
        origin.recheck()
    }

    pub fn guard_for(&self, id: &str) -> Result<Option<AccountGuard>, Error> {
        let (summary, login) = self
            .accounts
            .iter()
            .find(|(summary, _)| summary.id == id)
            .ok_or(Error::Missing)?;
        let Some(origin) = &self.origin else {
            return Ok(None);
        };
        let index = origin
            .rows
            .iter()
            .position(|row| row.id == id)
            .ok_or(Error::Changed)?;
        if summary != &origin.rows[index] || !matches_original(login, &origin.rows[index]) {
            return Err(Error::Changed);
        }
        Ok(Some(AccountGuard {
            origin: Arc::clone(origin),
            index,
        }))
    }

    #[cfg(test)]
    pub(crate) fn fixture(accounts: Vec<(Summary, LoginAccount)>) -> Self {
        Self {
            origin: None,
            accounts,
        }
    }
}

impl Deref for BatchSelection {
    type Target = [(Summary, LoginAccount)];

    fn deref(&self) -> &Self::Target {
        &self.accounts
    }
}

#[cfg(test)]
impl std::ops::DerefMut for BatchSelection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.accounts
    }
}

impl IntoIterator for BatchSelection {
    type Item = (Summary, SelectedLogin);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        let origin = self.origin;
        self.accounts
            .into_iter()
            .map(|(summary, login)| {
                let guard = origin.as_ref().map(|origin| AccountGuard {
                    origin: Arc::clone(origin),
                    index: origin
                        .rows
                        .iter()
                        .position(|row| row.id == summary.id)
                        .unwrap_or(usize::MAX),
                });
                (summary, SelectedLogin { login, guard })
            })
            .collect::<Vec<_>>()
            .into_iter()
    }
}

/// The original private login payload paired with its unreplaceable selection owner.
pub struct SelectedLogin {
    login: LoginAccount,
    guard: Option<AccountGuard>,
}

impl SelectedLogin {
    pub(crate) fn recheck(&self) -> Result<(), Error> {
        if let Some(guard) = &self.guard {
            if !matches_original(&self.login, guard.original()?) {
                return Err(Error::Changed);
            }
            guard.recheck()?;
        }
        Ok(())
    }

    pub(crate) fn guard(&self) -> Option<&AccountGuard> {
        self.guard.as_ref()
    }

    pub(crate) fn binding(&self) -> Option<&super::Binding> {
        self.login.binding.as_ref()
    }

    pub(crate) fn identity(&self) -> (&str, crate::login::Channel) {
        (self.login.account.as_str(), self.login.channel)
    }

    pub(crate) fn into_parts(self) -> (LoginAccount, Option<AccountGuard>) {
        (self.login, self.guard)
    }
}

fn matches_original(account: &LoginAccount, row: &Summary) -> bool {
    account.account.as_str() == row.account.as_str()
        && account.channel == row.channel
        && account.binding == row.primary_role
}

/// A non-credential owner of one immutable original selected row.
#[derive(Clone)]
pub struct AccountGuard {
    origin: Arc<Origin>,
    index: usize,
}

impl AccountGuard {
    pub(crate) fn data_directory(&self) -> Result<&std::path::Path, Error> {
        self.recheck()?;
        self.origin.path.parent().ok_or(Error::Storage)
    }

    pub(crate) fn same_saved_row(&self, other: &Self) -> Result<bool, Error> {
        self.recheck()?;
        other.recheck()?;
        Ok(self.origin.path == other.origin.path
            && self.origin.revision == other.origin.revision
            && self.original()? == other.original()?)
    }

    pub(crate) fn saved_id(&self)->Result<&str,Error>{Ok(&self.original()?.id)}
    fn original(&self) -> Result<&Summary, Error> {
        self.origin.rows.get(self.index).ok_or(Error::Changed)
    }

    pub fn recheck(&self) -> Result<(), Error> {
        #[cfg(all(test,windows))]
        let _boss_cost_r3=crate::bossrealm::cost_r3::span("account_guard.recheck.inclusive");

        self.original()?;
        self.origin.recheck()
    }

    /// Known-result custody is tied to the original identity, not the current library.
    pub fn require_original(&self, account: &str, channel: &str, role: &Role) -> Result<(), Error> {
        let original = self.original()?;
        let binding = original.primary_role.as_ref().ok_or(Error::Changed)?;
        if original.account != account
            || original.channel.id() != channel
            || binding.rid != role.rid
            || binding.server_id != role.server_id
            || binding.name != role.name
        {
            return Err(Error::Changed);
        }
        Ok(())
    }

    /// Uses the SAME source capture retained before the original selection.
    pub(crate) fn recruit_source_custody(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<Custody, Error> {
        self.require_original(account, channel, role)?;
        let source = self.origin.recruit_source.as_ref().map_err(|_| Error::Changed)?;
        source.require_revision(&self.origin.revision).map_err(|_| Error::Changed)?;
        if source.path() != self.origin.path {
            return Err(Error::Changed);
        }
        self.recheck()?;
        source.check_current().map_err(|_| Error::Changed)?;
        self.require_original(account, channel, role)?;
        Ok(source.clone())
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.origin, &other.origin) && self.index == other.index
    }

    pub fn send_permit(&self) -> Result<SendPermit, Error> {
        let lock_path = self.origin.path.with_extension("lock");
        no_redirect(&self.origin.path)?;
        no_redirect(&lock_path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|_| Error::Storage)?;
        if !file.metadata().map_err(|_| Error::Storage)?.is_file() {
            return Err(Error::Storage);
        }
        FileExt::try_lock_shared(&file).map_err(|_| Error::Busy)?;
        no_redirect(&lock_path)?;
        self.recheck()?;
        Ok(SendPermit { _file: file })
    }
}

/// Holds only the companion-file shared lock for the bounded frame send.
pub struct SendPermit {
    _file: File,
}

#[cfg(all(test, windows))]
mod tests;

#[cfg(all(test, windows))]
#[path = "admission/custody_tests.rs"]
mod custody_tests;
