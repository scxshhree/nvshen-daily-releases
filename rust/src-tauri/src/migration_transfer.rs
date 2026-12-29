use nvshen_core::{
    batch::Controller as Batch,
    login::service::LoginService,
    migration::{self, TransferSummary},
    stargod::public::Controller as StarGod,
};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::FilePath;
use zeroize::Zeroizing;
#[path = "migration_transfer_files.rs"]
mod files;
pub(crate) use files::{read_document,write_new_document};
#[path = "migration_transfer_model.rs"]
mod model;
pub use model::Gate;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    password: String,
    source_stopped: bool,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    busy: bool,
    paused: bool,
    restart_required: bool,
    error: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    #[serde(flatten)]
    summary: TransferSummary,
    restart_required: bool,
}
impl Gate {
    fn view(&self) -> View {
        View {
            busy: self.busy(),
            paused: self.paused(),
            restart_required: self.restart_required(),
            error: self.error(),
        }
    }
}
pub fn active(app: &tauri::AppHandle) -> bool {
    app.try_state::<Gate>().is_some_and(|gate| gate.active())
}
/// Recheck immediately before a native owner starts, including after blocking
/// account/settings preparation. The transfer Gate stays active throughout a
/// GUI resume commit even while native power barriers are temporarily released.
pub(super) fn admit_new_work(app:&tauri::AppHandle)->Result<(),String>{
    if let Some(gate)=app.try_state::<Gate>(){gate.admit_new_work()?;}
    #[cfg(windows)]
    nvshen_core::legacy_attach::require_ready(&crate::data_generation::root(app)?)?;
    super::desktop_lifecycle::allow_new_work(app)
}
pub fn initialize(app: &tauri::AppHandle) {
    let restored = crate::data_generation::root(app)
        .map_err(|error|startup_error("app-data-root",error))
        .and_then(|root| {
            #[cfg(windows)]
            nvshen_core::legacy_attach::recover(&root)
                .map_err(|error|startup_error("legacy-attach",error))?;
            let result=migration::generation::source_hold(&root);
            #[cfg(all(debug_assertions,target_os="android"))]
            if result.is_err(){debug_android_source_hold(&root);}
            result.map_err(|error|startup_error("source-hold",error))
        });
    let gate=app.state::<Gate>();
    let paused=restore_startup(&gate,restored);
    // Public state only: no paths, account summaries, protected bytes or inputs.
    // The normal debug launch logs the same actual View returned by IPC.
    #[cfg(debug_assertions)]
    if let Ok(snapshot)=serde_json::to_string(&gate.view()){eprintln!("[migration-startup] {snapshot}");}
    if !paused{return;}
    app.state::<std::sync::Arc<LoginService>>().begin_power_pause();
    app.state::<Batch>().begin_power_pause();
    app.state::<StarGod>().begin_power_pause();
    crate::scheduler::pause(&app);
}
/// Failure-only diagnostics in the real Android process. Logs public path/OS
/// metadata only; never reads protected bytes or changes the startup decision.
#[cfg(all(debug_assertions,target_os="android"))]
fn debug_android_source_hold(root:&std::path::Path){
    let path=root.join("transfer-source-hold.protected");
    eprintln!("[migration-startup-fs] {}",serde_json::json!({"appDataDir":root,"absolute":root.is_absolute()}));
    for ancestor in path.ancestors(){
        let detail=match std::fs::symlink_metadata(ancestor){
            Ok(metadata)=>serde_json::json!({"path":ancestor,"operation":"symlink_metadata","kind":
                if metadata.file_type().is_symlink(){"symlink"}else if metadata.is_dir(){"directory"}else if metadata.is_file(){"file"}else{"other"}}),
            Err(error)=>serde_json::json!({"path":ancestor,"operation":"symlink_metadata","errorKind":format!("{:?}",error.kind()),"rawOsError":error.raw_os_error()}),
        };
        eprintln!("[migration-startup-fs] {detail}");
    }
    let detail=match std::fs::File::open(&path){
        Ok(file)=>match file.metadata(){
            Ok(metadata)=>serde_json::json!({"path":path,"operation":"open","opened":true,"isFile":metadata.is_file()}),
            Err(error)=>serde_json::json!({"path":path,"operation":"opened_metadata","errorKind":format!("{:?}",error.kind()),"rawOsError":error.raw_os_error()}),
        },
        Err(error)=>serde_json::json!({"path":path,"operation":"open","errorKind":format!("{:?}",error.kind()),"rawOsError":error.raw_os_error()}),
    };
    eprintln!("[migration-startup-fs] {detail}");
}
fn startup_error(stage:&str,error:String)->String{
    #[cfg(debug_assertions)]
    {format!("启动迁移检查 [{stage}]：{error}")}
    #[cfg(not(debug_assertions))]
    {let _=stage;error}
}
fn restore_startup(gate:&Gate,restored:Result<bool,String>)->bool{
    let error = match restored {
        Ok(false) => return false,
        Ok(true) => None,
        Err(error) => Some(error),
    };
    gate.restore_pause(error);
    true
}
fn changed(app: &tauri::AppHandle) {
    let _ = app.emit("migration-transfer-changed", app.state::<Gate>().view());
}
#[tauri::command]
pub fn migration_snapshot(gate: tauri::State<'_, Gate>) -> View {
    gate.view()
}

fn secret(input: Input) -> Result<Zeroizing<String>, String> {
    let password = Zeroizing::new(input.password);
    if !input.source_stopped {
        return Err("请先停止原设备上的托管与同一角色运行，并勾选确认".into());
    }
    if !migration::envelope::valid_password(password.as_str()) {
        return Err("迁移密码需为 12 至 1024 字节".into());
    }
    Ok(password)
}
fn choose(app: &tauri::AppHandle, importing: bool) -> Result<Option<FilePath>, String> {
    let dialog = crate::settings_backup::main_file_dialog(app)?
        .add_filter("女神日常加密迁移包", &["nvtransfer"]);
    Ok(if importing {
        dialog.set_title("选择加密迁移包").blocking_pick_file()
    } else {
        dialog
            .set_title("保存加密迁移包（使用新文件名）")
            .set_file_name("女神日常迁移.nvtransfer")
            .blocking_save_file()
    })
}
fn read(selected: FilePath) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "android")]
    {
        match selected {
            FilePath::Url(uri) => tauri_plugin_nvshen_keystore::documents::read_content(
                uri.as_str(),
                files::MAX_PACKAGE_BYTES,
            ),
            FilePath::Path(_) => Err("Android迁移文件必须由系统文件选择器提供content URI".into()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        match selected {
            FilePath::Path(path) => files::read(&path),
            FilePath::Url(_) => Err("当前设备迁移需要选择本地普通文件".into()),
        }
    }
}
fn write(selected: FilePath, sealed: &[u8]) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        match selected {
            FilePath::Url(uri) => tauri_plugin_nvshen_keystore::documents::write_new_content(
                uri.as_str(),
                sealed,
                files::MAX_PACKAGE_BYTES,
            ),
            FilePath::Path(_) => Err("Android迁移文件必须由系统文件选择器提供content URI".into()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        match selected {
            FilePath::Path(path) => files::write_new(&path, sealed),
            FilePath::Url(_) => Err("当前设备迁移需要选择本地新文件".into()),
        }
    }
}
async fn main_thread<T: Send + 'static>(
    app: &tauri::AppHandle,
    work: impl FnOnce(tauri::AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let owner = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(work(owner));
    })
    .map_err(|_| "迁移窗口线程不可用")?;
    rx.await.map_err(|_| "迁移窗口线程已关闭")?
}
async fn pause(app: &tauri::AppHandle, permit: &model::Permit,
    ticket:super::desktop_lifecycle::TransferPicker) -> Result<u64, String> {
    // A SAF Activity result may arrive before Tauri delivers native Resumed.
    // Wait for that original foreground pair without reopening gameplay work.
    let end=tokio::time::Instant::now()+std::time::Duration::from_secs(10);
    let epoch=loop{
        let ready=main_thread(app,move|app|super::desktop_lifecycle::transfer_picker_foreground(&app,ticket)).await?;
        if let Some(epoch)=ready{break epoch;}
        if tokio::time::Instant::now()>=end{return Err("系统文件选择器尚未恢复原生前台，本机未开始迁移".into());}
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    };
    permit.quiesce()?;
    let owner = app.clone();
    main_thread(app, move |app| {
        super::desktop_lifecycle::transfer_picker_recheck(&app,ticket,epoch)?;
        app.state::<std::sync::Arc<LoginService>>().begin_power_pause();
        app.state::<Batch>().begin_power_pause();
        app.state::<StarGod>().begin_power_pause();
    crate::scheduler::pause(&app);
        Ok(())
    })
    .await?;
    let login = owner.state::<std::sync::Arc<LoginService>>();
    let batch = owner.state::<Batch>();
    let star = owner.state::<StarGod>();
    drain(&login, &batch, &star).await?;
    crate::scheduler::drain(app).await?;
    // A newer native pause/exit while the old service drained revokes this
    // selection. The same original epoch must still be in the foreground.
    main_thread(app,move|app|super::desktop_lifecycle::transfer_picker_recheck(&app,ticket,epoch)).await?;
    changed(app);
    Ok(epoch)
}
pub(super) async fn release_picker(app:&tauri::AppHandle){
    // Caller drops its choosing permit first. This only schedules the original
    // clean+five-second power worker; it never resumes services directly.
    let _=main_thread(app,|app|{super::desktop_lifecycle::transfer_released(&app);Ok(())}).await;
    changed(app);
}
async fn drain(login: &LoginService, batch: &Batch, star: &StarGod) -> Result<(), String> {
    star.drain_power_pause().await;
    let (_, closed) = tokio::join!(login.drain_power_pause(), batch.drain_power_pause());
    closed?;
    if batch.power_care_owned() {
        return Err("全天托管仍持有原运行请求，请先停止托管后再迁移；本机连接保持暂停".into());
    }
    Ok(())
}
#[tauri::command]
pub async fn export_migration_package(
    app: tauri::AppHandle,
    input: Input,
) -> Result<Option<Summary>, String> {
    transfer(app, input, false).await
}
#[tauri::command]
pub async fn import_migration_package(
    app: tauri::AppHandle,
    input: Input,
) -> Result<Option<Summary>, String> {
    transfer(app, input, true).await
}

enum TransferWork {
    Import(migration::PreparedImport),
    Export(FilePath, Zeroizing<String>),
}

fn prepare_selected_import(
    selected: FilePath,
    password: Zeroizing<String>,
    permit: model::Permit,
) -> Result<(TransferWork, model::Permit), String> {
    let sealed = read(selected)?;
    let package = migration::prepare_import(&sealed, &password)?;
    Ok((TransferWork::Import(package), permit))
}

async fn transfer(
    app: tauri::AppHandle,
    input: Input,
    importing: bool,
) -> Result<Option<Summary>, String> {
    let password = secret(input)?;
    let gate = app.state::<Gate>();
    let permit = if importing { gate.begin_import()? } else { gate.begin()? };
    let returning = permit.returning();
    let ticket=match main_thread(&app,|app|super::desktop_lifecycle::transfer_picker_begin(&app)).await{
        Ok(ticket)=>ticket,Err(error)=>{drop(permit);release_picker(&app).await;return Err(error);}
    };
    let picker = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || choose(&picker, importing))
        .await.map_err(|_| "迁移文件选择未完成".to_owned()).and_then(|result| result);
    let selected = match picked {
        Ok(value)=>value,
        Err(error)=>{
            drop(permit);release_picker(&app).await;
            return Err(error);
        }
    };
    let Some(selected) = selected else {
        drop(permit);release_picker(&app).await;
        return Ok(None);
    };
    let (work, permit) = if importing {
        // A rejected envelope releases the chooser without starting a new source hold.
        match tauri::async_runtime::spawn_blocking(move || prepare_selected_import(selected, password, permit)).await{
            Ok(Ok(prepared))=>prepared,
            Ok(Err(error))=>{release_picker(&app).await;return Err(error);},
            Err(_)=>{release_picker(&app).await;return Err("迁移包读取未完成".into());}
        }
    } else {
        (TransferWork::Export(selected, password), permit)
    };
    let epoch = match pause(&app, &permit,ticket).await {
        Ok(epoch)=>epoch,
        Err(error)=>{
            drop(permit);
            release_picker(&app).await;
            return Err(error);
        }
    };
    let owner = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let (root, scope) = crate::data_generation::transfer_root(&owner)?;
        let host=owner.state::<super::desktop_lifecycle::Controller>();
        let guard=||host.picker_publication_guard(ticket,epoch);
        let summary = match work {
            TransferWork::Import(package) =>
                migration::import_prepared_scoped(&root,scope,package,returning,guard),
            TransferWork::Export(selected,password) =>
                migration::export_scoped(&root,scope,&password,|sealed|write(selected,sealed),guard),
        }?;
        permit.finish(importing);
        Ok::<_, String>(summary)
    })
    .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => {
            release_picker(&app).await;
            return Err("迁移未完成，本机连接保持暂停".into());
        }
    };
    match result {
        Ok(summary) => {
            // The worker has already published the gate state. Queue cleanup
            // without retaining the GUI thread's reply in the command future.
            let queued = app.clone();
            let _ = app.run_on_main_thread(move || super::desktop_lifecycle::transfer_released(&queued));
            changed(&app);
            if importing {
                let _ = app.emit("migration-data-changed", ());
            }
            Ok(Some(Summary {
                summary,
                restart_required: importing,
            }))
        }
        Err(error) => {
            release_picker(&app).await;
            Err(error)
        }
    }
}
#[tauri::command]
pub async fn migration_resume_device(app: tauri::AppHandle) -> Result<View, String> {
    #[cfg(windows)]
    nvshen_core::legacy_attach::require_ready(&crate::data_generation::root(&app)?)?;
    let permit = app.state::<Gate>().resume()?;
    let login = app.state::<std::sync::Arc<LoginService>>();
    let batch = app.state::<Batch>();
    let star = app.state::<StarGod>();
    if let Err(error)=crate::scheduler::drain(&app).await{drop(permit);changed(&app);return Err(error);}
    if let Err(error) = drain(&login, &batch, &star).await {
        drop(permit);
        changed(&app);
        return Err(error);
    }
    main_thread(&app, move |app| {
        let result = (|| {
            let root = crate::data_generation::root(&app)?;
            if app.state::<Batch>().power_care_owned() {
                return Err("请先停止保留的全天托管请求，再恢复本机运行".into());
            }
            resume_commit(
                permit,
                || super::desktop_lifecycle::transfer_resume(&app),
                || migration::generation::clear_source_hold(&root),
                || {
                    app.state::<std::sync::Arc<LoginService>>().begin_power_pause();
                    app.state::<Batch>().begin_power_pause();
                    app.state::<StarGod>().begin_power_pause();
                    crate::scheduler::pause(&app);
                },
            )?;
            super::desktop_lifecycle::transfer_released(&app);
            Ok(app.state::<Gate>().view())
        })();
        changed(&app);
        result
    })
    .await
}
/// Publish the service, durable hold and gate transitions on the GUI thread.
/// Losing the IPC receiver must not undo the gate state after the hold clears.
pub(super) fn resume_commit(
    permit: model::Permit,
    resume:impl FnOnce()->Result<(),String>,
    clear_hold:impl FnOnce()->Result<(),String>,
    pause:impl FnOnce(),
)->Result<(),String>{
    resume()?;
    if let Err(error)=clear_hold(){pause();return Err(error);}
    permit.resumed();
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn wrong_import_password_can_retry_in_the_same_process_without_clearing_a_source_hold() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        std::fs::create_dir(&source).unwrap();
        let account = nvshen_core::accounts::NewAccount::temporary(
            "import-fixture".into(), "synthetic-password".into(), nvshen_core::login::Channel::Gjx,
        );
        nvshen_core::accounts::Store::new(source.join("accounts-v1.json")).add(None, account).unwrap();
        let path = fixture.path().join("fixture.nvtransfer");
        let password = "fixture-transfer-password";
        migration::export(&source, password, |sealed| {
            std::fs::write(&path, sealed).map_err(|err| err.to_string())
        }).unwrap();

        for returning in [false, true] {
            let gate = Gate::default();
            if returning { gate.restore_pause(None); }
            let result = prepare_selected_import(
                FilePath::Path(path.clone()), Zeroizing::new("wrong-fixture-password".into()),
                gate.begin_import().unwrap(),
            );
            assert!(result.is_err());
            assert_eq!(gate.paused(), returning);
            assert!(!gate.busy());

            let (work, permit) = prepare_selected_import(
                FilePath::Path(path.clone()), Zeroizing::new(password.into()),
                gate.begin_import().unwrap(),
            ).unwrap();
            assert!(matches!(work, TransferWork::Import(_)));
            assert_eq!(permit.returning(), returning);
            assert!(gate.busy());
            drop(permit);
            assert_eq!(gate.paused(), returning);
        }
        assert!(migration::generation::source_hold(&source).unwrap());
    }
    #[test]
    fn startup_reads_actual_absent_hold_and_leaves_native_gate_open(){
        let root=tempfile::tempdir().unwrap();
        let gate=Gate::default();
        assert!(!restore_startup(&gate,migration::generation::source_hold(root.path())));
        assert!(!gate.active()&&!gate.paused()&&!gate.busy()&&gate.error().is_none());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(),0);
    }
    #[test]
    fn startup_true_hold_or_public_resolution_error_keeps_native_gate_paused(){
        let held=Gate::default();assert!(restore_startup(&held,Ok(true)));
        assert!(held.active()&&held.paused()&&held.error().is_none());
        let failed=Gate::default();
        let original=startup_error("app-data-root","应用数据目录不可用".into());
        assert!(restore_startup(&failed,Err(original.clone())));
        assert_eq!(failed.error(),Some(original));
        assert!(failed.active()&&failed.paused()&&failed.admit_new_work().is_err());
    }
    #[test]
    fn ipc_input_rejects_paths_and_requires_explicit_original_device_stop() {
        assert!(serde_json::from_value::<Input>(
            serde_json::json!({"password":"abcdefghijkl","sourceStopped":true,"path":"arbitrary"})
        )
        .is_err());
        assert!(secret(Input {
            password: "abcdefghijkl".into(),
            source_stopped: false
        })
        .is_err());
        assert!(secret(Input {
            password: "short".into(),
            source_stopped: true
        })
        .is_err());
        assert!(secret(Input {
            password: "甲乙丙丁".into(),
            source_stopped: true
        })
        .is_ok());
        assert!(secret(Input {
            password: "abcdef\0ghijkl".into(),
            source_stopped: true
        })
        .is_err());
    }
    #[tokio::test]
    async fn original_service_pause_drains_and_discards_old_login_without_reconnect() {
        let login = LoginService::new().unwrap();
        let batch = Batch::new();
        let star = StarGod::default();
        login.begin_power_pause();
        batch.begin_power_pause();
        star.begin_power_pause();
        drain(&login, &batch, &star).await.unwrap();
        assert!(!login.snapshot().await.connected);
        assert!(login.snapshot().await.selected.is_none());
        assert!(batch.power_is_paused());
        assert!(!batch.power_care_owned());
    }
}
