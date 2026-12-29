use nvshen_core::{
    batch::{Controller, Mode},
    login::service::{LoginService, ManualSpendingScope},
    tasks::{ExecutionAdmission, ManualSpendItem},
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::Manager;
use uuid::Uuid;

const LIFETIME: Duration = Duration::from_secs(120);
const REQUIRED: &str = "本次任务可能消耗鑽石，请先确认消费";
const CHANGED: &str = "消费确认已失效，或任务、角色、账号、连接、设置已变化；未启动任务";
const UNAVAILABLE: &str = "消费确认状态不可用，未启动任务";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preview {
    token: Option<Uuid>,
    items: Vec<ManualSpendItem>,
}

#[derive(Debug, PartialEq, Eq)]
enum Scope {
    Foreground {
        data_folder: PathBuf,
        operation_revision: u64,
        connection: ManualSpendingScope,
        account_revision: Option<String>,
        settings_revision: Option<String>,
        keys: Vec<String>,
        dungeon_lobby: bool,
    },
    Batch {
        data_folder: PathBuf,
        previous_run: Option<String>,
        ids: Vec<String>,
        account_revision: Option<String>,
        settings_revision: Option<String>,
        mode: Mode,
        concurrency: usize,
        keys: Vec<String>,
    },
}

struct Pending {
    token: Uuid,
    opened: Instant,
    scope: Scope,
    items: Vec<ManualSpendItem>,
}

#[derive(Default)]
pub(super) struct Gate {
    foreground: Mutex<Option<Pending>>,
    batch: Mutex<Option<Pending>>,
}

impl Gate {
    fn slot(&self, scope: &Scope) -> &Mutex<Option<Pending>> {
        match scope {
            Scope::Foreground { .. } => &self.foreground,
            Scope::Batch { .. } => &self.batch,
        }
    }

    fn preview(&self, scope: Scope, items: Vec<ManualSpendItem>) -> Result<Preview, String> {
        let mut pending = self.slot(&scope).lock().map_err(|_| UNAVAILABLE)?;
        let token = (!items.is_empty()).then(Uuid::new_v4);
        *pending = token.map(|token| Pending {
            token,
            opened: Instant::now(),
            scope,
            items: items.clone(),
        });
        Ok(Preview { token, items })
    }

    fn consume(&self, scope: &Scope, items: &[ManualSpendItem], token: &str) -> Result<(), String> {
        let token: Uuid = token.parse().map_err(|_| CHANGED)?;
        let mut pending = self.slot(scope).lock().map_err(|_| UNAVAILABLE)?;
        if pending.as_ref().is_none_or(|value| value.token != token) {
            return Err(CHANGED.into());
        }
        let value = pending.take().ok_or(CHANGED)?;
        if value.opened.elapsed() >= LIFETIME || &value.scope != scope || value.items != items {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

async fn prepare_admission(
    app: &tauri::AppHandle,
    revision: Option<String>,
) -> Result<ExecutionAdmission, String> {
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&preparing)?;
        super::execution_task_admission(&preparing, revision.as_deref())
    })
    .await
    .map_err(|_| "消费确认设置读取未完成".to_owned())?
}

async fn foreground_scope(
    app: &tauri::AppHandle,
    service: &LoginService,
    expected: u64,
    generation: u64,
    rid: u32,
    server_id: &str,
    settings_revision: Option<String>,
    keys: Vec<String>,
    dungeon_lobby: bool,
) -> Result<Scope, String> {
    let connection = service.manual_spending_scope(expected, generation, rid, server_id)?;
    let reading = app.clone();
    let (data_folder, account_revision) = tauri::async_runtime::spawn_blocking(move || {
        let data_folder = super::data_generation::folder(&reading)?;
        let account_revision = super::accounts::store(&reading)?.snapshot()
            .map_err(|error| error.to_string())?.revision;
        if super::data_generation::folder(&reading)? != data_folder {
            return Err(CHANGED.into());
        }
        Ok::<_, String>((data_folder, account_revision))
    }).await.map_err(|_| UNAVAILABLE)??;
    super::migration_transfer::admit_new_work(app)?;
    if service.manual_spending_scope(expected, generation, rid, server_id)? != connection {
        return Err(CHANGED.into());
    }
    Ok(Scope::Foreground {
        data_folder,
        operation_revision: expected,
        connection,
        account_revision,
        settings_revision,
        keys,
        dungeon_lobby,
    })
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(super) enum Input {
    Foreground {
        keys: Vec<String>,
        generation: u64,
        rid: u32,
        server_id: String,
        revision: Option<String>,
        dungeon_lobby: Option<bool>,
        preset_key: Option<String>,
    },
    Batch {
        keys: Vec<String>,
        ids: Vec<String>,
        account_revision: Option<String>,
        settings_revision: Option<String>,
        concurrency: usize,
    },
}

#[tauri::command]
pub(super) async fn preview_manual_task_spending(
    app: tauri::AppHandle,
    service: tauri::State<'_, Arc<LoginService>>,
    controller: tauri::State<'_, Controller>,
    input: Input,
) -> Result<Preview, String> {
    super::migration_transfer::admit_new_work(&app)?;
    match input {
        Input::Foreground { keys, generation, rid, server_id, revision, dungeon_lobby, preset_key } => {
            preview_foreground(&app, &service, keys, generation, rid, &server_id, revision, dungeon_lobby == Some(true), preset_key).await
        }
        Input::Batch { keys, ids, account_revision, settings_revision, concurrency } => {
            preview_batch(&app, &controller, super::batch::Input {
                ids, account_revision, settings_revision, mode: Mode::Tasks, concurrency, keys, spend_token: None,
            }).await
        }
    }
}

async fn preview_foreground(
    app: &tauri::AppHandle,
    service: &LoginService,
    keys: Vec<String>,
    generation: u64,
    rid: u32,
    server_id: &str,
    revision: Option<String>,
    dungeon_lobby: bool,
    preset_key: Option<String>,
) -> Result<Preview, String> {
    let expected = service.operation_revision();
    if let Some(key) = preset_key.as_deref() {
        if dungeon_lobby {
            return Err("预设清单不能与副本批次混用".into());
        }
        super::settings::require_current_preset_run(app, revision.as_deref(), key, &keys).await?;
    } else {
        validate_plan(&keys)?;
    }
    let admission = prepare_admission(app, revision.clone()).await?;
    let items = admission.manual_foreground_spending(&keys, dungeon_lobby)?;
    if items.is_empty() {
        super::migration_transfer::admit_new_work(app)?;
        return Ok(Preview { token: None, items });
    }
    let scope = foreground_scope(
        app, service, expected, generation, rid, server_id, revision, keys, dungeon_lobby,
    ).await?;
    app.state::<Gate>().preview(scope, items)
}

pub(super) async fn require_foreground(
    app: &tauri::AppHandle,
    service: &Arc<LoginService>,
    expected: u64,
    generation: u64,
    rid: u32,
    server_id: &str,
    revision: Option<String>,
    keys: &[String],
    dungeon_lobby: bool,
    admission: ExecutionAdmission,
    token: Option<&str>,
    selection: Option<&[String]>,
    saved_selection: &mut Option<nvshen_core::settings::Snapshot>,
) -> Result<ExecutionAdmission, String> {
    if admission.full_approval() {
        if let Some(selection) = selection {
            let scope = foreground_scope(
                app, service, expected, generation, rid, server_id, revision.clone(), keys.to_vec(), dungeon_lobby,
            ).await?;
            drop(admission);
            let snapshot = save_foreground_selection(
                app, service.clone(), &scope, generation, rid, server_id.into(), selection.to_vec(),
            ).await?;
            let saved_revision = snapshot.revision.clone();
            *saved_selection = Some(snapshot);
            let saved = prepare_admission(app, saved_revision).await?;
            if foreground_scope(app, service, expected, generation, rid, server_id, revision, keys.to_vec(), dungeon_lobby).await? != scope {
                return Err(CHANGED.into());
            }
            return Ok(saved);
        }
        return Ok(admission);
    }
    let items = admission.manual_foreground_spending(keys, dungeon_lobby)?;
    let guild_open = items.iter().find_map(|item| item.guild_boss_id.zip(item.guild_vitality));
    match (items.is_empty(), token) {
        (false, None) if guild_open.is_some() => return Err("开启公会秘境需要本次共享活跃消费确认".into()),
        (false, None) => return Err(REQUIRED.into()),
        (true, Some(_)) => return Err(CHANGED.into()),
        _ => {}
    }
    if token.is_none() && selection.is_none() {
        return Ok(admission);
    }
    let scope = foreground_scope(
        app, service, expected, generation, rid, server_id, revision.clone(), keys.to_vec(), dungeon_lobby,
    ).await?;
    if let Some(token) = token {
        app.state::<Gate>().consume(&scope, &items, token)?;
    }
    let admission = if let Some(selection) = selection {
        // A selection-only save changes the settings revision; use it only after consuming the original confirmation.
        drop(admission);
        let snapshot = save_foreground_selection(
            app, service.clone(), &scope, generation, rid, server_id.into(), selection.to_vec(),
        ).await?;
        let saved_revision = snapshot.revision.clone();
        *saved_selection = Some(snapshot);
        let saved = prepare_admission(app, saved_revision).await?;
        if saved.manual_foreground_spending(keys, dungeon_lobby)? != items
            || foreground_scope(app, service, expected, generation, rid, server_id, revision, keys.to_vec(), dungeon_lobby).await? != scope
        {
            return Err(CHANGED.into());
        }
        saved
    } else {
        admission
    };
    if let Some((boss, vitality)) = guild_open {
        admission.for_confirmed_guildsecret_open(boss, vitality)
    } else {
        Ok(admission)
    }
}

async fn save_foreground_selection(
    app: &tauri::AppHandle,
    service: Arc<LoginService>,
    scope: &Scope,
    generation: u64,
    rid: u32,
    server_id: String,
    selection: Vec<String>,
) -> Result<nvshen_core::settings::Snapshot, String> {
    let Scope::Foreground { data_folder, operation_revision, connection, account_revision,
        settings_revision, .. } = scope else { return Err(CHANGED.into()) };
    let data_folder = data_folder.clone();
    let expected = *operation_revision;
    let account_revision = account_revision.clone();
    let revision = settings_revision.clone();
    let current = service.manual_spending_scope(expected, generation, rid, &server_id)?;
    if &current != connection {
        return Err(CHANGED.into());
    }
    super::settings::write_settings(app, false, "任务选择未能保存，未启动任务", move |app| {
        let check = || {
            if super::execution_data_folder(app)? != data_folder
                || super::accounts::store(app)?.snapshot().map_err(|error| error.to_string())?.revision != account_revision
                || service.manual_spending_scope(expected, generation, rid, &server_id)? != current
            {
                return Err(CHANGED.into());
            }
            Ok(())
        };
        check()?;
        let store = nvshen_core::settings::Store::new(data_folder.join("settings-v1.protected"));
        store.remember_task_selection(revision.as_deref(), &selection, check)
    }).await
}

fn batch_scope(app: &tauri::AppHandle, controller: &Controller, input: &super::batch::Input) -> Result<Scope, String> {
    let progress = controller.progress()?;
    if progress.active || progress.stopping || progress.holds_sessions {
        return Err("批次仍在执行或收尾，未启动任务".into());
    }
    Ok(Scope::Batch {
        data_folder: super::execution_data_folder(app)?,
        previous_run: progress.run_id,
        ids: input.ids.clone(),
        account_revision: input.account_revision.clone(),
        settings_revision: input.settings_revision.clone(),
        mode: input.mode,
        concurrency: input.concurrency,
        keys: input.keys.clone(),
    })
}

async fn preview_batch(
    app: &tauri::AppHandle,
    controller: &Controller,
    input: super::batch::Input,
) -> Result<Preview, String> {
    validate_plan(&input.keys)?;
    if !(1..=12).contains(&input.concurrency) || input.ids.is_empty() || input.ids.len() > 1000 {
        return Err("请选择账号，并将并发数设为1至12".into());
    }
    let scope = batch_scope(app, controller, &input)?;
    let reading = app.clone();
    let accounts_revision = input.account_revision.clone();
    let ids = input.ids.clone();
    let revision = input.settings_revision.clone();
    let keys = input.keys.clone();
    let items = tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&reading)?;
        let snapshot = super::accounts::store(&reading)?.snapshot().map_err(|error| error.to_string())?;
        if snapshot.revision != accounts_revision {
            return Err(CHANGED.into());
        }
        let mut seen_ids = std::collections::HashSet::new();
        let mut roles = std::collections::HashSet::new();
        for id in &ids {
            let row = snapshot.accounts.iter().find(|row| row.id == *id && row.enabled && row.has_password)
                .ok_or("批次账号已变化或停用，请刷新账号")?;
            let binding = row.primary_role.as_ref().ok_or("请先绑定全部所选账号的托管角色")?;
            if !seen_ids.insert(id) || !roles.insert((binding.rid, binding.server_id.as_str())) {
                return Err("批次账号或角色重复，请刷新账号".into());
            }
        }
        super::execution_task_admission(&reading, revision.as_deref())?.manual_spending(&keys)
    }).await.map_err(|_| UNAVAILABLE)??;
    super::migration_transfer::admit_new_work(app)?;
    if scope != batch_scope(app, controller, &input)? {
        return Err(CHANGED.into());
    }
    if items.is_empty() {
        return Ok(Preview { token: None, items });
    }
    app.state::<Gate>().preview(scope, items)
}

fn validate_plan(keys: &[String]) -> Result<(), String> {
    let plan = nvshen_core::plan(keys)?;
    if !plan.runnable {
        return Err(plan.reason.into());
    }
    Ok(())
}

pub(super) struct BatchConfirmation {
    pub(super) previous_run: Option<String>,
    pub(super) items: Vec<ManualSpendItem>,
}

pub(super) fn require_batch(
    app: &tauri::AppHandle,
    controller: &Controller,
    input: &super::batch::Input,
    admission: &ExecutionAdmission,
    folder: &std::path::Path,
) -> Result<Option<BatchConfirmation>, String> {
    if input.mode != Mode::Tasks {
        return if input.spend_token.is_none() { Ok(None) } else { Err(CHANGED.into()) };
    }
    if admission.full_approval() {
        return Ok(None);
    }
    let items = admission.manual_spending(&input.keys)?;
    match (items.is_empty(), input.spend_token.as_deref()) {
        (false, None) => return Err(REQUIRED.into()),
        (true, Some(_)) => return Err(CHANGED.into()),
        _ => {}
    }
    let scope = batch_scope(app, controller, input)?;
    let Scope::Batch { data_folder, previous_run, .. } = &scope else { return Err(CHANGED.into()) };
    if data_folder != folder {
        return Err(CHANGED.into());
    }
    if let Some(token) = &input.spend_token {
        app.state::<Gate>().consume(&scope, &items, token)?;
    }
    Ok(Some(BatchConfirmation { previous_run: previous_run.clone(), items }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(keys: &[&str]) -> Scope {
        Scope::Batch {
            data_folder: PathBuf::from("test"),
            previous_run: None,
            ids: vec!["role-a".into()],
            account_revision: Some("accounts-a".into()),
            settings_revision: Some("settings-a".into()),
            mode: Mode::Tasks,
            concurrency: 1,
            keys: keys.iter().map(|key| (*key).into()).collect(),
        }
    }

    fn items() -> Vec<ManualSpendItem> {
        vec![ManualSpendItem { key: "helper".into(), estimated_diamonds: Some(20), guild_boss_id: None, guild_vitality: None }]
    }

    #[test]
    fn manual_spend_token_is_single_use_and_mismatch_of_the_matching_id_consumes_it() {
        let gate = Gate::default();
        let token = gate.preview(batch(&["helper"]), items()).unwrap().token.unwrap().to_string();
        assert!(gate.consume(&batch(&["helper", "date"]), &items(), &token).is_err());
        assert!(gate.consume(&batch(&["helper"]), &items(), &token).is_err());
        let token = gate.preview(batch(&["helper"]), items()).unwrap().token.unwrap().to_string();
        assert!(gate.consume(&batch(&["helper"]), &items(), &token).is_ok());
        assert!(gate.consume(&batch(&["helper"]), &items(), &token).is_err());
    }

    #[test]
    fn manual_spend_token_replaced_expired_or_missing_never_authorizes_start() {
        let gate = Gate::default();
        let token = gate.preview(batch(&["helper"]), items()).unwrap().token.unwrap().to_string();
        let newer = gate.preview(batch(&["helper"]), items()).unwrap().token.unwrap().to_string();
        assert!(gate.consume(&batch(&["helper"]), &items(), &token).is_err());
        assert!(gate.consume(&batch(&["helper"]), &items(), "guess").is_err());
        gate.batch.lock().unwrap().as_mut().unwrap().opened = Instant::now() - LIFETIME;
        assert!(gate.consume(&batch(&["helper"]), &items(), &newer).is_err());
        assert!(gate.preview(batch(&["date"]), Vec::new()).unwrap().token.is_none());
    }

    #[test]
    fn manual_spend_token_does_not_accept_changed_batch_identity_or_amount() {
        let gate = Gate::default();
        for mismatch in 0..7 {
            let token = gate.preview(batch(&["helper"]), items()).unwrap().token.unwrap().to_string();
            let mut changed = batch(&["helper"]);
            let mut changed_items = items();
            let Scope::Batch {
                data_folder, previous_run, ids, account_revision, settings_revision, concurrency, ..
            } = &mut changed else { unreachable!() };
            match mismatch {
                0 => *data_folder = PathBuf::from("other-generation"),
                1 => *previous_run = Some("a batch started in between".into()),
                2 => ids.push("role-b".into()),
                3 => *account_revision = Some("accounts-b".into()),
                4 => *settings_revision = Some("settings-b".into()),
                5 => *concurrency = 2,
                _ => changed_items[0].estimated_diamonds = Some(50),
            }
            assert!(gate.consume(&changed, &changed_items, &token).is_err());
            assert!(gate.consume(&batch(&["helper"]), &items(), &token).is_err());
        }
    }

    #[test]
    fn manual_spend_ipc_uses_the_frontend_shape_and_rejects_authority_fields() {
        use serde_json::json;
        let foreground = json!({
            "kind": "foreground", "keys": ["helper"], "generation": 17, "rid": 7, "serverId": "ns_300",
            "revision": "saved"
        });
        assert!(matches!(serde_json::from_value::<Input>(foreground).unwrap(),
            Input::Foreground { generation: 17, rid: 7, server_id, dungeon_lobby: None, .. } if server_id == "ns_300"));
        let mut batch = json!({
            "kind": "batch", "keys": ["recruit"], "ids": ["role-a"], "accountRevision": "accounts-a",
            "settingsRevision": null, "concurrency": 2
        });
        assert!(matches!(serde_json::from_value::<Input>(batch.clone()).unwrap(),
            Input::Batch { account_revision: Some(revision), settings_revision: None, concurrency: 2, .. }
            if revision == "accounts-a"));
        batch["spendToken"] = json!("spoof");
        assert!(serde_json::from_value::<Input>(batch).is_err());
    }
}
