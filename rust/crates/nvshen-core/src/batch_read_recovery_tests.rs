impl Fixture {
    fn seed_reads(&self, count: usize) {
        let profile: Value = serde_json::from_slice(
            &std::fs::read(self.source.path().join("unattended_settings.json")).unwrap(),
        )
        .unwrap();
        let settings =
            crate::settings::Store::new(self.destination.path().join("settings.protected"));
        let revision = settings.snapshot().unwrap().revision.unwrap();
        let accounts = self
            .request
            .accounts
            .iter()
            .take(count)
            .map(|(summary, _)| summary.clone())
            .collect::<Vec<_>>();
        crate::care::runtime_store::recovery::seed_read_cases_fixture(
            &self.store,
            &accounts,
            &profile,
            crate::dispatch_execute::tests::NOW,
            &revision,
        );
    }
}

#[tokio::test]
async fn desktop_read_recovery_only_admits_the_selected_tracked_case_and_current_revisions() {
    let mut fixture = Fixture::new(2);
    let accounts = accounts30_real_selection(&mut fixture);
    let settings = crate::settings::Store::new(fixture.destination.path().join("settings.protected"));
    let stores = crate::batch::caretaking::Stores::new(
        accounts.clone(), settings.clone(), fixture.destination.path().to_owned(),
    ).unwrap();
    let read_options = || serde_json::to_value(stores.read_recovery_options().unwrap()).unwrap();
    assert_eq!(read_options()["options"], json!([]));
    fixture.seed_reads(1);
    let before = fixture.store.snapshot().unwrap().revision;
    let options = read_options();
    assert_eq!(options["runtimeRevision"], json!(before));
    assert_eq!(options["options"].as_array().unwrap().len(), 1);
    let option = &options["options"][0];
    let original = &fixture.request.accounts[0].0;
    assert_eq!(option["accountId"], original.id);
    assert_eq!(option["role"], json!(original.primary_role));
    assert!(option.get("password").is_none());

    let input = json!({
        "accountRevision": options["accountRevision"],
        "settingsRevision": options["settingsRevision"],
        "runtimeRevision": options["runtimeRevision"],
        "accountId": option["accountId"],
        "originalBatch": option["originalBatch"],
    });
    let (controller, counts) = setup(None, None);
    let start = |value| {
        controller.start_care_read_recovery(&stores, serde_json::from_value(value).unwrap())
    };
    for key in ["accountRevision", "settingsRevision", "runtimeRevision", "accountId", "originalBatch"] {
        let mut stale = input.clone();
        stale[key] = json!("different");
        assert!(start(stale).is_err(), "{key}");
    }
    let mut other = input.clone();
    other["accountId"] = json!(fixture.request.accounts[1].0.id);
    assert!(start(other).is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);

    let id = start(input.clone()).unwrap();
    let state = done(&controller).await;
    assert_eq!(state.run_id.as_deref(), Some(id.as_str()));
    assert_eq!(state.mode, Some(Mode::ReadRecovery));
    assert_eq!(state.rows.len(), 1);
    assert_eq!(state.rows[0].id, original.id);
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
    assert!(!fixture.destination.path().join("free-rewards-v1.sqlite3").exists());

    let saved = settings.snapshot().unwrap();
    let mut profile = saved.care;
    profile["concurrency"] = json!(if profile["concurrency"] == 1 { 2 } else { 1 });
    settings.save_care(saved.revision.as_deref(), None, profile).unwrap();
    let updated = read_options();
    assert_eq!(updated["options"], json!([]));
    let mut new_settings = input;
    new_settings["settingsRevision"] = updated["settingsRevision"].clone();
    assert!(start(new_settings).is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
}

#[tokio::test]
async fn desktop_read_recovery_stop_also_retires_the_registered_caretaker() {
    let mut fixture = Fixture::new(1);
    let accounts = accounts30_real_selection(&mut fixture);
    let settings = crate::settings::Store::new(fixture.destination.path().join("settings.protected"));
    let stores = crate::batch::caretaking::Stores::new(
        accounts, settings, fixture.destination.path().to_owned(),
    ).unwrap();
    fixture.seed_reads(1);
    let connect_gate = Arc::new(Semaphore::new(0));
    let close_gate = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(connect_gate), Some(close_gate.clone()));
    let options = serde_json::to_value(stores.read_recovery_options().unwrap()).unwrap();
    let expected = serde_json::from_value(json!({
        "accountRevision": options["accountRevision"],
        "settingsRevision": options["settingsRevision"],
        "runtimeRevision": options["runtimeRevision"],
        "accountId": options["options"][0]["accountId"],
        "originalBatch": options["options"][0]["originalBatch"],
    })).unwrap();
    let id = controller.start_care_read_recovery(&stores, expected).unwrap();
    let owner = controller.start_care(&stores, crate::batch::caretaking::StartRequest {
        account_revision: options["accountRevision"].as_str().map(str::to_owned),
        settings_revision: options["settingsRevision"].as_str().map(str::to_owned),
        runtime_revision: options["runtimeRevision"].as_str().map(str::to_owned),
    }).unwrap();
    timeout(Duration::from_secs(5), async {
        while counts.calls.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    controller.stop(&id).unwrap();
    let stopping = controller.care_view(&stores).unwrap().owner.unwrap();
    assert_eq!(stopping.id, owner);
    assert!(stopping.stopping);
    close_gate.add_permits(12);
    let state = done(&controller).await;
    assert!(!state.holds_sessions);
    timeout(Duration::from_secs(5), async {
        while controller.care_view(&stores).unwrap().owner.is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    let saved = fixture.store.snapshot().unwrap();
    assert!(!saved.is_enabled());
    assert!(!saved.has_pending());
    assert_eq!(rows(&fixture.store)[&fixture.identity(0)]["maintenance_read_check_required"], true);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
}

struct CareReadDriver {
    inner: Arc<Fake>,
    entered: Arc<Semaphore>,
    reply: Arc<Semaphore>,
}

impl Driver for CareReadDriver {
    fn connect(
        self: Arc<Self>,
        account: LoginAccount,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        self.inner.clone().connect(account, cancel)
    }
    fn run(
        self: Arc<Self>,
        state: LoginSnapshot,
        keys: Vec<String>,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
    ) -> Operation<Batch> {
        self.inner.clone().run(state, keys, admission, cancel)
    }
    fn disconnect(self: Arc<Self>) -> Operation<()> {
        self.inner.clone().disconnect()
    }
    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        self.inner.clone().snapshot()
    }
    fn cancel(&self) {}

    fn inspect_current_care(
        self: Arc<Self>,
        state: LoginSnapshot,
        kind: crate::login::service::LegacyCareKind,
        _cancel: CancellationToken,
    ) -> Operation<String> {
        Box::pin(async move {
            assert_eq!(state.selected.as_ref().unwrap().rid, 7);
            assert_eq!(kind, crate::login::service::LegacyCareKind::Goldtouch);
            self.entered.add_permits(1);
            self.reply.acquire().await.unwrap().forget();
            Ok("Fixture free goldtouch 1/3".into())
        })
    }

    fn investigate_legacy_care(
        self: Arc<Self>,
        state: LoginSnapshot,
        kind: crate::login::service::LegacyCareKind,
        row: Value,
        source: std::path::PathBuf,
        _cancel: CancellationToken,
    ) -> Operation<crate::login::service::LegacyCareRead> {
        Box::pin(async move {
            assert_eq!(state.selected.as_ref().unwrap().rid, 7);
            assert_eq!(kind, crate::login::service::LegacyCareKind::Daily);
            assert_eq!(row["daily_blocked"]["sign"], "unknown sign");
            assert!(source.join("unattended.json").is_file());
            self.entered.add_permits(1);
            self.reply.acquire().await.unwrap().forget();
            let at = chrono::DateTime::parse_from_rfc3339("2026-11-23T12:00:00+08:00")
                .unwrap()
                .timestamp();
            Ok(crate::login::service::LegacyCareRead {
                at,
                server_day: crate::spending::server_day(at).unwrap(),
                resolved: vec!["sign"],
                release: false,
                detail: "Confirmed sign in".into(),
                queries: vec![json!({"command":14100,"sequence":2,"reply":{"status":1}})],
            })
        })
    }
}

#[tokio::test]
async fn desktop_care_status_query_with_no_legacy_fence_never_changes_saved_intent_or_history() {
    for cancelled in [false, true] {
        let data = tempfile::tempdir().unwrap();
        let root = data.path();
        let settings_path = root.join("settings-v1.protected");
        let accounts_path = root.join("accounts-v1.json");
        let settings = crate::settings::Store::new(settings_path.clone());
        let configured = settings.create_local_workspace(None).unwrap();
        let accounts = crate::accounts::Store::new(accounts_path.clone());
        let mut account = crate::accounts::NewAccount::temporary(
            "native-care-status".into(), "fixture-only".into(), crate::login::Channel::Gjx,
        );
        account.binding = Some(crate::accounts::Binding {
            rid: 7, server_id: "ns_300".into(), name: "Status fixture".into(),
        });
        let saved = accounts.add(None, account).unwrap();
        let role = &saved.accounts[0];
        let store = Store::new(root.join("caretaker.protected")).unwrap();
        if cancelled {
            store.set_enabled(None, true).unwrap();
        }
        let paths = [
            accounts_path, settings_path, root.join("caretaker.protected"),
            root.join("caretaker-events.sqlite3"), root.join("caretaker-journal.protected"),
            root.join("free-rewards-v1.sqlite3"), root.join("run-history-v1.sqlite3"),
            settings.legacy_source().unwrap().unwrap().join("diamond_spending.sqlite3"),
        ];
        let read = |path: &std::path::Path| match std::fs::read(path) {
            Ok(raw) => Some(raw),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => panic!("could not check {}: {error}", path.display()),
        };
        let original = paths.each_ref().map(|path| read(path));
        let stores = crate::batch::caretaking::Stores::new(accounts, settings, root.to_owned()).unwrap();
        let counts = Arc::new(Counts::default());
        let driver = Arc::new(CareReadDriver {
            inner: Arc::new(Fake {
                counts: counts.clone(), state: Mutex::new(LoginSnapshot::default()),
                connect_gate: None, close_gate: None,
            }),
            entered: Arc::new(Semaphore::new(0)), reply: Arc::new(Semaphore::new(0)),
        });
        let copy = driver.clone();
        let controller = Controller::with_factory(Arc::new(move || Ok(copy.clone())));
        let input = json!({
            "accountId":role.id,"accountRevision":saved.revision,"settingsRevision":configured.revision,"kind":"goldtouch",
        });
        let start = |value| controller.start_care_status_query(&stores, serde_json::from_value(value).unwrap());
        let mut wrong = input.clone();
        wrong["accountRevision"] = json!("stale");
        assert!(start(wrong).is_err());
        let mut wrong = input.clone();
        wrong["kind"] = json!("daily");
        assert!(start(wrong).is_err());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
        let id = start(input.clone()).unwrap();
        timeout(Duration::from_secs(5), driver.entered.acquire()).await.unwrap().unwrap().forget();
        assert!(start(input).is_err());
        if cancelled {
            controller.stop(&id).unwrap();
        }
        driver.reply.add_permits(1);
        let state = done(&controller).await;
        assert_eq!(state.keys, ["status:goldtouch"]);
        assert_eq!(state.rows[0].id, role.id);
        assert_eq!(state.rows[0].status, if cancelled { Status::Cancelled } else { Status::Completed });
        if !cancelled {
            assert_eq!(state.rows[0].detail, "Fixture free goldtouch 1/3");
        }
        assert!(state.rows[0].history_id.is_none());
        assert!(!state.holds_sessions && !state.caretaker_settled);
        assert!(store.acquire_owner().is_ok());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert_eq!(store.snapshot().unwrap().is_enabled(), cancelled);
        assert_eq!(paths.each_ref().map(|path| read(path)), original);
    }
}

#[tokio::test]
async fn desktop_legacy_sign_reconciliation_updates_only_the_confirmed_fence_unless_stopped() {
    for stopped in [false, true] {
        let source = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let identity = crate::spending::identity("legacy-sign-fixture", "gjx", 7, "ns_300").unwrap();
        let path = source.path().join("unattended.json");
        let original = serde_json::to_vec(&json!({
            "schema":1, "enabled":stopped, "roles": {
                (&identity): {
                    "daily_day":"2026-11-23", "daily_state": if stopped {"blocked"} else {"done"},
                    "daily_blocked":{"sign":"unknown sign","mail":"unknown mail"},
                    "spend_day":"2026-11-23", "spent":17,
                }
            }
        })).unwrap();
        std::fs::write(&path, &original).unwrap();
        std::fs::write(source.path().join("unattended.lock"), b"").unwrap();
        std::fs::write(source.path().join("accounts_saved.json"), br#"[{
            "account":"legacy-sign-fixture", "password":"fixture-only", "channel":"gjx", "enabled":true,
            "primary_role":{"rid":7,"srv_id":"ns_300","name":"Legacy"}
        }]"#).unwrap();
        std::fs::write(source.path().join("task_params.json"), b"{}").unwrap();
        let mut care = crate::care::defaults();
        for section in ["daily", "dispatch", "gem", "goldtouch", "exploration"] {
            care[section]["enabled"] = json!(false);
        }
        care["dispatch"]["idle_enabled"] = json!(false);
        std::fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        ).unwrap();
        let workspace =
            crate::legacy_attach::attach(data.path(), source.path(), || Ok(())).unwrap();
        let runtime = data.path().join("caretaker.protected");
        let store = Store::new(runtime.clone()).unwrap();
        let settings = crate::settings::Store::new(data.path().join("settings-v1.protected"));
        let selected_source = settings.legacy_source().unwrap().unwrap();
        let stores = crate::batch::caretaking::Stores::new(
            crate::accounts::Store::new(data.path().join("accounts-v1.json")),
            settings,
            data.path().to_owned(),
        ).unwrap();
        let counts = Arc::new(Counts::default());
        let fake = Arc::new(Fake {
            counts: counts.clone(), state: Mutex::new(LoginSnapshot::default()),
            connect_gate: None, close_gate: None,
        });
        let driver = Arc::new(CareReadDriver {
            inner: fake, entered: Arc::new(Semaphore::new(0)), reply: Arc::new(Semaphore::new(0)),
        });
        let copy = driver.clone();
        let controller = Controller::with_factory(Arc::new(move || Ok(copy.clone())));
        let owner = controller.resume_saved_care(&stores).unwrap();
        assert_eq!(owner.is_some(), stopped);
        let options = serde_json::to_value(stores.read_recovery_options().unwrap()).unwrap();
        let account = &workspace.accounts.accounts[0];
        assert_eq!(options["legacyOptions"][0]["accountId"], account.id);
        assert_eq!(options["legacyOptions"][0]["role"], json!(account.primary_role));
        assert_eq!(options["legacyOptions"][0]["kinds"], json!(["daily"]));
        let id = controller.start_care_legacy_reconciliation(&stores, serde_json::from_value(json!({
            "accountRevision":options["accountRevision"], "settingsRevision":options["settingsRevision"],
            "runtimeRevision":options["runtimeRevision"], "accountId":account.id, "kind":"daily",
        })).unwrap()).unwrap();
        timeout(Duration::from_secs(5), driver.entered.acquire())
            .await.unwrap().unwrap().forget();
        assert!(store.acquire_owner().is_err());
        if stopped {
            controller.stop(&id).unwrap();
        }
        driver.reply.add_permits(1);
        let state = done(&controller).await;
        assert_eq!(state.mode, Some(Mode::ReadRecovery));
        assert_eq!(state.keys, ["daily"]);
        assert_eq!(state.rows[0].id, account.id);
        let row = &state.rows[0];
        assert_eq!(
            row.status,
            if stopped { Status::Cancelled } else { Status::Completed },
            "{}",
            row.detail
        );
        assert!(row.history_id.is_some());
        assert!(!state.holds_sessions && !state.caretaker_settled);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert_eq!(store.acquire_owner().is_err(), stopped);
        let after = store.snapshot().unwrap();
        let saved = &after.ledger.value()["roles"][&identity];
        assert_eq!(saved["daily_blocked"]["sign"].is_string(), stopped);
        assert_eq!(saved["daily_blocked"]["mail"], "unknown mail");
        assert_eq!(saved["spent"], 17);
        assert_eq!(saved["daily_state"], if stopped { "blocked" } else { "done" });
        assert_eq!(after.is_enabled(), stopped);
        assert!(!after.has_pending());
        let guard = |key| {
            crate::legacy_admission::Guard::acquire_with_runtime(
                &selected_source, &identity, key, false, Some(&runtime),
            )
        };
        assert_eq!(guard("sign").is_err(), stopped);
        assert!(guard("mail").is_err());
        assert!(crate::legacy_admission::Guard::acquire(&selected_source, &identity, "sign").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(!data.path().join("free-rewards-v1.sqlite3").exists());
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
        if let Some(owner) = owner {
            let current = controller.care_view(&stores).unwrap().owner.unwrap();
            assert_eq!(current.id, owner);
            assert!(!current.stopping);
            controller.stop_care_owner(&owner).await.unwrap();
        } else {
            let mut changed = original;
            changed.push(b'\n');
            std::fs::write(&path, changed).unwrap();
            assert!(guard("sign").is_err());
        }
    }
}

#[tokio::test]
async fn batch29_twelve_read_cases_use_serial_connections_without_business_or_new_reservation() {
    let fixture = Fixture::new(12);
    fixture.seed_reads(12);
    let before = fixture.store.snapshot().unwrap().revision;
    let (controller, counts) = setup(None, None);
    controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .unwrap();
    let state = done(&controller).await;
    assert_eq!(state.mode, Some(Mode::ReadRecovery));
    assert_eq!(state.concurrency, 1);
    assert_eq!(state.caretaker_recovered, 0);
    assert!(!state.caretaker_settled);
    assert!(state
        .rows
        .iter()
        .all(|row| row.status == Status::Failed && row.history_id.is_some()));
    assert!(!state.holds_sessions);
    assert_eq!(counts.calls.load(Ordering::SeqCst), 12);
    assert_eq!(counts.peak.load(Ordering::SeqCst), 1);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
    assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
    assert!(rows(&fixture.store)
        .as_object()
        .unwrap()
        .values()
        .all(|row| row["maintenance_read_check_required"] == true));
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn batch29_last_missing_or_renamed_read_case_rejects_before_every_driver() {
    for missing in [true, false] {
        let mut fixture = Fixture::new(12);
        fixture.seed_reads(if missing { 11 } else { 12 });
        if !missing {
            fixture.request.accounts[11]
                .0
                .primary_role
                .as_mut()
                .unwrap()
                .name
                .push_str("-changed");
            fixture.request.accounts[11]
                .1
                .binding
                .as_mut()
                .unwrap()
                .name
                .push_str("-changed");
        }
        let (controller, counts) = setup(None, None);
        let before = fixture.store.snapshot().unwrap().revision;
        assert!(controller
            .start_read_recovery(fixture.request, fixture.store.clone())
            .is_err());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.store.snapshot().unwrap().revision, before);
        assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
    }
}

#[tokio::test]
async fn batch29_stop_while_first_login_disables_schedule_and_keeps_all_cases() {
    let fixture = Fixture::new(12);
    fixture.seed_reads(12);
    let gate = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(gate), None);
    let id = controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .unwrap();
    timeout(Duration::from_secs(3), async {
        while counts.calls.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    controller.stop(&id).unwrap();
    let state = done(&controller).await;
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert_eq!(state.caretaker_recovered, 0);
    assert!(state.rows.iter().all(|row| row.status == Status::Cancelled));
    let stored = fixture.store.snapshot().unwrap();
    assert_eq!(stored.ledger.value()["enabled"], false);
    assert!(stored.pending_id.is_none());
    assert!(rows(&fixture.store)
        .as_object()
        .unwrap()
        .values()
        .all(|row| row["maintenance_read_check_required"] == true));
}

#[tokio::test]
async fn batch29_wrong_role_login_failure_and_panic_cannot_invent_recovery_success() {
    let mut fixture = Fixture::new(3);
    for (index, name) in ["bad", "wrong", "panic"].iter().enumerate() {
        fixture.request.accounts[index].0.account = (*name).into();
        fixture.request.accounts[index].1.account = zeroize::Zeroizing::new((*name).into());
    }
    fixture.seed_reads(3);
    let before = fixture.store.snapshot().unwrap().revision;
    let (controller, counts) = setup(None, None);
    controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .unwrap();
    let state = done(&controller).await;
    assert!(state.rows.iter().all(|row| row.status == Status::Failed));
    assert_eq!(state.caretaker_recovered, 0);
    assert!(!state.holds_sessions);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
}

#[tokio::test]
async fn batch29_recovery_waits_for_original_disconnect_and_shutdown_retains_read_case() {
    let fixture = Fixture::new(1);
    fixture.seed_reads(1);
    let close = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(None, Some(close.clone()));
    controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .unwrap();
    timeout(Duration::from_secs(3), async {
        while controller.snapshot().await.rows[0].status != Status::Failed {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(controller.snapshot().await.active);
    let copy = controller.clone();
    let shutdown = tokio::spawn(async move { copy.shutdown().await });
    timeout(Duration::from_secs(3), async {
        while fixture.store.snapshot().unwrap().ledger.value()["enabled"] == true {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(!shutdown.is_finished());
    close.add_permits(10);
    timeout(Duration::from_secs(5), shutdown)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let state = controller.snapshot().await;
    assert!(!state.active && !state.holds_sessions);
    assert_eq!(state.caretaker_recovered, 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert!(rows(&fixture.store)
        .as_object()
        .unwrap()
        .values()
        .all(|row| row["maintenance_read_check_required"] == true));
}

#[tokio::test]
async fn batch29_retained_login_and_public_modes_do_not_enter_recovery() {
    let fixture = Fixture::new(1);
    fixture.seed_reads(1);
    let mut login = request(fixture.destination.path(), 1, Mode::LoginOnly);
    login.admission = fixture.request.admission.clone();
    let (controller, counts) = setup(None, None);
    let id = controller.start(login).unwrap();
    finished(&controller).await;
    assert!(controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    controller.disconnect_all(&id).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let forged = request(folder.path(), 1, Mode::ReadRecovery);
    assert!(controller.start(forged).is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
}

struct CloseFault {
    inner: Arc<Fake>,
    attempts: Arc<AtomicUsize>,
    failures: usize,
    panic_close: bool,
    panic_cancel: Arc<std::sync::atomic::AtomicBool>,
}
impl Driver for CloseFault {
    fn connect(
        self: Arc<Self>,
        account: LoginAccount,
        cancel: CancellationToken,
    ) -> Operation<LoginSnapshot> {
        self.inner.clone().connect(account, cancel)
    }
    fn run(
        self: Arc<Self>,
        state: LoginSnapshot,
        keys: Vec<String>,
        admission: ExecutionAdmission,
        cancel: CancellationToken,
    ) -> Operation<Batch> {
        self.inner.clone().run(state, keys, admission, cancel)
    }
    fn disconnect(self: Arc<Self>) -> Operation<()> {
        // Also exercise a synchronous trait-method panic, before returning a future.
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        if attempt < self.failures && self.panic_close {
            panic!("synthetic close panic after terminal publication");
        }
        if attempt < self.failures {
            return Box::pin(async { Err("synthetic unconfirmed close".into()) });
        }
        self.inner.clone().disconnect()
    }
    fn snapshot(self: Arc<Self>) -> Operation<LoginSnapshot> {
        self.inner.clone().snapshot()
    }
    fn cancel(&self) {
        assert!(
            !self.panic_cancel.load(Ordering::SeqCst),
            "synthetic synchronous cancel panic"
        );
    }
}
fn close_fault_setup(
    failures: usize,
    panic_close: bool,
    close_gate: Option<Arc<Semaphore>>,
) -> (
    Controller,
    Arc<Counts>,
    Arc<AtomicUsize>,
    Arc<std::sync::atomic::AtomicBool>,
) {
    let counts = Arc::new(Counts::default());
    let attempts = Arc::new(AtomicUsize::new(0));
    let panic_cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shared_counts = counts.clone();
    let shared_attempts = attempts.clone();
    let shared_cancel = panic_cancel.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        Ok(Arc::new(CloseFault {
            inner: Arc::new(Fake {
                counts: shared_counts.clone(),
                state: Mutex::new(LoginSnapshot::default()),
                connect_gate: None,
                close_gate: close_gate.clone(),
            }),
            attempts: shared_attempts.clone(),
            failures,
            panic_close,
            panic_cancel: shared_cancel.clone(),
        }))
    }));
    (controller, counts, attempts, panic_cancel)
}

#[tokio::test]
async fn batch29_terminal_close_panic_is_drained_before_idle_without_replaying_work_or_history() {
    for recovery in [false, true] {
        let fixture = Fixture::new(1);
        fixture.seed_reads(1);
        let before = fixture.store.snapshot().unwrap().revision;
        let gate = Arc::new(Semaphore::new(0));
        let (controller, counts, attempts, _) = close_fault_setup(1, true, Some(gate.clone()));
        let id = if recovery {
            controller
                .start_read_recovery(fixture.request, fixture.store.clone())
                .unwrap()
        } else {
            controller
                .start(request(fixture.destination.path(), 1, Mode::Tasks))
                .unwrap()
        };
        timeout(Duration::from_secs(5), async {
            while attempts.load(Ordering::SeqCst) < 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let published = controller.snapshot().await;
        assert!(published.active && published.holds_sessions && published.rows[0].connected);
        assert!(matches!(
            published.rows[0].status,
            Status::Completed | Status::Failed
        ));
        assert!(published.rows[0].history_id.is_some());
        assert!(controller
            .start(request(fixture.destination.path(), 1, Mode::LoginOnly))
            .is_err());
        assert!(controller.disconnect_all(&id).await.is_err());
        gate.add_permits(1);
        let state = done(&controller).await;
        assert!(!state.active && !state.holds_sessions && !state.rows[0].connected);
        assert!(state.cleanup_error.is_none() && state.caretaker_error.is_none());
        assert_eq!(state.rows[0].history_id, published.rows[0].history_id);
        assert_eq!(state.rows[0].status, published.rows[0].status);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), usize::from(!recovery));
        assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
        assert_eq!(counts.closed.load(Ordering::SeqCst), 1);
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(fixture.store.snapshot().unwrap().revision, before);
        if recovery {
            let history = crate::history::Store::new(
                &fixture.destination.path().join("run-history-v1.sqlite3"),
            )
            .list(&crate::history::Query {
                limit: 10,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(history.rows.len(), 1);
        }
    }
}

#[tokio::test]
async fn batch29_failed_close_retains_original_care_work_and_shutdown_error_until_confirmed_retry()
{
    for panic_close in [false, true] {
        for recovery in [false, true] {
            let fixture = Fixture::new(1);
            if recovery {
                fixture.seed_reads(1);
            }
            let (controller, counts, attempts, _) = close_fault_setup(3, panic_close, None);
            let id = if recovery {
                controller
                    .start_read_recovery(fixture.request, fixture.store.clone())
                    .unwrap()
            } else {
                let plan = fixture.plan();
                controller
                    .start_maintenance(fixture.request, fixture.store.clone(), &plan)
                    .unwrap()
            };
            let state = done(&controller).await;
            assert!(!state.active && state.holds_sessions && state.rows[0].connected);
            assert!(state.cleanup_error.is_some());
            assert!(!state.caretaker_settled);
            assert!(controller.state.lock().unwrap().care_work.is_some());
            assert_eq!(attempts.load(Ordering::SeqCst), 2);
            assert_eq!(counts.closed.load(Ordering::SeqCst), 0);
            assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
            assert_eq!(
                fixture.store.snapshot().unwrap().pending_id.is_none(),
                recovery
            );
            assert!(controller
                .start(request(fixture.destination.path(), 1, Mode::LoginOnly))
                .is_err());
            let history_id = state.rows[0].history_id.clone();
            assert!(history_id.is_some());
            assert!(timeout(Duration::from_secs(5), controller.shutdown())
                .await
                .unwrap()
                .is_err());
            let failed = controller.snapshot().await;
            assert!(!failed.active && !failed.stopping && failed.holds_sessions);
            assert!(failed.rows[0].connected && failed.cleanup_error.is_some());
            assert!(controller.state.lock().unwrap().care_work.is_some());
            assert_eq!(failed.rows[0].history_id, history_id);
            assert_eq!(attempts.load(Ordering::SeqCst), 3);
            controller.disconnect_all(&id).await.unwrap();
            let closed = controller.snapshot().await;
            assert!(!closed.active && !closed.holds_sessions && !closed.rows[0].connected);
            assert!(closed.cleanup_error.is_none());
            assert_eq!(closed.caretaker_settled, !recovery);
            assert!(controller.state.lock().unwrap().care_work.is_none());
            assert_eq!(closed.rows[0].history_id, history_id);
            assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
            assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
            assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
            assert_eq!(counts.closed.load(Ordering::SeqCst), 1);
            assert_eq!(attempts.load(Ordering::SeqCst), 4);
            let current = fixture.store.snapshot().unwrap();
            assert!(current.pending_id.is_none());
            assert_eq!(current.ledger.value()["enabled"], false);
            if recovery {
                assert_eq!(closed.caretaker_recovered, 0);
                assert!(rows(&fixture.store)
                    .as_object()
                    .unwrap()
                    .values()
                    .all(|row| row["maintenance_read_check_required"] == true));
            }
        }
    }
}

#[tokio::test]
async fn batch29_explicit_close_panic_restores_flags_and_keeps_the_retained_login_until_retry() {
    for panic_close in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let (controller, counts, attempts, _) = close_fault_setup(1, panic_close, None);
        let id = controller
            .start(request(folder.path(), 1, Mode::LoginOnly))
            .unwrap();
        finished(&controller).await;
        assert!(controller.disconnect_all(&id).await.is_err());
        let failed = controller.snapshot().await;
        assert!(!failed.active && !failed.stopping && failed.holds_sessions);
        assert!(failed.rows[0].connected && failed.cleanup_error.is_some());
        assert_eq!(counts.connected.load(Ordering::SeqCst), 1);
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        assert!(controller
            .start(request(folder.path(), 1, Mode::Tasks))
            .is_err());
        controller.disconnect_all(&id).await.unwrap();
        let closed = controller.snapshot().await;
        assert!(!closed.active && !closed.holds_sessions && !closed.rows[0].connected);
        assert_eq!(closed.rows[0].status, Status::Disconnected);
        assert!(closed.cleanup_error.is_none());
        assert_eq!(counts.closed.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn batch29_cancel_panic_cannot_poison_controller_or_discard_its_login_connection() {
    let folder = tempfile::tempdir().unwrap();
    let (controller, counts, attempts, panic_cancel) = close_fault_setup(0, false, None);
    let id = controller
        .start(request(folder.path(), 1, Mode::LoginOnly))
        .unwrap();
    finished(&controller).await;
    panic_cancel.store(true, Ordering::SeqCst);
    assert!(controller.shutdown().await.is_err());
    let state = controller.snapshot().await;
    assert!(!state.active && !state.stopping && state.holds_sessions);
    assert!(state.rows[0].connected && state.cleanup_error.is_some());
    assert!(controller.state.lock().is_ok());
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 1);
    panic_cancel.store(false, Ordering::SeqCst);
    controller.disconnect_all(&id).await.unwrap();
    assert!(!controller.snapshot().await.holds_sessions);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn batch29_successful_original_finish_retry_clears_prior_error_and_shutdown_uses_current_state(
) {
    use fs2::FileExt;
    for shutdown in [true, false] {
        let fixture = Fixture::new(1);
        let plan = fixture.plan();
        let gate = Arc::new(Semaphore::new(0));
        let (controller, counts) = setup(None, Some(gate.clone()));
        let id = controller
            .start_maintenance(fixture.request, fixture.store.clone(), &plan)
            .unwrap();
        timeout(Duration::from_secs(5), async {
            while controller.snapshot().await.rows[0].history_id.is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        // Force the original final append to fail after its worker actually disconnects.
        let blocker = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(fixture.destination.path().join("caretaker.lock"))
            .unwrap();
        blocker.try_lock_exclusive().unwrap();
        gate.add_permits(1);
        let failed = done(&controller).await;
        assert!(failed.caretaker_error.is_some() && !failed.caretaker_settled);
        assert!(!failed.holds_sessions && !failed.rows[0].connected);
        assert!(controller.state.lock().unwrap().care_work.is_some());
        assert!(controller
            .start(request(fixture.destination.path(), 1, Mode::LoginOnly))
            .is_err());
        assert!(fixture.store.snapshot().unwrap().pending_id.is_some());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.closed.load(Ordering::SeqCst), 1);
        let history_id = failed.rows[0].history_id.clone().unwrap();
        drop(blocker);
        gate.add_permits(10);
        if shutdown {
            timeout(Duration::from_secs(5), controller.shutdown())
                .await
                .unwrap()
                .unwrap();
        } else {
            controller.disconnect_all(&id).await.unwrap();
            assert!(controller.snapshot().await.caretaker_error.is_none());
            controller.shutdown().await.unwrap();
        }
        let finished = controller.snapshot().await;
        assert!(finished.caretaker_error.is_none() && finished.caretaker_settled);
        assert!(!finished.active && !finished.holds_sessions);
        assert!(controller.state.lock().unwrap().care_work.is_none());
        assert_eq!(
            finished.rows[0].history_id.as_deref(),
            Some(history_id.as_str())
        );
        assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        let history =
            crate::history::Store::new(&fixture.destination.path().join("run-history-v1.sqlite3"))
                .list(&crate::history::Query {
                    limit: 10,
                    ..Default::default()
                })
                .unwrap();
        assert_eq!(history.rows.len(), 1);
        assert_eq!(history.rows[0].id, history_id);
    }
}

#[tokio::test]
async fn batch29_late_stop_before_final_state_publication_cannot_be_erased_by_an_earlier_finish() {
    use fs2::FileExt;
    for explicit_retry in [false, true] {
        let fixture = Fixture::new(1);
        let plan = fixture.plan();
        let gate = Arc::new(Semaphore::new(0));
        let (controller, counts) = setup(None, Some(gate.clone()));
        let id = controller
            .start_maintenance(fixture.request, fixture.store.clone(), &plan)
            .unwrap();
        if explicit_retry {
            timeout(Duration::from_secs(5), async {
                while controller.snapshot().await.rows[0].history_id.is_none() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            let blocker = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(fixture.destination.path().join("caretaker.lock"))
                .unwrap();
            blocker.try_lock_exclusive().unwrap();
            gate.add_permits(1);
            assert!(done(&controller).await.caretaker_error.is_some());
            assert!(!controller.state.lock().unwrap().cancel.is_cancelled());
            drop(blocker);
        }
        let current = controller.clone();
        let run_id = id.clone();
        let store = fixture.store.clone();
        let lock_path = fixture.destination.path().join("caretaker.lock");
        let observed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = observed.clone();
        FINAL_STATE_HOOK.with(|slot| {
            assert!(slot
                .borrow_mut()
                .replace(Box::new(move || {
                    std::thread::spawn(move || {
                        let blocker = std::fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .open(lock_path)
                            .unwrap();
                        blocker.try_lock_exclusive().unwrap();
                        let error = current.stop(&run_id).unwrap_err();
                        assert!(error.contains("托管运行记录正由其他窗口保存"));
                        assert_eq!(store.snapshot().unwrap().ledger.value()["enabled"], true);
                        assert!(current.state.lock().unwrap().cancel.is_cancelled());
                        seen.store(true, Ordering::SeqCst);
                        drop(blocker);
                    })
                    .join()
                    .unwrap();
                }))
                .is_none());
        });
        gate.add_permits(1);
        if explicit_retry {
            controller.disconnect_all(&id).await.unwrap();
        }
        let state = done(&controller).await;
        assert!(observed.load(Ordering::SeqCst));
        assert_eq!(
            fixture.store.snapshot().unwrap().ledger.value()["enabled"],
            false
        );
        assert!(fixture.store.snapshot().unwrap().pending_id.is_none());
        assert!(!state.active && !state.holds_sessions);
        assert!(state.caretaker_settled && state.caretaker_error.is_none());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
        let history =
            crate::history::Store::new(&fixture.destination.path().join("run-history-v1.sqlite3"))
                .list(&crate::history::Query {
                    limit: 10,
                    ..Default::default()
                })
                .unwrap();
        assert_eq!(history.rows.len(), 1);
        assert_eq!(
            state.rows[0].history_id.as_deref(),
            Some(history.rows[0].id.as_str())
        );
    }
}
