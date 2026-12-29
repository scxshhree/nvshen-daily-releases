use nvshen_core::{
    accounts::{Snapshot as Accounts, Store as AccountStore},
    batch::{Controller, Mode, Request, Snapshot, Status},
    legacy_attach,
    migration::generation,
    settings::Store as SettingsStore,
    tasks::ExecutionAdmission,
};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

#[path = "daily_cli_args.rs"]
mod args;

// Settings on other modules can authorize purchases or consume paid balances.
// Keep that interactive authorization in the application for now.
const TASKS: &[&str] = &[
    "resources",
    "gapscan",
    "bag",
    "hangji",
    "sign",
    "dailygift",
    "7day",
    "yueka",
    "online",
    "mail",
    "friendenergy",
    "actbox",
    "fund",
    "vipgift",
    "dramabox",
    "eliteclaim",
    "actdaily",
    "actchest",
    "7goal",
    "7goallev",
    "vediolike",
    "mainquest",
    "feat",
    "dailytask",
];

pub fn invoke(identifier: &str) -> Option<i32> {
    use std::io::Write;
    let command = args::parse(std::env::args_os().skip(1))?;
    let (result, code) = match command {
        Ok(args::Command::Help) => (json!({"usage": args::USAGE, "supportedTasks": TASKS}), 0),
        Ok(command) => match windows_root(identifier)
            .and_then(|root| dispatch(&root, command, Controller::new))
        {
            Ok(result) => result,
            Err(error) => (json!({"error": error}), 1),
        },
        Err(error) => (json!({"error": error}), 2),
    };
    let mut output = std::io::stdout().lock();
    if serde_json::to_writer(&mut output, &result).is_err() || writeln!(output).is_err() {
        return Some(1);
    }
    Some(code)
}

fn windows_root(identifier: &str) -> Result<std::path::PathBuf, &'static str> {
    let roaming = std::env::var_os("APPDATA").ok_or("appDataUnavailable")?;
    let root = std::path::PathBuf::from(roaming).join(identifier);
    if !root.is_absolute() || !root.is_dir() {
        return Err("appDataUnavailable");
    }
    Ok(root)
}

fn dispatch(
    root: &Path,
    command: args::Command,
    make_controller: impl FnOnce() -> Controller,
) -> Result<(Value, i32), &'static str> {
    legacy_attach::require_ready(root).map_err(|_| "workspaceRecoveryRequired")?;
    if generation::source_hold(root).map_err(|_| "workspaceUnavailable")? {
        return Err("workspaceMigrationPaused");
    }
    let folder = generation::folder(root).map_err(|_| "workspaceUnavailable")?;
    let accounts = AccountStore::new(folder.join("accounts-v1.json"));
    let saved = accounts.snapshot().map_err(|_| "accountStoreUnavailable")?;
    let (selection, execute) = match command {
        args::Command::List => return Ok((account_list(&saved), 0)),
        args::Command::Plan(selection) => (selection, false),
        args::Command::Run(selection) => (selection, true),
        args::Command::Help => unreachable!(),
    };
    check_selection(&saved, &selection)?;
    if !execute {
        return Ok((
            json!({"mode": "plan", "accountIds": selection.ids, "tasks": selection.keys,
            "concurrency": selection.concurrency}),
            0,
        ));
    }

    generation::initialize_active_store_locks(root).map_err(|_| "workspaceUnavailable")?;
    let settings = SettingsStore::new(folder.join("settings-v1.protected"));
    let settings_revision = settings
        .snapshot()
        .map_err(|_| "settingsUnavailable")?
        .revision;
    if settings_revision.is_none() {
        return Err("workspaceNotInitialized");
    }
    let accounts = accounts
        .select_batch(saved.revision.as_deref(), &selection.ids)
        .map_err(|_| "accountSelectionUnavailable")?;
    let admission = ExecutionAdmission::load(
        &settings,
        settings_revision.as_deref(),
        &folder.join("free-rewards-v1.sqlite3"),
    )
    .map_err(|_| "taskSettingsUnavailable")?;
    if !admission
        .manual_spending(&selection.keys)
        .map_err(|_| "taskSettingsUnavailable")?
        .is_empty()
    {
        return Err("interactiveConfirmationRequired");
    }
    let _store = generation::write_lease(&folder.join("settings-v1.protected"))
        .map_err(|_| "workspaceBusyOrChanged")?;
    if generation::folder(root).map_err(|_| "workspaceUnavailable")? != folder
        || generation::source_hold(root).map_err(|_| "workspaceUnavailable")?
    {
        return Err("workspaceBusyOrChanged");
    }
    let request = Request {
        accounts,
        admission,
        mode: Mode::Tasks,
        keys: selection.keys,
        concurrency: selection.concurrency,
    };
    // Keep socket heartbeats running while the batch performs synchronous journal checks.
    #[cfg(windows)]
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    #[cfg(windows)]
    builder.worker_threads(2);
    #[cfg(not(windows))]
    let mut builder = tokio::runtime::Builder::new_current_thread();
    let runtime = builder
        .enable_all()
        .build()
        .map_err(|_| "batchRuntimeUnavailable")?;
    runtime.block_on(run_batch(make_controller(), request))
}

fn check_selection(accounts: &Accounts, selection: &args::Selection) -> Result<(), &'static str> {
    if selection
        .keys
        .iter()
        .any(|key| !TASKS.contains(&key.as_str()))
    {
        return Err("taskRequiresApplicationOrIsUnsupported");
    }
    let mut roles = std::collections::HashSet::new();
    for id in &selection.ids {
        let row = accounts
            .accounts
            .iter()
            .find(|row| row.id == *id)
            .filter(|row| row.enabled && row.has_password)
            .ok_or("accountNotReady")?;
        let role = row.primary_role.as_ref().ok_or("accountNotReady")?;
        if !roles.insert((role.rid, role.server_id.as_str())) {
            return Err("duplicateRole");
        }
    }
    Ok(())
}

fn account_list(accounts: &Accounts) -> Value {
    let rows: Vec<_> = accounts.accounts.iter().map(|row| {
        let role_id = row.primary_role.as_ref().map(|role| role.rid);
        json!({"id": row.id, "roleId": role_id, "ready": row.enabled && row.has_password && role_id.is_some()})
    }).collect();
    json!({"accounts": rows, "supportedTasks": TASKS})
}

async fn run_batch(controller: Controller, request: Request) -> Result<(Value, i32), &'static str> {
    let run_id = controller.start(request).map_err(|_| "batchNotStarted")?;
    loop {
        let state = controller
            .progress()
            .map_err(|_| "batchProgressUnavailable")?;
        if state.run_id.as_deref() != Some(run_id.as_str()) {
            return Err("batchProgressUnavailable");
        }
        if !state.active {
            let cleanup = state.cleanup_error.is_none() && !state.holds_sessions;
            let completed = cleanup
                && state
                    .rows
                    .iter()
                    .all(|row| row.status == Status::Completed && row.history_error.is_none());
            return Ok((batch_report(&state, cleanup), if completed { 0 } else { 3 }));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn batch_report(state: &Snapshot, cleanup: bool) -> Value {
    let rows: Vec<_> = state.rows.iter().map(|row| {
        let outcomes: Vec<_> = row.results.iter().map(|task| json!({
            "task": task.task, "kind": task.kind, "done": task.done,
            "remainingRewards": task.remaining_rewards,
        })).collect();
        json!({"id": row.id, "status": row.status, "outcomes": outcomes,
            "remaining": row.remaining, "historyId": row.history_id,
            "historyError": row.history_error.is_some(), "resultNeedsVerification": row.status == Status::Pending})
    }).collect();
    json!({"runId": state.run_id, "concurrency": state.concurrency, "rows": rows, "cleanupComplete": cleanup})
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvshen_core::{
        accounts::{Binding, Summary},
        batch::Row,
        login::Channel,
    };

    #[test]
    fn reports_never_include_account_details_or_raw_errors() {
        let role = Binding {
            rid: 12,
            server_id: "server-sensitive".into(),
            name: "role-sensitive".into(),
        };
        let account = Summary {
            id: "id".into(),
            account: "account-sensitive".into(),
            channel: Channel::Gjx,
            note: "note-sensitive".into(),
            enabled: true,
            primary_role: Some(role.clone()),
            has_password: true,
        };
        let list = account_list(&Accounts {
            revision: Some("revision-sensitive".into()),
            accounts: vec![account],
        });
        assert_eq!(
            list["accounts"][0],
            json!({"id":"id","roleId":12,"ready":true})
        );
        assert!(!list.to_string().contains("sensitive"));

        let row = Row {
            id: "id".into(),
            account: "account-sensitive".into(),
            channel: Channel::Gjx,
            role,
            status: Status::Pending,
            phase: "phase-sensitive".into(),
            connected: false,
            detail: "detail-sensitive".into(),
            results: vec![nvshen_core::history::Outcome {
                task: "mail".into(),
                kind: nvshen_core::free_rewards::Kind::Failed,
                done: 0,
                remaining_rewards: 0,
                detail: "result-sensitive".into(),
                observations: vec![],
            }],
            steps: vec![],
            remaining: vec!["mail".into()],
            history_id: Some("entry".into()),
            history_error: Some("error-sensitive".into()),
            resources_queried: 0,
        };
        let out = batch_report(
            &Snapshot {
                rows: vec![row],
                ..Snapshot::default()
            },
            true,
        );
        assert_eq!(out["rows"][0]["resultNeedsVerification"], json!(true));
        assert_eq!(out["rows"][0]["outcomes"][0]["task"], json!("mail"));
        assert!(!out.to_string().contains("sensitive"));
    }

    #[test]
    fn unsafe_or_unknown_task_is_rejected_before_account_access() {
        let accounts = Accounts {
            revision: None,
            accounts: vec![],
        };
        for key in ["dispatch", "recruit", "arena", "malformed"] {
            let selection = args::Selection {
                ids: vec!["id".into()],
                keys: vec![key.into()],
                concurrency: 12,
            };
            assert_eq!(
                check_selection(&accounts, &selection),
                Err("taskRequiresApplicationOrIsUnsupported")
            );
        }
        assert!(TASKS
            .iter()
            .all(|key| nvshen_core::tasks::ENABLED.contains(key)));
    }

    #[test]
    fn run_reports_a_held_account_without_opening_a_connection() {
        use nvshen_core::{accounts::NewAccount, login::lease::Lease};

        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let leases = dir.join("leases");
        SettingsStore::new(dir.join("settings-v1.protected"))
            .create_local_workspace(None)
            .unwrap();
        let account = AccountStore::new(dir.join("accounts-v1.json"))
            .add(
                None,
                NewAccount {
                    account: "fixture-not-real".into(),
                    password: "fixture-password".to_owned().into(),
                    channel: Channel::Gjx,
                    note: String::new(),
                    enabled: true,
                    binding: Some(Binding {
                        rid: 7,
                        server_id: "ns_300".into(),
                        name: "Fixture".into(),
                    }),
                },
            )
            .unwrap()
            .accounts
            .remove(0);
        let held = Lease::account(&leases, &account.account, account.channel).unwrap();
        let (report, code) = dispatch(
            dir,
            args::Command::Run(args::Selection {
                ids: vec![account.id.clone()],
                keys: vec!["resources".into()],
                concurrency: 12,
            }),
            || Controller::with_lease_root(leases),
        )
        .unwrap();
        assert_eq!(code, 3);
        assert_eq!(report["cleanupComplete"], true);
        assert_eq!(report["rows"][0]["id"], account.id);
        assert_eq!(report["rows"][0]["status"], "failed");
        assert_eq!(report["rows"][0]["remaining"], json!(["resources"]));
        assert!(report["rows"][0]["historyId"].is_string());
        assert!(!report.to_string().contains(&account.account));
        drop(held);
    }
}
