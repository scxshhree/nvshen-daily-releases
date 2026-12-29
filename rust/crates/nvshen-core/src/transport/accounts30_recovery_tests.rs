use super::*;
use crate::accounts::{AccountGuard, EditAccount, NewAccount, Store as AccountStore};
use fixture::{input_scenario_with_account_guard, AccountServerHook};

#[derive(Clone)]
struct AccountEdit {
    store: AccountStore,
    revision: String,
    id: String,
}
impl AccountEdit {
    fn apply(&self) {
        self.store
            .edit(
                Some(&self.revision),
                &self.id,
                EditAccount {
                    account: "account".into(),
                    channel: Channel::Gjx,
                    note: "Changed during original read recovery".into(),
                    enabled: true,
                    password: None,
                    clear_binding: false,
                },
            )
            .unwrap();
    }
}

struct Accounts {
    _folder: tempfile::TempDir,
    edit: AccountEdit,
    guard: AccountGuard,
}
impl Accounts {
    fn new(original: &Input) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = AccountStore::new(folder.path().join("accounts.json"));
        let mut account =
            NewAccount::temporary("account".into(), "fixture-password".into(), Channel::Gjx);
        account.binding = Some(Binding::from(original.authority.admission.role()));
        let saved = store.add(None, account).unwrap();
        let id = saved.accounts[0].id.clone();
        let selected = store
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        Self {
            _folder: folder,
            edit: AccountEdit {
                store,
                revision: saved.revision.unwrap(),
                id,
            },
            guard,
        }
    }
}

async fn selected_reader(
    original: &Input,
    store: &Store,
    accounts: &Accounts,
    hook: Option<AccountServerHook>,
) -> (Input, PreparedRead) {
    let (mut fresh, original_prepared) = Box::pin(input_scenario_with_account_guard(
        Entry::Maintenance,
        ActionKind::Assignment,
        ResourceFault::MonitorSnapshot,
        Some(json!({"max_orders":2,"claim_first":false})),
        Some(settings(120, false)),
        accounts.guard.clone(),
        hook,
    ))
    .await;
    assert!(original_prepared
        .account_guard()
        .unwrap()
        .same(&accounts.guard));
    let before = Box::pin(fresh.before()).await.unwrap();
    drop(before);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    fresh.execution = original.execution.clone();
    let prepared = recovery_prepared(&fresh, store)
        .bind_account_guard(Some(accounts.guard.clone()))
        .unwrap();
    assert!(prepared.account_guard().unwrap().same(&accounts.guard));
    (fresh, prepared)
}

fn business_bytes(input: &Input) -> (Vec<Vec<u8>>, Vec<u8>, Option<Vec<u8>>) {
    (
        saved_bytes(input),
        std::fs::read(input.destination.path().join("free-rewards-v1.sqlite3")).unwrap(),
        std::fs::read(input.source.path().join("diamond_spending.sqlite3")).ok(),
    )
}

#[tokio::test]
async fn accounts30_recovery_source_edit_during_native_pool_wait_stops_before_next_read_and_commit()
{
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let accounts = Accounts::new(&original);
    let before = business_bytes(&original);
    let receipts = receipt_states(&original);
    assert!(receipts.iter().all(|(state, _)| state == "confirmed"));
    let head = store.snapshot().unwrap().revision;
    let reached = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = reached.clone();
    let changed = accounts.edit.clone();
    let (fresh, prepared) = Box::pin(selected_reader(
        &original,
        &store,
        &accounts,
        Some(AccountServerHook {
            command: 13017,
            occurrence: 1,
            callback: Box::new(move |_, _| {
                changed.apply();
                observed.store(true, std::sync::atomic::Ordering::SeqCst);
            }),
        }),
    ))
    .await;
    let check = prepared.read_check().unwrap().clone();
    let start = fresh.commands.lock().unwrap().len();
    let (fresh, result) = Box::pin(fresh.recover(original.execution.clone(), prepared)).await;
    assert!(reached.load(std::sync::atomic::Ordering::SeqCst));
    assert!(result.is_err());
    let queries = fresh.commands.lock().unwrap()[start..].to_vec();
    assert_eq!(queries.last(), Some(&13017), "{queries:?}");
    let pool = queries
        .iter()
        .position(|command| *command == 13017)
        .unwrap();
    assert!(queries[pool + 1..].is_empty(), "{queries:?}");
    assert!(writes(&fresh).is_empty());
    assert_eq!(
        accounts.guard.recheck(),
        Err(crate::accounts::Error::Changed)
    );
    check.recheck().unwrap();
    let current = store.snapshot().unwrap();
    assert_eq!(current.revision, head);
    assert_eq!(row(&current, &original)["maintenance_state"], "blocked");
    assert_eq!(
        row(&current, &original)["maintenance_read_check_required"],
        true
    );
    assert_eq!(row(&current, &original)["spent"], 90);
    assert_eq!(row(&current, &original)["spend_day"], day());
    assert_eq!(business_bytes(&original), before);
    assert_eq!(receipt_states(&original), receipts);
    store
        .maintenance_read_check("account", "gjx", fresh.authority.admission.role())
        .unwrap();
    fresh.close().await;
    original.close().await;
}

#[tokio::test]
async fn accounts30_recovery_source_edit_during_real_sql_commit_wait_keeps_original_read_case() {
    let (original, store) = Box::pin(failed(ResourceFault::AssignmentsMonitorLostPool)).await;
    let accounts = Accounts::new(&original);
    let before = business_bytes(&original);
    let receipts = receipt_states(&original);
    let head = store.snapshot().unwrap().revision;
    let (fresh, prepared) = Box::pin(selected_reader(&original, &store, &accounts, None)).await;
    let clock = fresh
        .session
        .observe_clock(&fresh.authority.cancel)
        .await
        .unwrap();
    let scope = RunScope::from_native(
        &fresh.session,
        prepared.role(),
        clock.server_time(&fresh.session).unwrap(),
        &clock,
    )
    .unwrap();
    let admission =
        fresh
            .authority
            .admission
            .bind_recovery_fixture(&prepared, &fresh.session, &scope, &clock);
    let saved = admission.selected_plan(None).unwrap();
    let admission = admission.hold_legacy(&saved).unwrap();
    let check = admission.read_check().unwrap().clone();
    let monitor = Box::pin(fresh.session.read_dispatch_monitor(
        admission,
        fresh.rules.clone(),
        &fresh.authority.cancel,
    ))
    .await
    .unwrap();
    monitor.check_read_case(&check, &fresh.session).unwrap();
    accounts.guard.recheck().unwrap();
    let path = original.destination.path().join("caretaker-events.sqlite3");
    let changed = accounts.edit.clone();
    let waited = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = waited.clone();
    let thread = Arc::new(std::sync::Mutex::new(None));
    let worker = thread.clone();
    crate::care::runtime_store::recovery::set_commit_hook(Box::new(move || {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (busy_tx, busy_rx) = std::sync::mpsc::channel();
        let spawned = std::thread::spawn(move || {
            let mut db = rusqlite::Connection::open(path).unwrap();
            let tx = db.transaction().unwrap();
            let _: i64 = tx
                .query_row("SELECT COUNT(*) FROM caretaker_events", [], |row| {
                    row.get(0)
                })
                .unwrap();
            ready_tx.send(()).unwrap();
            busy_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            changed.apply();
            observed.store(true, std::sync::atomic::Ordering::SeqCst);
            tx.commit().unwrap();
        });
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        crate::receipts::dispatch_claim::schema_boundary::sql_wait_probe::observe_next_existing_open(
            busy_tx,
        )
        .unwrap();
        *worker.lock().unwrap() = Some(spawned);
    }));
    let result = check.apply_monitor(&monitor, &fresh.session);
    thread.lock().unwrap().take().unwrap().join().unwrap();
    assert!(waited.load(std::sync::atomic::Ordering::SeqCst));
    assert!(result.is_err());
    assert_eq!(
        accounts.guard.recheck(),
        Err(crate::accounts::Error::Changed)
    );
    assert!(writes(&fresh).is_empty());
    check.recheck().unwrap();
    let current = store.snapshot().unwrap();
    assert_eq!(current.revision, head);
    assert_eq!(row(&current, &original)["maintenance_state"], "blocked");
    assert_eq!(
        row(&current, &original)["maintenance_read_check_required"],
        true
    );
    assert_eq!(row(&current, &original)["spent"], 90);
    assert_eq!(row(&current, &original)["spend_day"], day());
    assert_eq!(business_bytes(&original), before);
    assert_eq!(receipt_states(&original), receipts);
    Store::new(original.destination.path().join("caretaker.protected"))
        .unwrap()
        .maintenance_read_check("account", "gjx", fresh.authority.admission.role())
        .unwrap();
    fresh.close().await;
    original.close().await;
}
