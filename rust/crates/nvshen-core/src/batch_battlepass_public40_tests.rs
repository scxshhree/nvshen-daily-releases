mod battlepass_public40_tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{fs, path::PathBuf};

    struct Fixture {
        source: tempfile::TempDir,
        destination: tempfile::TempDir,
        store: crate::settings::Store,
        saved: crate::settings::Snapshot,
        plan: Option<Request>,
    }

    impl Fixture {
        fn new(row: Value) -> Self {
            let source = tempfile::tempdir().unwrap();
            let destination = tempfile::tempdir().unwrap();
            fs::write(source.path().join("task_params.json"),
                serde_json::to_vec(&json!({"battlepass":row})).unwrap()).unwrap();
            fs::write(source.path().join("unattended.lock"), b"").unwrap();
            let store = crate::settings::Store::new(destination.path().join("settings.protected"));
            let saved = store.import_folder(None, source.path()).unwrap();
            let mut plan = request(destination.path(), 12, Mode::Tasks);
            plan.keys = vec!["resources".into(), "battlepass".into()];
            plan.admission = ExecutionAdmission::load(
                &store, saved.revision.as_deref(),
                &destination.path().join("free-rewards-v1.sqlite3"),
            ).unwrap();
            Self { source, destination, store, saved, plan: Some(plan) }
        }

        fn snapshots(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
            [
                self.source.path().join("task_params.json"),
                self.source.path().join("unattended_settings.json"),
                self.source.path().join("unattended.json"),
                self.destination.path().join("settings.protected"),
            ].into_iter().map(|path| {
                let bytes = fs::read(&path).ok();
                (path, bytes)
            }).collect()
        }

        fn unchanged(&self, before: &[(PathBuf, Option<Vec<u8>>)]) {
            for (path, bytes) in before {
                assert_eq!(&fs::read(path).ok(), bytes, "{}", path.display());
            }
            for folder in [self.source.path(), self.destination.path()] {
                for name in ["diamond_spending.sqlite3", "free-rewards-v1.sqlite3",
                    "run-history-v1.sqlite3"] {
                    assert!(!folder.join(name).exists(), "preflight created {name}");
                }
            }
            for (_, account) in self.plan.as_ref().unwrap().accounts.iter() {
                let role = account.binding.as_ref().unwrap();
                let key = crate::legacy_admission::battlepass::receipt_key(
                    role.rid, &role.server_id,
                ).unwrap();
                assert!(!self.source.path().join("pass_unlock_receipts")
                    .join(format!("{key}.lock")).exists());
            }
        }

        fn reaches_factory(&self) {
            assert!(self.plan.as_ref().unwrap().validate().is_ok());
            let calls = Arc::new(AtomicUsize::new(0));
            let counted = calls.clone();
            let controller = Controller::with_factory(Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Err("battlepass40 stops at actual driver factory".into())
            }));
            // Rebuild the request while retaining precisely the same sealed admission.
            let old = self.plan.as_ref().unwrap();
            let mut fresh = request(self.destination.path(), 12, Mode::Tasks);
            fresh.keys = old.keys.clone();
            fresh.admission = old.admission.clone();
            assert_eq!(controller.start(fresh).unwrap_err(),
                "battlepass40 stops at actual driver factory");
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }

        fn reject(&mut self) {
            let before = self.snapshots();
            rejected_before_factory(self.plan.take().unwrap());
            for (path, bytes) in before {
                assert_eq!(fs::read(&path).ok(), bytes, "{}", path.display());
            }
            assert!(!self.destination.path().join("run-history-v1.sqlite3").exists());
        }
    }

    #[test]
    fn public_batch40_original_extension_metadata_keeps_saved_false_zero_and_reaches_factory(){
        for dry in [false,true]{let row=json!({"claim":true,"dry_run":dry,"unlock_profitable":false,"allow_meme_resources":false,"max_unlock_cost":0,"max_claim":3,"future":{"zero":0,"false":false,"empty":[]}});
            let f=Fixture::new(row.clone());let before=f.snapshots();let options=f.plan.as_ref().unwrap().admission.battlepass_options().unwrap();assert_eq!(options.max_claim,3);assert_eq!(options.max_unlock_cost,0);assert!(!options.unlock_profitable&&!options.allow_meme_resources);assert_eq!(options.dry_run,dry);let source=f.source.path().canonicalize().unwrap();let original=crate::settings::battlepass::Original::capture(&f.store,f.saved.revision.as_deref(),Some(&source)).unwrap();assert_eq!(original.evidence()["row"],row);original.recheck().unwrap();f.reaches_factory();f.unchanged(&before);}
    }

    #[test]
    fn public_batch40_validates_every_bound_role_for_earned_and_preview_options() {
        for row in [
            json!({}),
            json!({"unlock_profitable":false,"max_unlock_cost":0}),
            json!({"claim":false,"unlock_profitable":true}),
            json!({"max_claim":0,"meme_only":true}),
            json!({"dry_run":true}),
        ] {
            let fixture = Fixture::new(row);
            let before = fixture.snapshots();
            assert_eq!(fixture.plan.as_ref().unwrap().accounts.len(), 12);
            assert_eq!(fixture.plan.as_ref().unwrap().concurrency, 12);
            fixture.reaches_factory();
            fixture.unchanged(&before);
        }
    }

    #[test]
    fn public_batch40_invalid_raw_rows_fail_before_factory_without_editor_substitution() {
        for row in [Value::Null, json!([]), json!({"claim":1}), json!({"max_claim":true}),
            json!({"max_claim":51}), json!({"max_claim":-1}), json!({"max_unlock_cost":10001}),
            json!({"unlock_profitable":"true"}), json!({"allow_meme_resources":0})] {
            Fixture::new(row).reject();
        }
    }

    #[test]
    fn public_batch40_last_role_old_pending_blocks_all_accounts_and_preserves_bytes() {
        for fault in ["pending", "malformed", "sentinel"] {
            let mut fixture = Fixture::new(json!({"unlock_profitable":false}));
            let role = fixture.plan.as_ref().unwrap().accounts[11].1.binding.as_ref().unwrap();
            let key = crate::legacy_admission::battlepass::receipt_key(
                role.rid, &role.server_id,
            ).unwrap();
            let folder = fixture.source.path().join("pass_unlock_receipts");
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{key}.{}", if fault == "sentinel" {"lock"} else {"json"}));
            let bytes = if fault != "sentinel" {
                serde_json::to_vec(&json!({
                    "version":1,"role":[role.rid,role.server_id],"completed":{},
                    "pending":{"query":29620,"group":0,"end_time":10000,
                        "day":if fault == "pending" {json!(0)} else {json!("2020-01-01")},
                        "stage":"claim","reward_id":1}
                })).unwrap()
            } else { b"crash-left sentinel".to_vec() };
            fs::write(&path, &bytes).unwrap();
            let error = fixture.plan.as_ref().unwrap().validate().unwrap_err();
            assert!(error.contains(match fault {
                "pending" => "pending blocks every execution family",
                "malformed" => "records are invalid, changed or unresolved",
                _ => "running or crash-left battle-pass sentinel",
            }), "{fault}: {error}");
            fixture.reject();
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn public_batch40_preview_keeps_valid_original_pending_and_foreign_sentinel() {
        for row in [json!({"claim":false}), json!({"max_claim":0}), json!({"dry_run":true})] {
            let fixture = Fixture::new(row);
            let role = fixture.plan.as_ref().unwrap().accounts[11].1.binding.as_ref().unwrap();
            let key = crate::legacy_admission::battlepass::receipt_key(role.rid, &role.server_id).unwrap();
            let folder = fixture.source.path().join("pass_unlock_receipts");
            fs::create_dir_all(&folder).unwrap();
            let receipt = folder.join(format!("{key}.json"));
            let pending = serde_json::to_vec(&json!({
                "version":1,"role":[role.rid,role.server_id],"completed":{},
                "pending":{"query":29620,"group":0,"end_time":10000,"day":0,
                    "stage":"claim","reward_id":1}
            })).unwrap();
            let sentinel = folder.join(format!("{key}.lock"));
            fs::write(&receipt, &pending).unwrap();
            fs::write(&sentinel, b"original foreign owner").unwrap();
            let before = fixture.snapshots();
            fixture.reaches_factory();
            for (path, bytes) in before {
                assert_eq!(fs::read(&path).ok(), bytes);
            }
            assert_eq!(fs::read(receipt).unwrap(), pending);
            assert_eq!(fs::read(sentinel).unwrap(), b"original foreign owner");
            assert!(!fixture.source.path().join("diamond_spending.sqlite3").exists());
            assert!(!fixture.destination.path().join("run-history-v1.sqlite3").exists());
        }
    }

    #[test]
    fn public_batch40_last_role_caretaker_fence_is_checked_before_factory() {
        let mut fixture = Fixture::new(json!({"unlock_profitable":false}));
        let account = &fixture.plan.as_ref().unwrap().accounts[11].1;
        let role = account.binding.as_ref().unwrap();
        let identity = crate::spending::identity(
            &account.account, account.channel.id(), role.rid, &role.server_id,
        ).unwrap();
        let path = fixture.source.path().join("unattended.json");
        let bytes = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
            (identity):{"daily_state":"done","daily_blocked":{"battlepass":"unknown"}}
        }})).unwrap();
        fs::write(&path, &bytes).unwrap();
        fixture.reject();
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn public_batch40_saved_zero_claim_limit_recaptures_revision_and_keeps_old_source() {
        let mut fixture = Fixture::new(json!({"claim":true,"meme_only":false,
            "unlock_profitable":false,"max_claim":17}));
        let original = fs::read(fixture.source.path().join("task_params.json")).unwrap();
        let saved = fixture.store.save_task(
            fixture.saved.revision.as_deref(), "battlepass",
            json!({"max_claim":0,"claim":false,"meme_only":true}),
        ).unwrap();
        assert_ne!(saved.revision, fixture.saved.revision);
        assert_eq!(saved.params["battlepass"]["max_claim"], 0);
        rejected_before_factory(fixture.plan.take().unwrap());
        let mut fresh = request(fixture.destination.path(), 12, Mode::Tasks);
        fresh.keys = vec!["battlepass".into()];
        fresh.admission = ExecutionAdmission::load(
            &fixture.store, saved.revision.as_deref(),
            &fixture.destination.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let options = fresh.admission.battlepass_options().unwrap();
        assert_eq!(options.max_claim, 0);
        assert!(options.preview() && options.meme_only && !options.claim);
        assert!(!options.unlock_profitable && !options.allow_meme_resources);
        fixture.plan = Some(fresh);
        let before = fixture.snapshots();
        fixture.reaches_factory();
        fixture.unchanged(&before);
        assert_eq!(fs::read(fixture.source.path().join("task_params.json")).unwrap(), original);
        let reopened = fixture.store.snapshot().unwrap();
        assert_eq!(reopened.params["battlepass"]["max_claim"], 0);
    }

    #[test]
    fn public_batch40_byte_only_source_drift_invalidates_original_admission_and_clones() {
        let mut fixture = Fixture::new(json!({"claim":false}));
        let original = fixture.plan.as_ref().unwrap().admission.clone();
        let clone = original.clone();
        let path = fixture.source.path().join("task_params.json");
        let mut raw = fs::read(&path).unwrap();
        raw.push(b' ');
        fs::write(&path, &raw).unwrap();
        assert!(original.battlepass_options().is_err());
        assert!(clone.battlepass_options().is_err());
        fixture.reject();
        assert_eq!(fs::read(path).unwrap(), raw);
    }
}
