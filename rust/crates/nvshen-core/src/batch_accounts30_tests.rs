use super::*;
use crate::accounts::{EditAccount, NewAccount, Store as Accounts};

fn saved_accounts(folder: &std::path::Path, count: usize) -> (Accounts, crate::accounts::Snapshot) {
    let store = Accounts::new(folder.join("accounts.protected"));
    let mut saved = store.snapshot().unwrap();
    for index in 0..count {
        let mut account = NewAccount::temporary(
            format!("accounts30-batch-{index}"),
            format!("accounts30-password-{index}"),
            Channel::Gjx,
        );
        account.binding = Some(Binding {
            rid: index as u32 + 1,
            server_id: "ns_300".into(),
            name: format!("Accounts Thirty {index}"),
        });
        saved = store.add(saved.revision.as_deref(), account).unwrap();
    }
    (store, saved)
}

fn selected_request(
    folder: &std::path::Path,
    store: &Accounts,
    saved: &crate::accounts::Snapshot,
    mode: Mode,
) -> Request {
    let mut plan = request(folder, 0, mode);
    let ids = saved
        .accounts
        .iter()
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    plan.accounts = store.select_batch(saved.revision.as_deref(), &ids).unwrap();
    plan
}

fn edit_saved(store: &Accounts, saved: &crate::accounts::Snapshot, index: usize) {
    let row = &saved.accounts[index];
    store
        .edit(
            saved.revision.as_deref(),
            &row.id,
            EditAccount {
                account: row.account.clone(),
                channel: row.channel,
                note: "accounts30 original queue invalidated".into(),
                enabled: row.enabled,
                password: None,
                clear_binding: false,
            },
        )
        .unwrap();
}

#[tokio::test]
async fn accounts30_stale_original_selection_fails_before_any_driver_factory() {
    let folder = tempfile::tempdir().unwrap();
    let (store, saved) = saved_accounts(folder.path(), 2);
    let plan = selected_request(folder.path(), &store, &saved, Mode::LoginOnly);
    edit_saved(&store, &saved, 1);
    let created = Arc::new(AtomicUsize::new(0));
    let observed = created.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        observed.fetch_add(1, Ordering::SeqCst);
        Err("accounts30 factory must not be reached".into())
    }));
    assert!(controller.start(plan).is_err());
    assert_eq!(created.load(Ordering::SeqCst), 0);
    assert!(!controller.snapshot().await.active);
    assert!(!folder.path().join("free-rewards-v1.sqlite3").exists());
}

#[tokio::test]
async fn accounts30_source_edit_in_factory_is_rechecked_before_publication() {
    let folder = tempfile::tempdir().unwrap();
    let (store, saved) = saved_accounts(folder.path(), 1);
    let plan = selected_request(folder.path(), &store, &saved, Mode::LoginOnly);
    let counts = Arc::new(Counts::default());
    let copied = counts.clone();
    let controller = Controller::with_factory(Arc::new(move || {
        edit_saved(&store, &saved, 0);
        Ok(Arc::new(Fake {
            counts: copied.clone(),
            state: Mutex::new(LoginSnapshot::default()),
            connect_gate: None,
            close_gate: None,
        }))
    }));
    assert!(controller.start(plan).is_err());
    assert_eq!(counts.calls.load(Ordering::SeqCst), 0);
    let state = controller.snapshot().await;
    assert!(!state.active);
    assert!(!state.holds_sessions);
    assert!(state.rows.is_empty());
}

#[tokio::test]
async fn accounts30_queued_roles_stop_after_source_edit_without_new_login() {
    let folder = tempfile::tempdir().unwrap();
    let (store, saved) = saved_accounts(folder.path(), 3);
    let mut plan = selected_request(folder.path(), &store, &saved, Mode::LoginOnly);
    plan.concurrency = 1;
    let gate = Arc::new(Semaphore::new(0));
    let (controller, counts) = setup(Some(gate.clone()), None);
    let id = controller.start(plan).unwrap();
    timeout(Duration::from_secs(3), async {
        while counts.calls.load(Ordering::SeqCst) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    edit_saved(&store, &saved, 2);
    gate.add_permits(1);
    let state = finished(&controller).await;
    assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counts.runs.load(Ordering::SeqCst), 0);
    assert!(state
        .rows
        .iter()
        .skip(1)
        .all(|row| row.status == Status::Failed && !row.connected));
    assert!(!folder.path().join("free-rewards-v1.sqlite3").exists());
    controller.disconnect_all(&id).await.unwrap();
    assert_eq!(counts.connected.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn accounts30_bad_last_real_store_binding_returns_no_selection_or_factory() {
    let folder = tempfile::tempdir().unwrap();
    let (store, saved) = saved_accounts(folder.path(), 3);
    let row = &saved.accounts[2];
    let saved = store
        .edit(
            saved.revision.as_deref(),
            &row.id,
            EditAccount {
                account: row.account.clone(),
                channel: row.channel,
                note: row.note.clone(),
                enabled: false,
                password: None,
                clear_binding: false,
            },
        )
        .unwrap();
    let ids = saved
        .accounts
        .iter()
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    assert!(store.select_batch(saved.revision.as_deref(), &ids).is_err());
    assert!(!folder.path().join("free-rewards-v1.sqlite3").exists());
}
