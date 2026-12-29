use super::*;
use crate::{
    accounts::{Binding, EditAccount, NewAccount, Snapshot},
    login::Channel,
};
use std::{path::Path, sync::mpsc};
use zeroize::Zeroizing;

struct Fixture {
    folder: tempfile::TempDir,
    store: Store,
    saved: Snapshot,
}

impl Fixture {
    fn new(count: usize) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("accounts.json"));
        let mut saved = store.snapshot().unwrap();
        for index in 0..count {
            let mut account = NewAccount::temporary(
                format!("accounts30-{index}"),
                format!("accounts30-secret-{index}"),
                Channel::Gjx,
            );
            account.binding = Some(Binding {
                rid: 30 + index as u32,
                server_id: "ns_300".into(),
                name: format!("Accounts Thirty {index}"),
            });
            saved = store.add(saved.revision.as_deref(), account).unwrap();
        }
        Self {
            folder,
            store,
            saved,
        }
    }

    fn ids(&self) -> Vec<String> {
        self.saved
            .accounts
            .iter()
            .map(|row| row.id.clone())
            .collect()
    }

    fn select(&self) -> BatchSelection {
        self.store
            .select_batch(self.saved.revision.as_deref(), &self.ids())
            .unwrap()
    }

    fn guard(&self) -> AccountGuard {
        self.select()
            .guard_for(&self.saved.accounts[0].id)
            .unwrap()
            .unwrap()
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

    fn edit(&self) -> EditAccount {
        let row = &self.saved.accounts[0];
        EditAccount {
            account: row.account.clone(),
            channel: row.channel,
            note: row.note.clone(),
            enabled: row.enabled,
            password: None,
            clear_binding: false,
        }
    }
}

#[test]
fn accounts30_sealed_selection_preserves_original_payload_and_absolute_source() {
    let fixture = Fixture::new(2);
    let before = std::fs::read(&fixture.store.path).unwrap();
    let selected = fixture.select();
    selected.recheck().unwrap();
    assert_eq!(selected.len(), 2);
    assert!(selected.origin.as_ref().unwrap().path.is_absolute());
    assert_eq!(selected.origin.as_ref().unwrap().path, fixture.store.path);
    let guards: Vec<_> = fixture
        .ids()
        .iter()
        .map(|id| selected.guard_for(id).unwrap().unwrap())
        .collect();
    assert!(!guards[0].same(&guards[1]));
    for (index, (summary, login)) in selected.into_iter().enumerate() {
        login.recheck().unwrap();
        assert!(login.guard().unwrap().same(&guards[index]));
        let (payload, retained) = login.into_parts();
        assert!(retained.unwrap().same(&guards[index]));
        assert_eq!(summary.id, fixture.saved.accounts[index].id);
        assert_eq!(payload.account.as_str(), format!("accounts30-{index}"));
        assert_eq!(
            payload.password.as_str(),
            format!("accounts30-secret-{index}")
        );
        assert_eq!(payload.channel, Channel::Gjx);
        assert_eq!(payload.binding, summary.primary_role);
    }
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), before);
}

#[test]
fn accounts30_owners_are_not_replaced_by_equal_values_or_another_source() {
    let fixture = Fixture::new(1);
    let one = fixture.guard();
    assert!(one.same(&one.clone()));
    let independent = fixture.guard();
    assert!(!one.same(&independent));
    let other_path = fixture.folder.path().join("equal-accounts.json");
    std::fs::copy(&fixture.store.path, &other_path).unwrap();
    let other_store = Store::new(other_path);
    let other = other_store
        .select_batch(fixture.saved.revision.as_deref(), &fixture.ids())
        .unwrap()
        .guard_for(&fixture.saved.accounts[0].id)
        .unwrap()
        .unwrap();
    assert!(!one.same(&other));
    let mut edit = fixture.edit();
    edit.note = "only original source changes".into();
    fixture
        .store
        .edit(
            fixture.saved.revision.as_deref(),
            &fixture.saved.accounts[0].id,
            edit,
        )
        .unwrap();
    assert_eq!(one.recheck(), Err(Error::Changed));
    other.recheck().unwrap();
}

#[test]
fn accounts30_immutable_binding_check_does_not_read_missing_or_corrupt_current_source() {
    let fixture = Fixture::new(1);
    let guard = fixture.guard();
    let original = &fixture.saved.accounts[0];
    let role = fixture.role();
    guard
        .require_original(&original.account, original.channel.id(), &role)
        .unwrap();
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
            name: "Changed role".into(),
            ..role.clone()
        },
    ] {
        assert_eq!(
            guard.require_original(&original.account, original.channel.id(), &wrong),
            Err(Error::Changed)
        );
    }
    assert_eq!(
        guard.require_original("foreign-account", original.channel.id(), &role),
        Err(Error::Changed)
    );
    assert_eq!(
        guard.require_original(&original.account, Channel::H365.id(), &role),
        Err(Error::Changed)
    );
    std::fs::write(&fixture.store.path, b"not-json").unwrap();
    assert!(guard.recheck().is_err());
    guard
        .require_original(&original.account, original.channel.id(), &role)
        .unwrap();
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), b"not-json");
    std::fs::remove_file(&fixture.store.path).unwrap();
    assert_eq!(guard.recheck(), Err(Error::Changed));
    guard
        .require_original(
            &original.account,
            original.channel.id(),
            &Role {
                level: role.level + 1,
                ..role
            },
        )
        .unwrap();
    assert!(!fixture.store.path.exists());
}

#[test]
fn accounts30_empty_default_has_no_origin_and_cannot_supply_any_account_guard() {
    let empty = BatchSelection::default();
    assert!(empty.is_empty());
    empty.recheck().unwrap();
    assert!(matches!(empty.guard_for("missing"), Err(Error::Missing)));
    assert_eq!(empty.into_iter().count(), 0);
}

#[test]
fn accounts30_full_selection_rejects_bad_last_role_or_password_before_admission() {
    for bad in [
        "unbound",
        "disabled",
        "missing-password",
        "bad-password",
        "duplicate-role",
    ] {
        let fixture = Fixture::new(2);
        let raw = std::fs::read(&fixture.store.path).unwrap();
        let mut current = document(Some(&raw)).unwrap();
        match bad {
            "unbound" => current.accounts[1].primary_role = None,
            "disabled" => current.accounts[1].enabled = false,
            "missing-password" => current.accounts[1].has_password = false,
            "bad-password" => current.accounts[1].password_protected = "dpapi-user-v1:AA==".into(),
            "duplicate-role" => {
                current.accounts[1].primary_role = current.accounts[0].primary_role.clone()
            }
            _ => unreachable!(),
        }
        let changed = serde_json::to_vec(&current).unwrap();
        std::fs::write(&fixture.store.path, &changed).unwrap();
        let expected = digest(&changed);
        assert!(fixture
            .store
            .select_batch(Some(&expected), &fixture.ids())
            .is_err());
        assert_eq!(std::fs::read(&fixture.store.path).unwrap(), changed);
    }
    let fixture = Fixture::new(2);
    for ids in [
        vec![],
        vec![fixture.ids()[0].clone(), fixture.ids()[0].clone()],
        vec![fixture.ids()[0].clone(), "missing-last".into()],
    ] {
        assert!(fixture
            .store
            .select_batch(fixture.saved.revision.as_deref(), &ids)
            .is_err());
    }
    assert!(matches!(
        fixture.store.select_batch(None, &fixture.ids()),
        Err(Error::Changed)
    ));
}

#[test]
fn accounts30_every_supported_account_edit_invalidates_the_original_whole_library() {
    for operation in [
        "rename",
        "disable",
        "delete",
        "rebind",
        "clear-binding",
        "password",
        "channel",
        "note",
        "unrelated-note",
        "unrelated-add",
    ] {
        let fixture = Fixture::new(2);
        let selected = fixture.select();
        let guard = selected
            .guard_for(&fixture.saved.accounts[0].id)
            .unwrap()
            .unwrap();
        let original = &fixture.saved.accounts[0];
        let expected = fixture.saved.revision.as_deref();
        let mut edit = fixture.edit();
        match operation {
            "delete" => {
                fixture.store.remove(expected, &original.id).unwrap();
            }
            "rebind" => {
                fixture
                    .store
                    .bind(
                        expected,
                        &original.id,
                        &original.account,
                        original.channel,
                        Binding {
                            rid: 99,
                            server_id: "ns_301".into(),
                            name: "Rebound".into(),
                        },
                    )
                    .unwrap();
            }
            "unrelated-add" => {
                fixture
                    .store
                    .add(
                        expected,
                        NewAccount::temporary(
                            "accounts30-unrelated".into(),
                            "unrelated-secret".into(),
                            Channel::Gjx,
                        ),
                    )
                    .unwrap();
            }
            "unrelated-note" => {
                let other = &fixture.saved.accounts[1];
                fixture
                    .store
                    .edit(
                        expected,
                        &other.id,
                        EditAccount {
                            account: other.account.clone(),
                            channel: other.channel,
                            note: "unrelated row".into(),
                            enabled: true,
                            password: None,
                            clear_binding: false,
                        },
                    )
                    .unwrap();
            }
            _ => {
                match operation {
                    "rename" => {
                        edit.account = "accounts30-renamed".into();
                        edit.password = Some(Zeroizing::new("replacement-secret".into()));
                    }
                    "disable" => edit.enabled = false,
                    "clear-binding" => edit.clear_binding = true,
                    "password" => edit.password = Some(Zeroizing::new("replacement-secret".into())),
                    "channel" => {
                        edit.channel = Channel::H365;
                        edit.password = Some(Zeroizing::new("replacement-secret".into()));
                    }
                    "note" => edit.note = "same row".into(),
                    _ => unreachable!(),
                }
                fixture.store.edit(expected, &original.id, edit).unwrap();
            }
        }
        assert_eq!(selected.recheck(), Err(Error::Changed), "{operation}");
        assert_eq!(guard.recheck(), Err(Error::Changed), "{operation}");
        assert!(
            matches!(guard.send_permit(), Err(Error::Changed)),
            "{operation}"
        );
        guard
            .require_original(&original.account, original.channel.id(), &fixture.role())
            .unwrap();
        for (_, login) in selected {
            assert_eq!(login.recheck(), Err(Error::Changed), "{operation}");
        }
    }
}

#[test]
fn accounts30_missing_or_corrupt_original_stays_unchanged_on_new_work_refusal() {
    for raw in [None, Some(b"corrupt".as_slice())] {
        let fixture = Fixture::new(1);
        let selected = fixture.select();
        let guard = selected
            .guard_for(&fixture.saved.accounts[0].id)
            .unwrap()
            .unwrap();
        if let Some(raw) = raw {
            std::fs::write(&fixture.store.path, raw).unwrap();
        } else {
            std::fs::remove_file(&fixture.store.path).unwrap();
        }
        assert!(selected.recheck().is_err());
        assert!(guard.recheck().is_err());
        assert!(guard.send_permit().is_err());
        assert_eq!(std::fs::read(&fixture.store.path).ok().as_deref(), raw);
    }
}

fn junction(link: &Path, target: &Path) {
    let result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/j"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "temporary accounts junction setup failed"
    );
}

#[test]
fn accounts30_redirected_original_parent_is_not_replaced_by_equal_source_bytes() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("source");
    let store = Store::new(source.join("accounts.json"));
    let mut account = NewAccount::temporary(
        "accounts30-junction".into(),
        "accounts30-junction-secret".into(),
        Channel::Gjx,
    );
    account.binding = Some(Binding {
        rid: 30,
        server_id: "ns_300".into(),
        name: "Original source".into(),
    });
    let saved = store.add(None, account).unwrap();
    let id = saved.accounts[0].id.clone();
    let selected = store
        .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
        .unwrap();
    let guard = selected.guard_for(&id).unwrap().unwrap();
    let moved = folder.path().join("retained");
    assert!(source.starts_with(folder.path()));
    assert!(moved.starts_with(folder.path()));
    // Move the held child first so Windows can move its original parent.
    let held_child = folder.path().join("held-original-account.json");
    std::fs::rename(&store.path, &held_child).unwrap();
    std::fs::rename(&source, &moved).unwrap();
    std::fs::rename(&held_child, moved.join("accounts.json")).unwrap();
    junction(&source, &moved);
    assert_eq!(guard.recheck(), Err(Error::Redirect));
    assert_eq!(selected.recheck(), Err(Error::Redirect));
    assert!(matches!(guard.send_permit(), Err(Error::Redirect)));
    assert!(matches!(
        store.select_batch(saved.revision.as_deref(), std::slice::from_ref(&id)),
        Err(Error::Redirect)
    ));
    guard
        .require_original(
            &saved.accounts[0].account,
            Channel::Gjx.id(),
            &Role {
                rid: 30,
                server_id: "ns_300".into(),
                name: "Original source".into(),
                level: 50,
            },
        )
        .unwrap();
    std::fs::remove_dir(&source).unwrap();
}

#[test]
fn accounts30_shared_permit_blocks_actual_store_update_until_cross_thread_drop() {
    let fixture = Fixture::new(1);
    let guard = fixture.guard();
    let permit = guard.send_permit().unwrap();
    let second = guard.send_permit().unwrap();
    let before = std::fs::read(&fixture.store.path).unwrap();
    let (held, holding) = mpsc::sync_channel(0);
    let (release, released) = mpsc::sync_channel(0);
    let worker = std::thread::spawn(move || {
        let permit = permit;
        held.send(()).unwrap();
        released.recv().unwrap();
        drop(permit);
    });
    holding.recv().unwrap();
    let mut edit = fixture.edit();
    edit.note = "after frame send".into();
    assert_eq!(
        fixture
            .store
            .edit(
                fixture.saved.revision.as_deref(),
                &fixture.saved.accounts[0].id,
                edit,
            )
            .unwrap_err(),
        Error::Busy
    );
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), before);
    release.send(()).unwrap();
    worker.join().unwrap();
    let mut edit = fixture.edit();
    edit.note = "second reader still holds lock".into();
    assert_eq!(
        fixture
            .store
            .edit(
                fixture.saved.revision.as_deref(),
                &fixture.saved.accounts[0].id,
                edit,
            )
            .unwrap_err(),
        Error::Busy
    );
    drop(second);
    let mut edit = fixture.edit();
    edit.note = "send complete".into();
    fixture
        .store
        .edit(
            fixture.saved.revision.as_deref(),
            &fixture.saved.accounts[0].id,
            edit,
        )
        .unwrap();
    assert_eq!(guard.recheck(), Err(Error::Changed));
}

#[test]
fn accounts30_actual_store_exclusive_update_wins_before_shared_send_admission() {
    let fixture = Fixture::new(1);
    let guard = fixture.guard();
    let store = fixture.store.clone();
    let expected = fixture.saved.revision.clone();
    let (entered, update_started) = mpsc::sync_channel(0);
    let (release, released) = mpsc::sync_channel(0);
    let updater = std::thread::spawn(move || {
        store.update(expected.as_deref(), |document| {
            document.accounts[0].note = "exclusive update first".into();
            entered.send(()).unwrap();
            released.recv().unwrap();
            Ok(())
        })
    });
    update_started.recv().unwrap();
    assert!(matches!(guard.send_permit(), Err(Error::Busy)));
    release.send(()).unwrap();
    updater.join().unwrap().unwrap();
    assert!(matches!(guard.send_permit(), Err(Error::Changed)));
}

#[test]
fn accounts30_failed_permit_recheck_releases_shared_lock_and_never_rewrites_source() {
    let fixture = Fixture::new(1);
    let guard = fixture.guard();
    let mut edit = fixture.edit();
    edit.note = "new revision".into();
    let changed = fixture
        .store
        .edit(
            fixture.saved.revision.as_deref(),
            &fixture.saved.accounts[0].id,
            edit,
        )
        .unwrap();
    let before = std::fs::read(&fixture.store.path).unwrap();
    assert!(matches!(guard.send_permit(), Err(Error::Changed)));
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), before);
    fixture
        .store
        .remove(changed.revision.as_deref(), &changed.accounts[0].id)
        .unwrap();
    assert!(fixture.store.snapshot().unwrap().accounts.is_empty());
}

#[test]
fn accounts30_missing_companion_lock_is_not_silently_created_for_new_wire() {
    let fixture = Fixture::new(1);
    let guard = fixture.guard();
    let lock = fixture.store.path.with_extension("lock");
    let before = std::fs::read(&fixture.store.path).unwrap();
    std::fs::remove_file(&lock).unwrap();
    assert!(matches!(guard.send_permit(), Err(Error::Storage)));
    assert!(!lock.exists());
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), before);
}

#[test]
fn accounts30_guard_and_reports_contain_no_password_payload_or_protected_blob() {
    let fixture = Fixture::new(1);
    let selected = fixture.select();
    let origin = selected.origin.as_ref().unwrap();
    let original_rows = serde_json::to_string(&origin.rows).unwrap();
    let snapshot = serde_json::to_string(&fixture.saved).unwrap();
    let raw = std::fs::read(&fixture.store.path).unwrap();
    let stored = document(Some(&raw)).unwrap();
    for secret in [
        "accounts30-secret-0",
        stored.accounts[0].password_protected.as_str(),
    ] {
        assert!(!original_rows.contains(secret));
        assert!(!snapshot.contains(secret));
        for error in [
            Error::Invalid,
            Error::Storage,
            Error::Busy,
            Error::Changed,
            Error::Duplicate,
            Error::Missing,
            Error::Credential,
            Error::Redirect,
        ] {
            assert!(!error.to_string().contains(secret));
        }
    }
    assert!(!original_rows.contains("passwordProtected"));
    assert!(!original_rows.contains("extraProtected"));
    let guard = selected
        .guard_for(&fixture.saved.accounts[0].id)
        .unwrap()
        .unwrap();
    drop(selected);
    guard.recheck().unwrap();
    let permit = guard.send_permit().unwrap();
    fn require_send<T: Send>(_: &T) {}
    require_send(&permit);
    drop(permit);
}


struct ParseScope323;
impl ParseScope323 {
    fn start() -> Self {
        crate::accounts::DOCUMENT_PARSES323.with(|parses| {
            assert!(parses.replace(Some(0)).is_none());
        });
        Self
    }
    fn count(&self) -> usize {
        crate::accounts::DOCUMENT_PARSES323.with(|parses| parses.get().unwrap())
    }
}
impl Drop for ParseScope323 {
    fn drop(&mut self) {
        crate::accounts::DOCUMENT_PARSES323.with(|parses| parses.set(None));
    }
}

fn original_guard_recheck323(guard: &AccountGuard) -> Result<(), Error> {
    guard.original()?;
    let origin = &guard.origin;
    let raw = read_file(&origin.path)?.ok_or(Error::Changed)?;
    if digest(&raw) != origin.revision { return Err(Error::Changed); }
    let current = document(Some(&raw))?;
    for original in &origin.rows {
        if !current.accounts.iter().any(|row| row.id == original.id && row.summary() == *original) {
            return Err(Error::Changed);
        }
    }
    Ok(())
}

#[test]
fn accounts323_unchanged_revision_rechecks_do_not_reparse_validated_account_json() {
    let fixture = Fixture::new(2);
    let scope = ParseScope323::start();
    let selected = fixture.select();
    assert_eq!(scope.count(), 1, "selection must validate its original document");
    let guard = selected.guard_for(&fixture.saved.accounts[0].id).unwrap().unwrap();
    let role = fixture.role();
    let row = &fixture.saved.accounts[0];
    let marker = guard.stonedun_source_marker(&row.account, row.channel.id(), &role).unwrap();
    let custody = guard.recruit_source_custody(&row.account, row.channel.id(), &role).unwrap();
    let original = std::fs::read(&fixture.store.path).unwrap();
    for _ in 0..16 {
        selected.recheck().unwrap();
        guard.recheck().unwrap();
        guard.clone().recheck().unwrap();
        marker.check_current(&guard, &row.account, row.channel.id(), &role).unwrap();
        custody.check_current().unwrap();
        drop(guard.send_permit().unwrap());
    }
    for (_, login) in selected { login.recheck().unwrap(); }
    assert_eq!(scope.count(), 1, "unchanged current bytes must not be reparsed");
    assert_eq!(std::fs::read(&fixture.store.path).unwrap(), original);
}

#[test]
fn accounts323_every_existing_new_work_endpoint_rehashes_after_successful_checks() {
    for mutation in ["same-summary-whitespace", "unselected-note", "malformed"] {
        let fixture = Fixture::new(2);
        let id = fixture.saved.accounts[0].id.clone();
        let selected = fixture.store.select_batch(fixture.saved.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let role = fixture.role();
        let row = &fixture.saved.accounts[0];
        let marker = guard.stonedun_source_marker(&row.account, row.channel.id(), &role).unwrap();
        let custody = guard.recruit_source_custody(&row.account, row.channel.id(), &role).unwrap();
        selected.recheck().unwrap(); guard.recheck().unwrap(); drop(guard.send_permit().unwrap());
        let mut changed = std::fs::read(&fixture.store.path).unwrap();
        match mutation {
            "same-summary-whitespace" => changed.push(b' '),
            "unselected-note" => {
                let mut current = document(Some(&changed)).unwrap();
                current.accounts[1].note = "unselected original row changed".into();
                changed = serde_json::to_vec(&current).unwrap();
            },
            "malformed" => changed = b"{invalid-current-document".to_vec(),
            _ => unreachable!(),
        }
        std::fs::write(&fixture.store.path, &changed).unwrap();
        assert_eq!(selected.recheck(), Err(Error::Changed), "{mutation}");
        assert_eq!(guard.recheck(), Err(Error::Changed), "{mutation}");
        assert!(matches!(guard.send_permit(), Err(Error::Changed)), "{mutation}");
        assert_eq!(marker.check_current(&guard, &row.account, row.channel.id(), &role), Err(Error::Changed));
        assert!(custody.check_current().is_err(), "{mutation}");
        custody.check_result_custody().unwrap();
        guard.require_original(&row.account, row.channel.id(), &role).unwrap();
        for (_, login) in selected { assert_eq!(login.recheck(), Err(Error::Changed), "{mutation}"); }
        assert_eq!(std::fs::read(&fixture.store.path).unwrap(), changed);
    }
}

#[test]
fn accounts323_current_read_failures_preserve_original_error_order_and_bytes() {
    for mutation in ["malformed", "oversized", "missing", "directory"] {
        let fixture = Fixture::new(1);
        let selected = fixture.select();
        let guard = selected.guard_for(&fixture.saved.accounts[0].id).unwrap().unwrap();
        selected.recheck().unwrap(); guard.recheck().unwrap();
        let replacement = match mutation {
            "malformed" => Some(b"[not-valid-json".to_vec()),
            "oversized" => Some(vec![b' '; crate::accounts::MAX_BYTES + 1]),
            "missing" | "directory" => None,
            _ => unreachable!(),
        };
        if let Some(raw) = &replacement { std::fs::write(&fixture.store.path, raw).unwrap(); }
        else {
            std::fs::rename(&fixture.store.path, fixture.folder.path().join("retained-original.json")).unwrap();
            if mutation == "directory" { std::fs::create_dir(&fixture.store.path).unwrap(); }
        }
        let expected = original_guard_recheck323(&guard);
        assert!(expected.is_err(), "{mutation}");
        assert_eq!(selected.recheck(), expected, "{mutation}");
        assert_eq!(guard.recheck(), expected, "{mutation}");
        if let Some(raw) = replacement { assert_eq!(std::fs::read(&fixture.store.path).unwrap(), raw); }
        else if mutation == "missing" { assert!(!fixture.store.path.exists()); }
        else { assert!(fixture.store.path.is_dir()); }
    }
}

#[test]
fn accounts323_current_revision_must_be_validated_before_original_selection_is_minted() {
    for mutation in ["schema", "duplicate-id", "invalid-unselected-row"] {
        let fixture = Fixture::new(2);
        let raw = std::fs::read(&fixture.store.path).unwrap();
        let mut current = document(Some(&raw)).unwrap();
        match mutation {
            "schema" => current.schema = 2,
            "duplicate-id" => current.accounts[1].id = current.accounts[0].id.clone(),
            "invalid-unselected-row" => current.accounts[1].password_protected = "invalid-prefix".into(),
            _ => unreachable!(),
        }
        let changed = serde_json::to_vec(&current).unwrap();
        let revision = digest(&changed);
        std::fs::write(&fixture.store.path, &changed).unwrap();
        assert!(matches!(fixture.store.select_batch(Some(&revision), &[fixture.saved.accounts[0].id.clone()]),
            Err(Error::Invalid)), "{mutation}");
        assert_eq!(std::fs::read(&fixture.store.path).unwrap(), changed);
    }
}
