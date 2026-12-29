use nvshen_core::{
    accounts::{EditAccount, NewAccount, Snapshot, Store},
    login::{
        service::{ForegroundRequestId, LoginService, RoleLookupResult, Snapshot as LoginSnapshot},
        Channel,
    },
};
use serde::Deserialize;
use tauri::Manager;
use super::saved_account_import::{ImportResult, Pending as PendingImport};
#[cfg(target_os = "android")]
use tauri_plugin_dialog::DialogExt;
#[path = "saved_account_stonedun.rs"]
mod stonedun_saved;

pub(super) fn store(app: &tauri::AppHandle) -> Result<Store, String> {
    let folder =
        if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--preview-selfcheck") {
            let folder = std::env::current_exe()
                .map_err(|_| "自检目录不可用")?
                .parent()
                .ok_or("自检目录不可用")?
                .join("preview-check")
                .join(format!("accounts-{}", std::process::id()));
            folder
        } else {
            super::data_generation::folder(app)?
        };
    Ok(Store::new(folder.join("accounts-v1.json")))
}

fn write_epoch(app: &tauri::AppHandle) -> Result<u64, String> {
    super::migration_transfer::admit_new_work(app)?;
    app.state::<super::desktop_lifecycle::Controller>().foreground_epoch()
}

fn guarded_write(
    gate: &super::migration_transfer::Gate,
    host: &super::desktop_lifecycle::Controller,
    epoch: u64,
    resolve: impl FnOnce() -> Result<Store, String>,
    write: impl FnOnce(Store) -> Result<Snapshot, nvshen_core::accounts::Error>,
) -> Result<Snapshot, String> {
    let _permit = gate.begin_local_write()?;
    let store = resolve()?;
    host.while_foreground(epoch, || write(store).map_err(|err| err.to_string()))
}

fn write_account(
    app: &tauri::AppHandle,
    epoch: u64,
    write: impl FnOnce(Store) -> Result<Snapshot, nvshen_core::accounts::Error>,
) -> Result<Snapshot, String> {
    guarded_write(
        &app.state::<super::migration_transfer::Gate>(),
        &app.state::<super::desktop_lifecycle::Controller>(),
        epoch,
        || store(app),
        write,
    )
}

#[tauri::command]
pub async fn saved_accounts(app: tauri::AppHandle) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || store(&app)?.snapshot().map_err(|e| e.to_string()))
        .await
        .map_err(|_| "账号读取未完成".to_owned())?
}

#[tauri::command]
pub async fn saved_account_role_cache(
    app: tauri::AppHandle, revision: Option<String>, id: String,
) -> Result<nvshen_core::accounts::RoleCache, String> {
    tauri::async_runtime::spawn_blocking(move || {
        store(&app)?.saved_role_cache(revision.as_deref(), &id).map_err(|e| e.to_string())
    }).await.map_err(|_| "旧版角色缓存读取未完成".to_owned())?
}

#[tauri::command]
pub async fn query_saved_account_roles(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    revision: Option<String>,
    ids: Vec<String>,
    request_id: ForegroundRequestId,
) -> Result<RoleLookupResult, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let store = store(&app)?;
    super::migration_transfer::admit_new_work(&app)?;
    request_id.run(service.query_saved_account_roles(store, revision, ids)).await
}

#[tauri::command]
pub async fn add_saved_account(
    app: tauri::AppHandle,
    revision: Option<String>,
    account: String,
    password: String,
    channel: Channel,
    note: Option<String>,
) -> Result<Snapshot, String> {
    let epoch = write_epoch(&app)?;
    let mut new = NewAccount::temporary(account, password, channel);
    new.note = note.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        write_account(&app, epoch, |store| store.add(revision.as_deref(), new))
    })
    .await
    .map_err(|_| "账号保存未完成".to_owned())?
}

#[tauri::command]
pub async fn save_current_account(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    revision: Option<String>,
    generation: u64,
) -> Result<Snapshot, String> {
    let epoch = write_epoch(&app)?;
    let new = service.account_for_explicit_save(generation).await?;
    tauri::async_runtime::spawn_blocking(move || {
        write_account(&app, epoch, |store| store.add(revision.as_deref(), new))
    })
    .await
    .map_err(|_| "账号保存未完成".to_owned())?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditInput {
    account: String,
    channel: Channel,
    note: String,
    enabled: bool,
    password: Option<String>,
    clear_binding: bool,
}

#[tauri::command]
pub async fn edit_saved_account(
    app: tauri::AppHandle,
    revision: Option<String>,
    id: String,
    edit: EditInput,
) -> Result<Snapshot, String> {
    let epoch = write_epoch(&app)?;
    let edit = EditAccount {
        account: edit.account,
        channel: edit.channel,
        note: edit.note,
        enabled: edit.enabled,
        password: edit.password.map(zeroize::Zeroizing::new),
        clear_binding: edit.clear_binding,
    };
    tauri::async_runtime::spawn_blocking(move || {
        write_account(&app, epoch, |store| store.edit(revision.as_deref(), &id, edit))
    })
    .await
    .map_err(|_| "账号保存未完成".to_owned())?
}

#[tauri::command]
pub async fn remove_saved_account(
    app: tauri::AppHandle,
    revision: Option<String>,
    id: String,
) -> Result<Snapshot, String> {
    let epoch = write_epoch(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        write_account(&app, epoch, |store| store.remove(revision.as_deref(), &id))
    })
    .await
    .map_err(|_| "账号移除未完成".to_owned())?
}

#[tauri::command]
pub async fn remove_saved_accounts(
    app: tauri::AppHandle,
    revision: Option<String>,
    ids: Vec<String>,
) -> Result<Snapshot, String> {
    let epoch = write_epoch(&app)?;
    super::settings::admit_idle_settings_change(&app).await?;
    tauri::async_runtime::spawn_blocking(move || {
        write_account(&app, epoch, |store| store.remove_selected(revision.as_deref(), &ids))
    })
    .await
    .map_err(|_| "批量移除账号未完成".to_owned())?
}

#[cfg(desktop)]
#[tauri::command]
pub async fn import_saved_accounts(
    window: tauri::Window,
    app: tauri::AppHandle,
    revision: Option<String>,
    default_channel: Option<Channel>,
) -> Result<Option<ImportResult>, String> {
    use super::{desktop_lifecycle, migration_transfer, settings_backup};

    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin()?;
    let result = async {
        app.state::<PendingImport>().clear()?;
        settings_backup::require_idle(&app).await?;
        let ticket = desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker = app.clone();
        let selected = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
            Ok(settings_backup::main_file_dialog(&picker)?.set_title("导入旧账号")
                .add_filter("账号文件", &["json"]).blocking_pick_file())
        }).await.map_err(|_| "系统文件选择未完成")??;
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|_| "请选择本地账号文件")?;
        let epoch = settings_backup::picker_ready(&app, ticket).await?;
        settings_backup::require_idle(&app).await?;
        let owner = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let store = store(&owner)?;
            owner.state::<desktop_lifecycle::Controller>().while_picker_foreground(ticket, epoch, || {
                let planned = store.prepare_legacy_import(
                    revision.as_deref(), &path, default_channel.unwrap_or(Channel::Gjx),
                ).map_err(|error| error.to_string())?;
                owner.state::<PendingImport>().review_or_commit(&store, epoch, planned).map(Some)
            })
        }).await.map_err(|_| "账号导入未完成")?
    }.await;
    drop(permit);
    migration_transfer::release_picker(&app).await;
    result
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn import_saved_accounts(
    window: tauri::Window,
    app: tauri::AppHandle,
    revision: Option<String>,
    default_channel: Option<Channel>,
) -> Result<Option<ImportResult>, String> {
    use super::{desktop_lifecycle, migration_transfer, settings_backup};

    settings_backup::main_window(&window)?;
    migration_transfer::admit_new_work(&app)?;
    let permit = app.state::<migration_transfer::Gate>().begin()?;
    let result = async {
        app.state::<PendingImport>().clear()?;
        settings_backup::require_idle(&app).await?;
        let store = store(&app)?;
        let ticket = desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker = app.clone();
        let selected = tauri::async_runtime::spawn_blocking(move || {
            picker.dialog().file().set_title("导入旧账号")
                .add_filter("账号文件", &["json"]).blocking_pick_file()
        }).await.map_err(|_| "系统文件选择未完成")?;
        let Some(selected) = selected else { return Ok(None) };
        let tauri_plugin_dialog::FilePath::Url(uri) = selected else {
            return Err("请选择系统文件窗口提供的账号 JSON 文件".into());
        };
        let epoch = settings_backup::picker_ready(&app, ticket).await?;
        let owner = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            desktop_lifecycle::transfer_picker_recheck(&owner, ticket, epoch)?;
            let (name, bytes) = tauri_plugin_nvshen_keystore::documents::read_account_import(
                uri.as_str(), nvshen_core::accounts::LEGACY_ACCOUNT_IMPORT_MAX_BYTES,
            ).map_err(|_| "未能读取所选的账号 JSON 文件，账号库未修改")?;
            owner.state::<desktop_lifecycle::Controller>().while_picker_foreground(ticket, epoch, || {
                let planned = store.prepare_portable_legacy_import(
                    revision.as_deref(), &bytes, &name, default_channel.unwrap_or(Channel::Gjx),
                ).map_err(|error| error.to_string())?;
                owner.state::<PendingImport>().review_or_commit(&store, epoch, planned).map(Some)
            })
        }).await.map_err(|_| "账号导入未完成")?
    }.await;
    drop(permit);
    migration_transfer::release_picker(&app).await;
    result
}

#[cfg(all(mobile, not(target_os = "android")))]
#[tauri::command]
pub async fn import_saved_accounts(
    app:tauri::AppHandle,revision:Option<String>,default_channel:Option<Channel>,
)->Result<Option<ImportResult>,String>{
    let _=(app,revision,default_channel);
    Err("移动版请在设置的跨设备迁移中导入加密包，保留账号、角色绑定和交易记录".into())
}

#[tauri::command]
pub async fn query_saved_account(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    id: String,
    revision: Option<String>,
) -> Result<LoginSnapshot, String> {
    super::migration_transfer::admit_new_work(&app)?;
    let preparing=app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        super::migration_transfer::admit_new_work(&preparing)?;
        let selected=stonedun_saved::selected(&preparing, revision.as_deref(), &id)?;
        super::migration_transfer::admit_new_work(&preparing)?;
        Ok::<_,String>(selected)
    })
    .await
    .map_err(|_| "账号读取未完成".to_owned())??;
    super::migration_transfer::admit_new_work(&app)?;
    let (snapshot, binding) = match selected {
        stonedun_saved::SavedSelection::Bound(selected, binding) => {
            (service.query_original_saved_roles(selected).await?, Some(binding))
        }
        stonedun_saved::SavedSelection::Unbound(account) => {
            let snapshot = service.query_roles(
                account.account.to_string(), account.password.to_string(),
                account.channel, None,
            ).await?;
            (snapshot, None)
        }
    };
    if let Some(binding) = binding {
        if !bound_role_returned(&snapshot, &binding) {
            service.disconnect().await;
            return Err("本次未返回已绑定角色，未进入其他角色".into());
        }
    }
    Ok(snapshot)
}

fn bound_role_returned(snapshot: &LoginSnapshot, binding: &nvshen_core::accounts::Binding) -> bool {
    snapshot
        .roles
        .iter()
        .any(|r| r.rid == binding.rid && r.server_id == binding.server_id && r.name == binding.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn account_write_is_exclusive_with_migration_and_rejects_a_stale_foreground() {
        use crate::{desktop_lifecycle::Controller, migration_transfer::Gate};
        use std::fs;

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("accounts-v1.json");
        let store = Store::new(path.clone());
        let gate = Gate::default();
        let host = Controller::default();
        let epoch = host.foreground_epoch().unwrap();
        let saved = guarded_write(&gate, &host, epoch, || Ok(store.clone()), |store| {
            assert!(gate.begin().is_err(), "migration must wait for account publication");
            store.add(None, NewAccount::temporary("fixture".into(), "local".into(), Channel::Gjx))
        }).unwrap();
        let original = fs::read(&path).unwrap();
        let permit = gate.begin().unwrap();
        assert!(guarded_write(&gate, &host, epoch, || panic!("must not resolve store"),
            |_| panic!("must not write")).is_err());
        drop(permit);
        assert!(guarded_write(&gate, &host, epoch.wrapping_add(1), || Ok(store.clone()),
            |_| panic!("must not write from a stale foreground")).is_err());
        assert!(!gate.active(), "rejected request must release its permit");
        gate.restore_pause(None);
        assert!(guarded_write(&gate, &host, epoch, || panic!("must not resolve paused store"),
            |_| panic!("must not write")).is_err());
        assert_eq!(store.snapshot().unwrap().revision, saved.revision);
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    fn pinned_login_needs_role_server_and_name_without_level_substitution() {
        let binding = nvshen_core::accounts::Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        };
        let mut snapshot = LoginSnapshot::default();
        snapshot.roles.push(nvshen_core::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        });
        assert!(bound_role_returned(&snapshot, &binding));
        for change in [
            nvshen_core::accounts::Binding {
                rid: 8,
                ..binding.clone()
            },
            nvshen_core::accounts::Binding {
                server_id: "ns_471".into(),
                ..binding.clone()
            },
            nvshen_core::accounts::Binding {
                name: "Other".into(),
                ..binding.clone()
            },
        ] {
            assert!(!bound_role_returned(&snapshot, &change));
        }
    }
}

#[tauri::command]
pub async fn bind_saved_account(
    app: tauri::AppHandle,
    service: tauri::State<'_, std::sync::Arc<LoginService>>,
    revision: Option<String>,
    id: String,
    generation: u64,
    rid: u32,
    server_id: String,
) -> Result<Snapshot, String> {
    let epoch = write_epoch(&app)?;
    let (account, channel, binding) = service
        .verified_binding(generation, rid, &server_id)
        .await?;
    tauri::async_runtime::spawn_blocking(move || {
        write_account(&app, epoch, |store| store.bind(revision.as_deref(), &id, &account, channel, binding))
    })
    .await
    .map_err(|_| "角色绑定未完成".to_owned())?
}
