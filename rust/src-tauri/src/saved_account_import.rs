use nvshen_core::accounts::{ImportBinding, ImportReceipt, LegacyImport, Store};
use serde::Serialize;
use std::{sync::Mutex, time::{Duration, Instant}};

const EXPIRED: &str = "旧账号导入预览已失效，请重新选择文件";
const TTL: Duration = Duration::from_secs(300);

struct Selection {
    token: uuid::Uuid,
    epoch: u64,
    created: Instant,
    planned: LegacyImport,
}

#[derive(Default)]
pub struct Pending(Mutex<Option<Selection>>);

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportResult {
    Saved(ImportReceipt),
    Review {
        token: String,
        revision: Option<String>,
        added: usize,
        bindings: Vec<ImportBinding>,
    },
}

impl Pending {
    pub(super) fn review_or_commit(&self, store: &Store, epoch: u64, planned: LegacyImport) -> Result<ImportResult, String> {
        if planned.bindings().is_empty() {
            return store.commit_legacy_import(planned, &[]).map(ImportResult::Saved).map_err(|err| err.to_string());
        }
        let token = uuid::Uuid::new_v4();
        let result = ImportResult::Review {
            token: token.to_string(),
            revision: planned.revision().map(str::to_owned),
            added: planned.additions(),
            bindings: planned.bindings().to_vec(),
        };
        *self.0.lock().map_err(|_| EXPIRED)? = Some(Selection { token, epoch, created: Instant::now(), planned });
        Ok(result)
    }

    pub(super) fn clear(&self) -> Result<(), String> {
        self.0.lock().map_err(|_| EXPIRED)?.take();
        Ok(())
    }

    fn discard(&self, token: &str) -> Result<(), String> {
        let mut pending = self.0.lock().map_err(|_| EXPIRED)?;
        if pending.as_ref().is_some_and(|s| Ok(s.token) == uuid::Uuid::parse_str(token)) {
            pending.take();
        }
        Ok(())
    }

    fn take(&self, token: &str, epoch: u64) -> Result<LegacyImport, String> {
        let token = uuid::Uuid::parse_str(token).map_err(|_| EXPIRED)?;
        let mut pending = self.0.lock().map_err(|_| EXPIRED)?;
        if !pending.as_ref().is_some_and(|s| s.token == token) {
            return Err(EXPIRED.into());
        }
        let selection = pending.take().ok_or(EXPIRED)?;
        if selection.epoch != epoch || selection.created.elapsed() >= TTL {
            return Err(EXPIRED.into());
        }
        Ok(selection.planned)
    }
}

#[tauri::command]
pub async fn confirm_saved_account_import(
    window: tauri::Window, app: tauri::AppHandle, token: String, restore_ids: Vec<String>,
) -> Result<ImportResult, String> {
    use crate::{accounts, desktop_lifecycle, migration_transfer, settings_backup};
    use tauri::Manager;
    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let gate = app.state::<migration_transfer::Gate>();
    let _permit = gate.begin_local_write()?;
    let epoch = app.state::<desktop_lifecycle::Controller>().foreground_epoch()?;
    settings_backup::require_idle(&app).await?;
    let owner = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = accounts::store(&owner)?;
        let pending = owner.state::<Pending>();
        let host = owner.state::<desktop_lifecycle::Controller>();
        host.while_foreground(epoch, || {
            let planned = pending.take(&token, epoch)?;
            store.commit_legacy_import(planned, &restore_ids).map(ImportResult::Saved).map_err(|err| err.to_string())
        })
    }).await.map_err(|_| "旧账号导入未完成")?
}

#[tauri::command]
pub fn discard_saved_account_import(
    window: tauri::Window, pending: tauri::State<'_, Pending>, token: String,
) -> Result<(), String> {
    crate::settings_backup::main_window(&window)?;
    pending.discard(&token)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use nvshen_core::{accounts::{self, Binding, NewAccount}, login::Channel};
    use serde_json::{json, Value};
    use std::{fs, path::{Path, PathBuf}};

    const ROLE: u32 = 7122;

    fn store_and_source(base: &Path) -> (Store, PathBuf, PathBuf) {
        let target = base.join("accounts-v1.json");
        let source = base.join("accounts_saved.json");
        let store = Store::new(target.clone());
        (store, target, source)
    }

    fn add(store: &Store, revision: Option<&str>, name: &str, binding: Option<Binding>) -> accounts::Snapshot {
        let mut entry = NewAccount::temporary(name.into(), "fixture-current-secret".into(), Channel::Gjx);
        entry.binding = binding;
        entry.enabled = false;
        entry.note = "keep note".into();
        store.add(revision, entry).unwrap()
    }

    fn old_row(name: &str, rid: u32) -> Value {
        json!({"account": name, "password":"fixture-legacy-secret", "channel":"gjx", "enabled":true,
            "primary_role":{"rid":rid,"srv_id":"ns_300","name":format!("Role {rid}")}})
    }

    fn role(rid: u32) -> Binding {
        Binding { rid, server_id: "ns_300".into(), name: format!("Role {rid}") }
    }

    #[test]
    fn legacy_binding_review_merges_new_rows_and_only_explicit_missing_roles() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, target, source) = store_and_source(tmp.path());
        let first = add(&store, None, "missing-role", None);
        let current = add(&store, first.revision.as_deref(), "preserved", Some(role(50)));
        let current = add(&store, current.revision.as_deref(), "same-role", Some(role(70)));
        let current = add(&store, current.revision.as_deref(), "left-unbound", None);
        let old = serde_json::to_vec(&json!([
            old_row("missing-role",ROLE), old_row("preserved",51), old_row("new-account",60),
            old_row("same-role",70), old_row("left-unbound",80)
        ])).unwrap();
        fs::write(&source, &old).unwrap();
        let before = fs::read(&target).unwrap();
        let saved_id = current.accounts[0].id.clone();
        let conflict_id = current.accounts[1].id.clone();
        let pending = Pending::default();
        let plan = || store.prepare_legacy_import(current.revision.as_deref(), &source, Channel::Gjx).unwrap();
        let response = pending.review_or_commit(&store, 10, plan()).unwrap();
        let view = serde_json::to_value(&response).unwrap();
        assert_eq!(view["kind"], "review");
        assert_eq!(view["added"], 1);
        assert_eq!(view["bindings"].as_array().unwrap().len(), 3);
        assert_eq!(view["bindings"][0]["legacyRole"]["rid"], ROLE);
        assert_eq!(view["bindings"][1]["currentRole"]["rid"], 50);
        assert!(!view.to_string().contains("fixture-legacy-secret"));
        assert!(!view.to_string().contains("fixture-current-secret"));
        assert_eq!(fs::read(&target).unwrap(), before);
        let token = view["token"].as_str().unwrap();
        assert!(matches!(store.commit_legacy_import(pending.take(token, 10).unwrap(), &[conflict_id]),
            Err(accounts::Error::ImportSelection)));
        assert!(pending.take(token, 10).is_err());
        assert_eq!(fs::read(&target).unwrap(), before);

        let ImportResult::Review { token, .. } = pending.review_or_commit(&store, 10, plan()).unwrap() else { panic!("must review") };
        let receipt = store.commit_legacy_import(pending.take(&token, 10).unwrap(), &[saved_id.clone()]).unwrap();
        assert_eq!((receipt.added, receipt.restored), (1, 1));
        let reply = serde_json::to_value(ImportResult::Saved(receipt)).unwrap();
        assert_eq!(reply["kind"], "saved");
        assert_eq!(reply["snapshot"]["accounts"].as_array().unwrap().len(), 5);
        let reopened = store.snapshot().unwrap();
        let restored = &reopened.accounts[0];
        assert_eq!((restored.id.as_str(), restored.primary_role.as_ref(), restored.enabled, restored.note.as_str()),
            (saved_id.as_str(), Some(&role(ROLE)), false, "keep note"));
        assert_eq!(store.login(&saved_id).unwrap().password.as_str(), "fixture-current-secret");
        assert_eq!(reopened.accounts[1].primary_role, Some(role(50)));
        assert_eq!(reopened.accounts[2].primary_role, Some(role(70)));
        assert_eq!(reopened.accounts[3].primary_role, None);
        assert_eq!(reopened.accounts[4].primary_role, Some(role(60)));
        assert_eq!(fs::read(&source).unwrap(), old);

        let ledger = tmp.path().join("diamond_spending.sqlite3");
        let spending = nvshen_core::spending::Gate::new(&ledger, "missing-role", "gjx", ROLE, "ns_300",
            nvshen_core::spending::Policy::default()).unwrap();
        let at = 1_800_000_000;
        let mut debit = spending.begin("dispatch", 40, 5000, at, nvshen_core::spending::Options::default()).unwrap();
        debit.mark_sent(at).unwrap();
        drop(debit);
        let bytes = fs::read(&ledger).unwrap();
        let view = nvshen_core::diamond_ledger::read(&ledger, &reopened.accounts, at).unwrap();
        assert_eq!(view.rows.iter().find(|row| row.rid == ROLE).unwrap().totals.pending, 40);
        assert!(fs::read(&ledger).unwrap() == bytes);

        let plan = store.prepare_legacy_import(reopened.revision.as_deref(), &source, Channel::Gjx).unwrap();
        assert_eq!(plan.additions(), 0);
        assert_eq!(plan.bindings().len(), 2);
        let saved = fs::read(&target).unwrap();
        let noop = store.commit_legacy_import(plan, &[]).unwrap();
        assert_eq!((noop.added, noop.restored, noop.snapshot.revision), (0, 0, reopened.revision));
        assert_eq!(fs::read(&target).unwrap(), saved);
    }

    #[test]
    fn legacy_binding_review_rejects_stale_file_revision_and_foreground() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, target, source) = store_and_source(tmp.path());
        let row = add(&store, None, "missing-role", None);
        let id = row.accounts[0].id.clone();
        let bytes = serde_json::to_vec(&json!([old_row("missing-role", ROLE)])).unwrap();
        fs::write(&source, &bytes).unwrap();
        let pending = Pending::default();
        let stage = |epoch| {
            let plan = store.prepare_legacy_import(row.revision.as_deref(), &source, Channel::Gjx).unwrap();
            let ImportResult::Review { token, .. } = pending.review_or_commit(&store, epoch, plan).unwrap() else {
                panic!("must review")
            };
            token
        };
        let token = stage(3);
        assert!(pending.take(&token, 4).is_err());
        assert!(pending.take(&token, 3).is_err());
        let token = stage(4);
        pending.discard(&token).unwrap();
        assert!(pending.take(&token, 4).is_err());
        let token = stage(4);
        fs::write(&source, serde_json::to_vec(&json!([old_row("missing-role", ROLE + 1)])).unwrap()).unwrap();
        let before = fs::read(&target).unwrap();
        assert!(matches!(store.commit_legacy_import(pending.take(&token, 4).unwrap(), &[id.clone()]), Err(accounts::Error::Changed)));
        assert_eq!(fs::read(&target).unwrap(), before);
        fs::write(&source, &bytes).unwrap();
        let token = stage(5);
        let modified = store.bind(row.revision.as_deref(), &id, "missing-role", Channel::Gjx, role(12)).unwrap();
        assert!(matches!(store.commit_legacy_import(pending.take(&token, 5).unwrap(), &[id]), Err(accounts::Error::Changed)));
        assert_eq!(store.snapshot().unwrap().revision, modified.revision);
        assert_eq!(store.snapshot().unwrap().accounts[0].primary_role, Some(role(12)));
    }

    #[test]
    fn legacy_portable_review_uses_only_selected_source_bytes_and_keeps_its_binding() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, _, _) = store_and_source(tmp.path());
        let row = add(&store, None, "missing-role", None);
        let bytes = serde_json::to_vec(&json!([old_row("missing-role", ROLE)])).unwrap();
        let planned = store.prepare_portable_legacy_import(row.revision.as_deref(), &bytes, "import.json", Channel::Gjx).unwrap();
        let approved_id = planned.bindings()[0].id.clone();
        let saved = store.commit_legacy_import(planned, &[approved_id]).unwrap();
        assert_eq!(saved.restored, 1);
        assert_eq!(saved.snapshot.accounts[0].primary_role, Some(role(ROLE)));
    }
}
