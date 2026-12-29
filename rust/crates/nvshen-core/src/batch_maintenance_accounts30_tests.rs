fn accounts30_real_selection(fixture: &mut Fixture) -> crate::accounts::Store {
    let store = crate::accounts::Store::new(fixture.destination.path().join("accounts.protected"));
    let mut saved = store.snapshot().unwrap();
    for (summary, login) in fixture.request.accounts.iter() {
        let mut row = crate::accounts::NewAccount::temporary(
            summary.account.clone(),
            login.password.to_string(),
            summary.channel,
        );
        row.binding = summary.primary_role.clone();
        saved = store.add(saved.revision.as_deref(), row).unwrap();
    }
    let ids = saved
        .accounts
        .iter()
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    fixture.request.accounts = store.select_batch(saved.revision.as_deref(), &ids).unwrap();
    store
}

#[tokio::test]
async fn accounts30_maintenance_stale_library_stops_before_factory_and_reservation() {
    let mut fixture = Fixture::new(2);
    let accounts = accounts30_real_selection(&mut fixture);
    let plan = fixture.plan();
    let saved = accounts.snapshot().unwrap();
    accounts
        .remove(saved.revision.as_deref(), &saved.accounts[1].id)
        .unwrap();
    let before = fixture.store.snapshot().unwrap().revision;
    let created = Arc::new(AtomicUsize::new(0));
    let copy = created.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        copy.fetch_add(1, Ordering::SeqCst);
        Err("accounts30 must not create maintenance driver".into())
    }));
    assert!(controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .is_err());
    assert_eq!(created.load(Ordering::SeqCst), 0);
    let state = fixture.store.snapshot().unwrap();
    assert_eq!(state.revision, before);
    assert!(state.pending_id.is_none());
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn accounts30_maintenance_factory_edit_stops_before_reservation() {
    let mut fixture = Fixture::new(1);
    let accounts = accounts30_real_selection(&mut fixture);
    let plan = fixture.plan();
    let before = fixture.store.snapshot().unwrap().revision;
    let counts = Arc::new(Counts::default());
    let copy = counts.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        let saved = accounts.snapshot().unwrap();
        accounts
            .remove(saved.revision.as_deref(), &saved.accounts[0].id)
            .unwrap();
        Ok(Arc::new(Fake {
            counts: copy.clone(),
            state: Mutex::new(LoginSnapshot::default()),
            connect_gate: None,
            close_gate: None,
        }))
    }));
    assert!(controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
    let state = fixture.store.snapshot().unwrap();
    assert_eq!(state.revision, before);
    assert!(state.pending_id.is_none());
    assert!(!controller.snapshot().await.active);
}

#[tokio::test]
async fn accounts30_maintenance_account_edit_at_journal_transaction_rolls_back_reservation() {
    let mut fixture = Fixture::new(1);
    let accounts = accounts30_real_selection(&mut fixture);
    let plan = fixture.plan();
    let before = fixture.store.snapshot().unwrap().revision;
    crate::care::runtime_store::recovery::set_commit_hook(Box::new(move || {
        let saved = accounts.snapshot().unwrap();
        accounts
            .remove(saved.revision.as_deref(), &saved.accounts[0].id)
            .unwrap();
    }));
    let (controller, counts) = setup(None, None);
    assert!(controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
    let state = fixture.store.snapshot().unwrap();
    assert_eq!(state.revision, before);
    assert!(state.pending_id.is_none());
    assert!(!controller.snapshot().await.active);
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn accounts30_maintenance_queued_edit_settles_original_not_started_only() {
    let mut fixture = Fixture::new(3);
    let accounts = accounts30_real_selection(&mut fixture);
    fixture.request.concurrency = 1;
    let plan = fixture.plan();
    let gate = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(gate.clone()), None);
    controller
        .start_maintenance(fixture.request, fixture.store.clone(), &plan)
        .unwrap();
    timeout(Duration::from_secs(3), async {
        while counts.calls.load(Ordering::SeqCst) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let saved = accounts.snapshot().unwrap();
    accounts
        .remove(saved.revision.as_deref(), &saved.accounts[2].id)
        .unwrap();
    gate.add_permits(1);
    let state = done(&controller).await;
    assert!(state.caretaker_settled, "{:?}", state.caretaker_error);
    assert!(state
        .rows
        .iter()
        .all(|row| row.status == Status::Failed && !row.connected));
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    let state = fixture.store.snapshot().unwrap();
    assert!(state.pending_id.is_none());
    assert!(state.ledger.value()["roles"]
        .as_object()
        .unwrap()
        .values()
        .all(|row| {
            row["maintenance_state"] == "done" && row["maintenance_success_at"].is_null()
        }));
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn accounts30_recovery_stale_library_preserves_original_read_cases() {
    let mut fixture = Fixture::new(2);
    let accounts = accounts30_real_selection(&mut fixture);
    fixture.seed_reads(2);
    let before = fixture.store.snapshot().unwrap().revision;
    let original_rows = rows(&fixture.store);
    let saved = accounts.snapshot().unwrap();
    accounts
        .remove(saved.revision.as_deref(), &saved.accounts[0].id)
        .unwrap();
    let (controller, counts) = setup(None, None);
    assert!(controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
    assert_eq!(rows(&fixture.store), original_rows);
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}

#[tokio::test]
async fn accounts30_recovery_queued_source_edit_blocks_next_role_without_clearing_cases() {
    let mut fixture = Fixture::new(3);
    let accounts = accounts30_real_selection(&mut fixture);
    fixture.seed_reads(3);
    let before = fixture.store.snapshot().unwrap().revision;
    let original_rows = rows(&fixture.store);
    let gate = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(gate.clone()), None);
    controller
        .start_read_recovery(fixture.request, fixture.store.clone())
        .unwrap();
    timeout(Duration::from_secs(3), async {
        while counts.calls.load(Ordering::SeqCst) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let saved = accounts.snapshot().unwrap();
    accounts
        .remove(saved.revision.as_deref(), &saved.accounts[2].id)
        .unwrap();
    gate.add_permits(1);
    let state = done(&controller).await;
    assert_eq!(state.caretaker_recovered, 0);
    assert!(state
        .rows
        .iter()
        .all(|row| row.status == Status::Failed && !row.connected));
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.store.snapshot().unwrap().revision, before);
    assert_eq!(rows(&fixture.store), original_rows);
    assert!(!fixture
        .destination
        .path()
        .join("free-rewards-v1.sqlite3")
        .exists());
}
