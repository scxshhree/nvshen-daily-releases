use nvshen_core::batch::{Controller, Mode, Request, Snapshot};
use nvshen_core::login::service::LoginService;
use std::sync::Arc;
use tauri::{Emitter, Manager};

#[path = "batch_auto_gem_repeat.rs"]
pub(crate) mod repeat;
pub(super) use repeat::{disarm_auto_gem_on_exit, start_auto_gem_timer, AutoGemRepeat};

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    pub(super) ids: Vec<String>,
    pub(super) account_revision: Option<String>,
    pub(super) settings_revision: Option<String>,
    pub(super) mode: Mode,
    pub(super) concurrency: usize,
    pub(super) keys: Vec<String>,
    pub(super) spend_token: Option<String>,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RememberedSelection<'a> {
    previous_revision: Option<&'a str>,
    settings: &'a nvshen_core::settings::Snapshot,
}

#[tauri::command]
pub(super) async fn start_account_batch(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    input: Input,
) -> Result<String, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let preparing=app.clone();
    let checked_input = input.clone();
    let (folder, request) = tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&preparing)?;
        let folder = super::execution_data_folder(&preparing)?;
        let accounts = super::accounts::store(&preparing)?
            .select_batch(checked_input.account_revision.as_deref(), &checked_input.ids)
            .map_err(|error| error.to_string())?;
        let admission = super::execution_task_admission_in(&folder, checked_input.settings_revision.as_deref())?;
        super::migration_transfer::admit_new_work(&preparing)?;
        Ok::<_, String>((folder, Request {
            accounts,
            admission,
            mode: checked_input.mode,
            concurrency: checked_input.concurrency,
            keys: checked_input.keys,
        }))
    })
    .await
    .map_err(|_| "批次资料读取未完成")??;
    super::migration_transfer::admit_new_work(&app)?;
    let Some(confirmation) = super::manual_spend::require_batch(&app, &controller, &input, &request.admission, &folder)? else {
        return controller.start(request);
    };
    let original_revision = input.settings_revision.clone();
    let controller = controller.inner().clone();
    let (result, remembered_selection) = super::settings::write_settings(&app, false, "多开启动准备未完成", move |app| {
        let mut remembered_selection = None;
        let result = controller.start_confirmed_tasks(request, |accounts, keys, admission, previous_run| {
            if previous_run != confirmation.previous_run.as_deref() || keys != input.keys {
                return Err("原批次或任务勾选已变化，未启动多开".into());
            }
            let check_owner = || {
                if super::execution_data_folder(app)? != folder {
                    return Err("多开资料目录已变化，未启动多开".into());
                }
                accounts.recheck().map_err(|error| error.to_string())
            };
            check_owner()?;
            let store = nvshen_core::settings::Store::new(folder.join("settings-v1.protected"));
            let original_revision = input.settings_revision.as_deref();
            // Original admission handles belong to the old settings publication.
            drop(admission);
            let saved = store.remember_task_selection(original_revision, keys, check_owner)?;
            let revision = saved.revision.clone();
            remembered_selection = Some(saved);
            let admission = super::execution_task_admission_in(&folder, revision.as_deref())?;
            if admission.manual_spending(keys)? != confirmation.items {
                return Err("消费条件已变化，请重新确认，未启动多开".into());
            }
            check_owner()?;
            Ok(super::observe_manual_daily(app, admission))
        });
        Ok((result, remembered_selection))
    }).await?;
    if let Some(settings) = &remembered_selection {
        let _ = app.emit_to("main", "batch-task-selection-saved", RememberedSelection {
            previous_revision: original_revision.as_deref(), settings,
        });
    }
    result
}

#[tauri::command]
pub async fn start_manual_daily_batch(
    app:tauri::AppHandle,controller:tauri::State<'_,Controller>,
    account_revision:Option<String>,settings_revision:Option<String>,dispatch_refresh_diamonds:bool,
    concurrency:usize,
)->Result<String,String>{
    super::migration_transfer::admit_new_work(&app)?;
    let preparing=app.clone();
    let (folder,accounts,admission)=tauri::async_runtime::spawn_blocking(move||{
        super::migration_transfer::admit_new_work(&preparing)?;
        let folder=super::execution_data_folder(&preparing)?;
        let store=nvshen_core::accounts::Store::new(folder.join("accounts-v1.json"));
        let snapshot=store.snapshot().map_err(|error|error.to_string())?;
        if snapshot.revision!=account_revision{return Err("账号列表已变化，请刷新后确认".into());}
        let mut seen=std::collections::HashSet::new();
        let ids=snapshot.accounts.iter().filter(|row|row.enabled&&seen.insert(row.account.as_str()))
            .map(|row|row.id.clone()).collect::<Vec<_>>();
        if ids.is_empty(){return Err("没有启用的保存账号".into());}
        let accounts=store.select_batch(account_revision.as_deref(),&ids).map_err(|error|error.to_string())?;
        let admission=super::execution_task_admission_in(&folder,settings_revision.as_deref())?;
        Ok::<_,String>((folder,accounts,admission))
    }).await.map_err(|_|"批量日常资料读取未完成")??;
    super::migration_transfer::admit_new_work(&app)?;
    super::require_manual_daily_folder(&folder,&super::execution_data_folder(&app)?)?;
    let admission=super::observe_manual_daily(&app,admission);
    controller.start_manual_daily(accounts,admission,dispatch_refresh_diamonds,concurrency)
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoGemInput {
    ids: Vec<String>,
    account_revision: Option<String>,
    settings_revision: Option<String>,
    dry_run: bool,
    vip_gate: u32,
    buy: bool,
    max_buy: u32,
}

#[tauri::command]
pub async fn start_auto_gem_batch(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    input: AutoGemInput,
) -> Result<String, String> {
    let repeat = app.state::<AutoGemRepeat>();
    let before = repeat.before_manual(&input)?;
    let request = prepare_auto_gem(&app, input).await?;
    repeat.start_manual(before, || {
        start_prepared_auto_gem(&app, &controller, request)
    })
}

fn start_prepared_auto_gem(app: &tauri::AppHandle, controller: &Controller, request: Request) -> Result<String, String> {
    super::migration_transfer::admit_new_work(app)?;
    controller.start_auto_gem(request, app.state::<Arc<LoginService>>().inner().clone())
}

async fn prepare_auto_gem(app: &tauri::AppHandle, input: AutoGemInput) -> Result<Request, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let options = nvshen_core::AutoGemOccupation::new(input.dry_run, input.vip_gate, input.buy, input.max_buy)?;
    let preparing = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&preparing)?;
        let accounts = super::accounts::store(&preparing)?
            .select_batch(input.account_revision.as_deref(), &input.ids)
            .map_err(|error| error.to_string())?;
        let admission = super::execution_task_admission(&preparing, input.settings_revision.as_deref())?
            .for_gem_auto_occupy(options)?;
        super::migration_transfer::admit_new_work(&preparing)?;
        let request = Request { accounts, admission, mode: Mode::Tasks, concurrency: 1, keys: vec!["gemrealm".into()] };
        request.validate_auto_gem()?;
        Ok::<_, String>(request)
    })
    .await
    .map_err(|_| "自动上宝石批次资料读取未完成".to_owned())?
}

#[tauri::command]
pub async fn account_batch_snapshot(
    controller: tauri::State<'_, Controller>,
) -> Result<Snapshot, String> {
    Ok(controller.snapshot().await)
}

#[tauri::command]
pub fn stop_account_batch(
    app: tauri::AppHandle,
    controller: tauri::State<'_, Controller>,
    run_id: String,
) -> Result<(), String> {
    app.state::<AutoGemRepeat>().disarm_if_owned(&run_id)?;
    controller.stop(&run_id)
}

#[tauri::command]
pub async fn disconnect_account_batch(
    controller: tauri::State<'_, Controller>,
    run_id: String,
) -> Result<(), String> {
    controller.disconnect_all(&run_id).await
}
