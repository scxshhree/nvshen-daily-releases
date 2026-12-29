use super::*;
use crate::{
    accounts::{Binding, EditAccount, NewAccount, Snapshot},
    login::Channel,
};
use std::path::Path;

struct Fixture {
    folder: tempfile::TempDir,
    store: Store,
    saved: Snapshot,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("source").join("accounts.json"));
        let mut account = NewAccount::temporary(
            "accounts62-original".into(),
            "accounts62-private-secret".into(),
            Channel::Gjx,
        );
        account.binding = Some(Binding {
            rid: 62,
            server_id: "ns_300".into(),
            name: "Original Sixty Two".into(),
        });
        let saved = store.add(None, account).unwrap();
        Self {
            folder,
            store,
            saved,
        }
    }

    fn ids(&self) -> Vec<String> {
        vec![self.saved.accounts[0].id.clone()]
    }

    fn role(&self) -> Role {
        let binding = self.saved.accounts[0].primary_role.as_ref().unwrap();
        Role {
            rid: binding.rid,
            server_id: binding.server_id.clone(),
            name: binding.name.clone(),
            level: 50,
        }
    }

    fn select(&self) -> BatchSelection {
        self.store
            .select_batch(self.saved.revision.as_deref(), &self.ids())
            .unwrap()
    }

    fn guard(&self, selected: &BatchSelection) -> AccountGuard {
        selected
            .guard_for(&self.saved.accounts[0].id)
            .unwrap()
            .unwrap()
    }

    fn custody(&self, guard: &AccountGuard) -> Result<Custody, Error> {
        guard.recruit_source_custody(
            &self.saved.accounts[0].account,
            Channel::Gjx.id(),
            &self.role(),
        )
    }

    fn replace_file(&self) -> (PathBuf, Vec<u8>) {
        let retained = self.store.path.with_file_name("accounts-retained.json");
        let raw = std::fs::read(&self.store.path).unwrap();
        std::fs::rename(&self.store.path, &retained).unwrap();
        std::fs::write(&self.store.path, &raw).unwrap();
        (retained, raw)
    }

    fn replace_parent(&self) -> (PathBuf, Vec<u8>) {
        let parent = self.store.path.parent().unwrap();
        let retained = self.folder.path().join("retained-source");
        let raw = std::fs::read(&self.store.path).unwrap();
        // Windows requires moving the held child out before its parent can move.
        let held_child = self.folder.path().join("held-original-account.json");
        std::fs::rename(&self.store.path, &held_child).unwrap();
        std::fs::rename(parent, &retained).unwrap();
        std::fs::rename(&held_child, retained.join("accounts.json")).unwrap();
        std::fs::create_dir(parent).unwrap();
        std::fs::write(&self.store.path, &raw).unwrap();
        (retained.join("accounts.json"), raw)
    }

    fn assert_evidence(&self, retained: &Path, raw: &[u8]) {
        assert_eq!(std::fs::read(&self.store.path).unwrap(), raw);
        assert_eq!(std::fs::read(retained).unwrap(), raw);
    }
}

#[test]
fn accounts62_unchanged_selection_reuses_one_retained_capture_and_owner() {
    let fixture = Fixture::new();
    let before = std::fs::read(&fixture.store.path).unwrap();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let original = selected
        .origin
        .as_ref()
        .unwrap()
        .recruit_source
        .as_ref()
        .unwrap();
    let first = fixture.custody(&guard).unwrap();
    let second = fixture.custody(&guard.clone()).unwrap();
    assert!(first.same(original));
    assert!(first.same(&first.clone()));
    assert!(first.same(&second));
    assert_eq!(first.path(), fixture.store.path);
    assert_eq!(first.sha256(), fixture.saved.revision.as_deref().unwrap());
    first.check_current().unwrap();
    first.check_result_custody().unwrap();
    let another = fixture.select();
    let another_guard = fixture.guard(&another);
    assert!(!guard.same(&another_guard));
    assert!(!first.same(&fixture.custody(&another_guard).unwrap()));
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), before);
}

#[test]
fn accounts62_equal_file_replacement_after_selection_before_access_is_refused() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let (retained, raw) = fixture.replace_file();
    // Existing hash-only account operations retain their original behavior.
    selected.recheck().unwrap();
    guard.recheck().unwrap();
    assert!(matches!(fixture.custody(&guard), Err(Error::Changed)));
    guard
        .require_original(
            &fixture.saved.accounts[0].account,
            Channel::Gjx.id(),
            &fixture.role(),
        )
        .unwrap();
    assert!(guard.same(&fixture.guard(&selected)));
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_reward_aliases_reject_equal_file_replacement_without_losing_original_role() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let aliases = guard
        .reward_role_aliases(
            &fixture.saved.accounts[0].account,
            Channel::Gjx.id(),
            &fixture.role(),
        )
        .unwrap();
    let original = aliases.identities().unwrap().clone();
    aliases.current().unwrap();

    let (retained, raw) = fixture.replace_file();
    guard.recheck().unwrap();
    assert!(aliases.current().is_err());
    assert_eq!(aliases.identities().unwrap(), &original);
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_equal_parent_replacement_after_selection_before_access_is_refused() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let (retained, raw) = fixture.replace_parent();
    selected.recheck().unwrap();
    guard.recheck().unwrap();
    assert!(matches!(fixture.custody(&guard), Err(Error::Changed)));
    assert!(guard.same(&fixture.guard(&selected)));
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_retained_file_custody_attributes_history_without_reloading_current() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let custody = fixture.custody(&guard).unwrap();
    let marker = guard
        .stonedun_source_marker(
            &fixture.saved.accounts[0].account,
            Channel::Gjx.id(),
            &fixture.role(),
        )
        .unwrap();
    let (retained, raw) = fixture.replace_file();
    assert!(custody.check_current().is_err());
    assert!(matches!(fixture.custody(&guard), Err(Error::Changed)));
    custody.check_result_custody().unwrap();
    marker
        .check_result_custody(
            &guard,
            &fixture.saved.accounts[0].account,
            Channel::Gjx.id(),
            &fixture.role(),
        )
        .unwrap();
    assert!(custody.same(&custody.clone()));
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_retained_parent_custody_keeps_history_after_current_directory_replacement() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let custody = fixture.custody(&guard).unwrap();
    let (retained, raw) = fixture.replace_parent();
    assert!(custody.check_current().is_err());
    assert!(matches!(fixture.custody(&guard), Err(Error::Changed)));
    custody.check_result_custody().unwrap();
    guard
        .require_original(
            &fixture.saved.accounts[0].account,
            Channel::Gjx.id(),
            &fixture.role(),
        )
        .unwrap();
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_missing_capture_is_cached_across_successful_resolution_and_later_reads() {
    let fixture = Fixture::new();
    let retained = fixture
        .store
        .path
        .with_file_name("accounts-before-capture.json");
    let raw = std::fs::read(&fixture.store.path).unwrap();
    std::fs::rename(&fixture.store.path, &retained).unwrap();
    let captured = Custody::capture(&fixture.store.path, super::super::MAX_BYTES as u64);
    assert!(captured.is_err());
    let original_error = captured.as_ref().err().unwrap().clone();
    std::fs::write(&fixture.store.path, &raw).unwrap();
    // Resume the same production selection phase with its original failed capture.
    let selected = BatchSelection::resolve_selected(
        &fixture.store,
        fixture.saved.revision.as_deref(),
        &fixture.ids(),
        fixture.store.path.clone(),
        captured,
    )
    .unwrap();
    let guard = fixture.guard(&selected);
    selected.recheck().unwrap();
    guard.send_permit().unwrap();
    assert!(Custody::capture(&fixture.store.path, super::super::MAX_BYTES as u64).is_ok());
    assert!(matches!(fixture.custody(&guard), Err(Error::Changed)));
    assert!(matches!(
        fixture.custody(&guard.clone()),
        Err(Error::Changed)
    ));
    assert_eq!(
        selected
            .origin
            .as_ref()
            .unwrap()
            .recruit_source
            .as_ref()
            .err(),
        Some(&original_error),
    );
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_capture_revision_must_match_the_exact_resolved_document() {
    let fixture = Fixture::new();
    let captured = Custody::capture(&fixture.store.path, super::super::MAX_BYTES as u64);
    assert!(captured.is_ok());
    let row = &fixture.saved.accounts[0];
    let changed = fixture
        .store
        .edit(
            fixture.saved.revision.as_deref(),
            &row.id,
            EditAccount {
                account: row.account.clone(),
                channel: row.channel,
                note: "changed after initial capture".into(),
                enabled: true,
                password: None,
                clear_binding: false,
            },
        )
        .unwrap();
    let current = std::fs::read(&fixture.store.path).unwrap();
    let selected = BatchSelection::resolve_selected(
        &fixture.store,
        changed.revision.as_deref(),
        &fixture.ids(),
        fixture.store.path.clone(),
        captured,
    )
    .unwrap();
    selected.recheck().unwrap();
    let guard = fixture.guard(&selected);
    assert!(selected.origin.as_ref().unwrap().recruit_source.is_err());
    assert!(matches!(fixture.custody(&guard), Err(Error::Changed)));
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), current);
}

#[test]
fn accounts62_publication_recheck_rejects_equal_bytes_replaced_after_initial_capture() {
    let fixture = Fixture::new();
    let captured = Custody::capture(&fixture.store.path, super::super::MAX_BYTES as u64);
    assert!(captured.is_ok());
    let (retained, raw) = fixture.replace_file();
    let selected = BatchSelection::resolve_selected(
        &fixture.store,
        fixture.saved.revision.as_deref(),
        &fixture.ids(),
        fixture.store.path.clone(),
        captured,
    )
    .unwrap();
    selected.recheck().unwrap();
    assert!(selected.origin.as_ref().unwrap().recruit_source.is_err());
    assert!(matches!(
        fixture.custody(&fixture.guard(&selected)),
        Err(Error::Changed)
    ));
    fixture.assert_evidence(&retained, &raw);
}

#[test]
fn accounts62_accessor_checks_original_account_channel_and_all_role_identity_fields() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let row = &fixture.saved.accounts[0];
    let role = fixture.role();
    for wrong in [
        Role {
            rid: role.rid + 1,
            ..role.clone()
        },
        Role {
            server_id: "ns_301".into(),
            ..role.clone()
        },
        Role {
            name: "Another role".into(),
            ..role.clone()
        },
    ] {
        assert!(matches!(
            guard.recruit_source_custody(&row.account, Channel::Gjx.id(), &wrong),
            Err(Error::Changed),
        ));
    }
    assert!(matches!(
        guard.recruit_source_custody("another-account", Channel::Gjx.id(), &role),
        Err(Error::Changed),
    ));
    assert!(matches!(
        guard.recruit_source_custody(&row.account, Channel::H365.id(), &role),
        Err(Error::Changed),
    ));
    let custody = guard
        .recruit_source_custody(
            &row.account,
            Channel::Gjx.id(),
            &Role {
                level: role.level + 1,
                ..role
            },
        )
        .unwrap();
    assert!(custody.same(&fixture.custody(&guard).unwrap()));
}

#[test]
fn accounts62_corrupt_current_source_refuses_new_access_without_destroying_retained_facts() {
    let fixture = Fixture::new();
    let selected = fixture.select();
    let guard = fixture.guard(&selected);
    let custody = fixture.custody(&guard).unwrap();
    std::fs::write(&fixture.store.path, b"corrupt-current-source").unwrap();
    assert!(custody.check_current().is_err());
    assert!(fixture.custody(&guard).is_err());
    custody.check_result_custody().unwrap();
    guard
        .require_original(
            &fixture.saved.accounts[0].account,
            Channel::Gjx.id(),
            &fixture.role(),
        )
        .unwrap();
    assert_eq!(
        std::fs::read(&fixture.store.path).unwrap(),
        b"corrupt-current-source"
    );
}
