//! Separate global imported-file drift from a stable original role-specific fence.
use super::*;

mod stonedun_public42_tests {
    use super::*;
    use crate::accounts::{Binding, NewAccount, Store as AccountStore};
    use serde_json::json;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Fixture {
        source: tempfile::TempDir,
        destination: tempfile::TempDir,
        request: Request,
    }

    fn legacy_block(request: &crate::accounts::BatchSelection) -> Vec<u8> {
        let last = &request[11].1;
        let role = last.binding.as_ref().unwrap();
        let identity = crate::spending::identity(
            &last.account, last.channel.id(), role.rid, &role.server_id,
        ).unwrap();
        serde_json::to_vec(&json!({
            "schema":1,"enabled":false,"roles":{(identity):{
                "daily_state":"done","daily_blocked":{"stonedun":"unknown original result"}
            }}
        })).unwrap()
    }

    impl Fixture {
        fn new(block_before_import: bool) -> Self {
            let source = tempfile::tempdir().unwrap();
            let destination = tempfile::tempdir().unwrap();
            std::fs::write(source.path().join("task_params.json"), serde_json::to_vec(&json!({
                "stonedun":{"max_sweep":2,"star_full":false,"sweep":true,"do_challenge":true,
                    "dry_run":false,"clear_free":true,"dun_id":1}
            })).unwrap()).unwrap();
            let accounts = AccountStore::new(destination.path().join("accounts.json"));
            let mut revision = None;
            let mut ids = Vec::new();
            for index in 0..12 {
                let account_name = format!("invocation13-{index}");
                let mut account = NewAccount::temporary(
                    account_name.clone(), "invocation13-secret".into(), crate::login::Channel::Gjx,
                );
                account.binding = Some(Binding {
                    rid:7+index, server_id:"ns_300".into(), name:format!("Fixture{index}"),
                });
                let snapshot = accounts.add(revision.as_deref(), account).unwrap();
                ids.push(snapshot.accounts.iter().find(|row| row.account == account_name)
                    .unwrap().id.clone());
                revision = snapshot.revision;
            }
            let selected = accounts.select_batch(revision.as_deref(), &ids).unwrap();
            if block_before_import {
                // Retain this whole file in the FIRST protected import. No post-import edit.
                std::fs::write(source.path().join("unattended.json"), legacy_block(&selected))
                    .unwrap();
            }
            let store = crate::settings::Store::new(destination.path().join("settings.protected"));
            let saved = store.import_folder(None, source.path()).unwrap();
            let admission = ExecutionAdmission::load(
                &store, saved.revision.as_deref(),
                &destination.path().join("free-rewards-v1.sqlite3"),
            ).unwrap();
            Self {
                source, destination,
                request:Request {
                    accounts:selected, mode:Mode::Tasks, concurrency:12,
                    keys:vec!["stonedun".into()], admission,
                },
            }
        }

        fn snapshots(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
            let paths = [
                self.source.path().join("task_params.json"),
                self.source.path().join("gui_state.json"),
                self.source.path().join("unattended_settings.json"),
                self.source.path().join("daily_presets.json"),
                self.source.path().join("task_param_presets.json"),
                self.source.path().join("unattended.json"),
                self.source.path().join("unattended.lock"),
                self.destination.path().join("settings.protected"),
                self.destination.path().join("accounts.json"),
            ];
            paths.into_iter().map(|path| {
                let bytes = std::fs::read(&path).ok();
                (path, bytes)
            }).collect()
        }

        fn individual_preflight(&self, expected: impl Fn(usize) -> bool) {
            assert_eq!(self.request.accounts.len(), 12);
            assert_eq!(self.request.concurrency, 12);
            for (index, (summary, account)) in self.request.accounts.iter().enumerate() {
                let binding = account.binding.as_ref().unwrap();
                let guard = self.request.accounts.guard_for(&summary.id).unwrap().unwrap();
                let role = crate::login::gateway::Role {
                    rid:binding.rid, server_id:binding.server_id.clone(),
                    name:binding.name.clone(), level:0,
                };
                let checked = self.request.admission.stonedun_public_preflight(
                    &guard, &account.account, account.channel.id(), &role,
                );
                assert_eq!(checked.is_ok(), expected(index),
                    "original role {index} must reach its intended admission outcome");
            }
        }

        fn unchanged(before: &[(PathBuf, Option<Vec<u8>>)]) {
            for (path, bytes) in before {
                assert_eq!(&std::fs::read(path).ok(), bytes, "{}", path.display());
            }
        }

        fn no_receipts(source: &std::path::Path, destination: &std::path::Path) {
            for folder in [source, destination] {
                for name in [
                    "diamond_spending.sqlite3", "free-rewards-v1.sqlite3", "run-history-v1.sqlite3",
                ] {
                    assert!(!folder.join(name).exists(), "readonly preflight created {name}");
                }
                assert!(!folder.join("stonedun_paid_receipts").exists());
            }
        }

        fn rejected_without_driver(self) {
            let before = self.snapshots();
            let calls = Arc::new(AtomicUsize::new(0));
            let counted = calls.clone();
            let controller = Controller::with_factory(Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Err("must not construct any driver".into())
            }));
            assert!(controller.start(self.request).is_err());
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            Self::unchanged(&before);
            Self::no_receipts(self.source.path(), self.destination.path());
        }
    }

    #[test]
    fn public42_all_twelve_original_roles_preflight_before_the_first_driver_and_create_no_receipt() {
        let fixture = Fixture::new(false);
        let before = fixture.snapshots();
        fixture.individual_preflight(|_| true);
        fixture.request.validate().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let controller = Controller::with_factory(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Err("invocation13 stops at original driver factory".into())
        }));
        assert_eq!(controller.start(fixture.request).unwrap_err(),
            "invocation13 stops at original driver factory");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        Fixture::unchanged(&before);
        Fixture::no_receipts(fixture.source.path(), fixture.destination.path());
    }

    #[test]
    fn public42_new_last_role_legacy_pending_blocks_entire_batch_before_driver_without_clearing_it() {
        let fixture = Fixture::new(true);
        let before = fixture.snapshots();
        let path = fixture.source.path().join("unattended.json");
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes, legacy_block(&fixture.request.accounts));
        // This positive global-options check rules out universal source drift.
        fixture.request.admission.stonedun_options().unwrap();
        fixture.individual_preflight(|index| index < 11);
        assert!(fixture.request.validate().is_err());
        Fixture::unchanged(&before);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        fixture.rejected_without_driver();
    }

    #[test]
    fn public42_global_imported_file_drift_rejects_all_twelve_roles_without_driver_or_reset() {
        let fixture = Fixture::new(false);
        let original = fixture.snapshots();
        fixture.request.admission.stonedun_options().unwrap();
        fixture.individual_preflight(|_| true);
        fixture.request.validate().unwrap();
        Fixture::unchanged(&original);
        let path = fixture.source.path().join("unattended.json");
        assert!(!path.exists());
        let bytes = legacy_block(&fixture.request.accounts);
        std::fs::write(&path, &bytes).unwrap();
        let changed = fixture.snapshots();
        assert!(fixture.request.admission.stonedun_options().is_err());
        fixture.individual_preflight(|_| false);
        assert!(fixture.request.validate().is_err());
        Fixture::unchanged(&changed);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        fixture.rejected_without_driver();
    }
}
