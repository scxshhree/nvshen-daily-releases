use crate::{data_generation,desktop_lifecycle,migration_transfer};
use nvshen_core::{accounts, batch, login::service::LoginService, scheduler, settings, settings_backup as archive};
use serde::Serialize;
use std::{collections::BTreeMap,path::PathBuf,sync::Mutex,time::{Duration,Instant}};
use tauri::{AppHandle,Manager,Window};
use tauri_plugin_dialog::{DialogExt,FileDialogBuilder,FilePath};

type Files=BTreeMap<String,Vec<u8>>;
const LIMIT:usize=archive::ARCHIVE_LIMIT;
const TTL:Duration=Duration::from_secs(300);
#[derive(Clone,Debug,PartialEq,Eq)]
struct Owner { folder:PathBuf, revision:Option<String>, accounts:Option<String> }
impl Owner{
    fn read(app:&AppHandle,revision:Option<&str>)->Result<Self,String>{
        let folder=data_generation::folder(app)?;
        let actual=settings::Store::new(folder.join("settings-v1.protected")).snapshot()?.revision;
        if actual.as_deref()!=revision{return Err("设置已经变化，请重新选择备份".into());}
        let accounts=accounts::Store::new(folder.join("accounts-v1.json")).snapshot().map_err(|e|e.to_string())?.revision;
        Ok(Self{folder,revision:actual,accounts})
    }
    fn store(&self)->settings::Store{settings::Store::new(self.folder.join("settings-v1.protected"))}
}
struct Selection { id:uuid::Uuid, owner:Owner, epoch:u64, at:Instant, files:Files }
#[derive(Default)]
pub struct Pending { selected:Mutex<Option<Selection>> }
impl Pending {
    fn clear(&self)->Result<(),String>{*self.selected.lock().map_err(|_|"备份预览不可用")?=None;Ok(())}
    fn discard(&self,token:&str)->Result<(),String>{
        let mut slot=self.selected.lock().map_err(|_|"备份预览不可用")?;
        if slot.as_ref().is_some_and(|s|s.id.to_string()==token){slot.take();}
        Ok(())
    }
    fn stage(&self,owner:Owner,epoch:u64,files:Files)->Result<String,String>{
        let id=uuid::Uuid::new_v4();
        *self.selected.lock().map_err(|_|"备份预览不可用")?=Some(Selection{id,owner,epoch,at:Instant::now(),files});
        Ok(id.to_string())
    }
    fn take(&self,token:&str,owner:&Owner,epoch:u64)->Result<Files,String>{
        let mut slot=self.selected.lock().map_err(|_|"备份预览不可用")?;
        if !slot.as_ref().is_some_and(|s|s.id.to_string()==token){return Err("备份预览已失效".into());}
        let s=slot.take().ok_or("备份预览已失效")?;
        if s.owner!=*owner||s.epoch!=epoch||s.at.elapsed()>TTL{return Err("设置、账号或前台状态已变化，请重新预览".into());}
        Ok(s.files)
    }
}
#[derive(Serialize)]
pub struct Preview{cancelled:bool,files:Vec<String>,token:Option<String>}
pub(super) fn main_window(window:&Window)->Result<(),String>{
    if window.label()!="main"{return Err("请从主窗口打开设置备份".into());}Ok(())
}
pub(super) fn main_file_dialog(app: &AppHandle) -> Result<FileDialogBuilder<tauri::Wry>, String> {
    let dialog = app.dialog().file();
    #[cfg(desktop)]
    {
        let parent = app.get_webview_window("main").ok_or("主窗口已关闭，未打开系统文件选择")?;
        Ok(dialog.set_parent(&parent))
    }
    #[cfg(not(desktop))]
    { Ok(dialog) }
}
fn read(selected:FilePath)->Result<Vec<u8>,String>{
    #[cfg(target_os="android")] if let FilePath::Url(uri)=selected{return tauri_plugin_nvshen_keystore::documents::read_content(uri.as_str(),LIMIT);}
    #[cfg(not(target_os="android"))] if let FilePath::Path(path)=selected{return migration_transfer::read_document(&path,LIMIT);}
    Err("请选择本机系统文件窗口提供的 ZIP 文档".into())
}
pub(super) fn write_zip(selected:FilePath,bytes:&[u8],limit:usize)->Result<(),String>{
    #[cfg(target_os="android")] if let FilePath::Url(uri)=selected{return tauri_plugin_nvshen_keystore::documents::write_new_document(uri.as_str(),bytes,limit);}
    #[cfg(not(target_os="android"))] if let FilePath::Path(path)=selected{
        if !path.extension().and_then(|x|x.to_str()).is_some_and(|x|x.eq_ignore_ascii_case("zip")){return Err("请选择新的 .zip 文件".into());}
        return migration_transfer::write_new_document(&path,bytes,limit);
    }
    Err("请选择本机系统文件窗口提供的新文档".into())
}
fn write(selected:FilePath,bytes:&[u8])->Result<(),String>{write_zip(selected,bytes,LIMIT)}
pub(super) async fn require_idle(app:&AppHandle)->Result<(),String>{
    let login=app.state::<std::sync::Arc<LoginService>>();let batch=app.state::<batch::Controller>();
    let (login,batch_state)=tokio::join!(login.snapshot(),batch.snapshot());
    if login.phase!="idle"||login.connected||login.account.is_some()||batch_state.active||batch_state.stopping
        ||batch_state.holds_sessions||batch_state.rows.iter().any(|r|r.connected)||batch.power_care_owned()
        ||app.state::<nvshen_core::stargod::public::Controller>().has_open_owner("main")
        ||app.state::<scheduler::Controller>().has_live_runs().await?{
        return Err("请先结束当前登录、托管或正在执行的计划，再使用维护工具".into());
    }
    Ok(())
}
pub(super) async fn picker_ready(app:&AppHandle,ticket:desktop_lifecycle::TransferPicker)->Result<u64,String>{
    let end=Instant::now()+Duration::from_secs(10);
    loop{
        if let Some(epoch)=desktop_lifecycle::transfer_picker_foreground(app,ticket)?{return Ok(epoch);}
        if Instant::now()>=end{return Err("系统文件选择后未回到原前台".into());}
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
#[cfg(target_os = "android")]
pub(super) async fn wait_picker_foreground(app: &AppHandle) -> Result<(), String> {
    // SAF returns before the native power worker releases its pause.
    let end = Instant::now() + Duration::from_secs(10);
    while app.state::<desktop_lifecycle::Controller>().foreground_epoch().is_err() {
        if Instant::now() >= end { return Err("尚未恢复原前台".into()); }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}
async fn choose(app:AppHandle,revision:Option<String>,inspect:bool)->Result<Preview,String>{
    desktop_lifecycle::allow_new_work(&app)?;
    let permit=app.state::<migration_transfer::Gate>().begin()?;
    let result=async {
        let pending=app.state::<Pending>();pending.clear()?;
        require_idle(&app).await?;
        let original=Owner::read(&app,revision.as_deref())?;
        let export=if inspect{None}else{
            let store=original.store();let rev=revision.clone();
            Some(tauri::async_runtime::spawn_blocking(move||->Result<_,String>{
                let files=store.backup_files(rev.as_deref())?;
                let bytes=archive::encode(&files)?;
                Ok((files,bytes))
            }).await.map_err(|_|"未能准备设置备份")??)
        };
        let ticket=desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker=app.clone();
        let selected=tauri::async_runtime::spawn_blocking(move||->Result<_,String>{
            let dialog=main_file_dialog(&picker)?.add_filter("设置备份",&["zip"]);
            Ok(if inspect{dialog.set_title("选择设置备份").blocking_pick_file()}
            else{dialog.set_title("保存设置备份").set_file_name("女神日常设置.zip").blocking_save_file()})
        }).await.map_err(|_|"系统文件选择未完成")??;
        let Some(selected)=selected else{return Ok(Preview{cancelled:true,files:vec![],token:None});};
        let epoch=picker_ready(&app,ticket).await?;
        let owner=app.clone();
        tauri::async_runtime::spawn_blocking(move||{
            let current=|expected:&Owner|->Result<(),String>{
                if Owner::read(&owner,revision.as_deref())?!=*expected{return Err("设置或账号来源已变化".into());}Ok(())
            };
            let host=owner.state::<desktop_lifecycle::Controller>();
            desktop_lifecycle::transfer_picker_recheck(&owner,ticket,epoch)?;
            current(&original)?;
            if inspect{
                let files=archive::decode(&read(selected)?)?;
                original.store().preview_backup_restore(revision.as_deref(),&files)?;
                host.while_picker_foreground(ticket,epoch,||{
                    current(&original)?;
                    let names=files.keys().cloned().collect();
                    let token=owner.state::<Pending>().stage(original,epoch,files)?;
                    Ok(Preview{cancelled:false,files:names,token:Some(token)})
                })
            }else{
                let (files,bytes)=export.ok_or("未找到原设置备份")?;
                host.while_picker_foreground(ticket,epoch,||{
                    current(&original)?;
                    let confirmed=original.store().backup_files(revision.as_deref())?;
                    if files!=confirmed{return Err("选择文件期间原配置已变化，未导出".into());}
                    write(selected,&bytes)?;
                    Ok(Preview{cancelled:false,files:files.into_keys().collect(),token:None})
                })
            }
        }).await.map_err(|_|"设置备份文件处理未完成")?
    }.await;
    drop(permit);migration_transfer::release_picker(&app).await;
    #[cfg(target_os="android")]
    if result.as_ref().is_ok_and(|p|p.token.is_some()) && wait_picker_foreground(&app).await.is_err() {
        app.state::<Pending>().clear()?;
        return Err("尚未恢复原前台，设置预览已关闭".into());
    }
    result
}
#[tauri::command]
pub async fn settings_backup_export(window:Window,app:AppHandle,revision:Option<String>)->Result<Preview,String>{
    main_window(&window)?;choose(app,revision,false).await
}
#[tauri::command]
pub async fn settings_backup_inspect(window:Window,app:AppHandle,revision:Option<String>)->Result<Preview,String>{
    main_window(&window)?;choose(app,revision,true).await
}
#[tauri::command]
pub fn settings_backup_discard(window:Window,app:AppHandle,token:String)->Result<(),String>{
    main_window(&window)?;app.state::<Pending>().discard(&token)
}
#[tauri::command]
pub async fn settings_backup_restore(window:Window,app:AppHandle,revision:Option<String>,token:String)->Result<settings::Snapshot,String>{
    main_window(&window)?;desktop_lifecycle::allow_new_work(&app)?;
    let _permit=app.state::<migration_transfer::Gate>().begin_local_write()?;
    let epoch=app.state::<desktop_lifecycle::Controller>().foreground_epoch()?;
    let owner=Owner::read(&app,revision.as_deref())?;
    let files=app.state::<Pending>().take(&token,&owner,epoch)?;
    require_idle(&app).await?;
    let host=app.clone();
    let saved=tauri::async_runtime::spawn_blocking(move||host.state::<desktop_lifecycle::Controller>().while_foreground(epoch,||{
        if Owner::read(&host,revision.as_deref())?!=owner{
            return Err("设置归属已变化，未恢复".into());
        }
        owner.store().restore_backup_files(revision.as_deref(),&files)
    })).await.map_err(|_|"设置恢复未完成")??;
    let refresh=app.clone();let _=app.run_on_main_thread(move||desktop_lifecycle::reload(&refresh));
    Ok(saved)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn owner()->Owner{Owner{folder:"original".into(),revision:Some("a".into()),accounts:Some("b".into())}}
    #[test]fn preview114_binds_original_generation_accounts_settings_foreground_and_exact_bytes(){
        let state=Pending::default();let files=BTreeMap::from([("desktop_settings.json".into(),b"original".to_vec())]);
        for fault in 0..6{
            let mut who=owner();let token=state.stage(who.clone(),3,files.clone()).unwrap();
            let epoch=if fault==4{4}else{3};
            match fault{1=>who.folder="other".into(),2=>who.accounts=None,3=>who.revision=None,
                5=>state.selected.lock().unwrap().as_mut().unwrap().at=Instant::now()-TTL-Duration::from_secs(1),_=>{}};
            if fault==0{assert_eq!(state.take(&token,&who,epoch).unwrap(),files);}else{assert!(state.take(&token,&who,epoch).is_err());}
            assert!(state.take(&token,&owner(),3).is_err());
        }
        let old=state.stage(owner(),3,files.clone()).unwrap();let new=state.stage(owner(),3,files.clone()).unwrap();
        state.discard(&old).unwrap();assert!(state.take(&old,&owner(),3).is_err());assert_eq!(state.take(&new,&owner(),3).unwrap(),files);
        let cancelled=state.stage(owner(),3,files.clone()).unwrap();state.discard(&cancelled).unwrap();assert!(state.take(&cancelled,&owner(),3).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn legacy_zip_still_exports_and_restores_after_disabling_activity_discovery() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings-v1.protected");
        let store = settings::Store::new(path.clone());
        let key = "desktop_settings.json";
        let original = serde_json::json!({"schema":1,"close_to_tray":true,"prevent_sleep":false});
        let files = |desktop: &serde_json::Value| Files::from([(key.to_owned(), serde_json::to_vec(desktop).unwrap())]);
        let first = store.restore_backup_files(None, &files(&original)).unwrap();
        let disabled = store.save_activity_discovery_enabled(first.revision.as_deref(), false).unwrap();
        let backup = archive::encode(&store.backup_files(disabled.revision.as_deref()).unwrap()).unwrap();
        let restored_files = archive::decode(&backup).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&restored_files[key]).unwrap(), original);
        let changed = store.restore_backup_files(disabled.revision.as_deref(), &files(&serde_json::json!({
            "schema":1,"close_to_tray":false,"prevent_sleep":true
        }))).unwrap();
        let restored = store.restore_backup_files(changed.revision.as_deref(), &restored_files).unwrap();
        let reopened = settings::Store::new(path);
        assert_eq!(reopened.snapshot().unwrap().revision, restored.revision);
        assert!(!reopened.snapshot().unwrap().activity_discovery_enabled);
        let desktop = reopened.desktop_preferences().unwrap().options;
        assert!(desktop.close_to_tray && !desktop.prevent_sleep);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_task_zip_restores_preferences_without_replacing_grants_or_omitted_rows() {
        use nvshen_core::{accounts::{Binding, NewAccount}, login::Channel};
        use serde_json::{json, Value};
        use std::fs;

        for imported in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("settings-v1.protected");
            let store = settings::Store::new(path.clone());
            let source = temp.path().join("legacy");
            let old_tasks = serde_json::to_vec(&json!({
                "arena":{"times":2,"max_buy":1,"pick":"first","is_auto":true,"legacy_extra":false},
                "recruit":{"high_times":4},
                "guildwar":{"fight":false,"claim_box":false,"max_fight":0},
                "halidom":{"do":true,"times":4,"per_id":2,"dry_run":false},
                "interstellar":{"do_fight":false},
                "crossarena":{"dry_run":true,"legacy_extra":false},
                "crossladder":{"times":9,"dry_run":true},
                "bag":{"pages":2,"min_num":7,"legacy_extra":false},
                "resources":{"show_zero":true},
                "sign":{"dry_run":true}
            })).unwrap();
            let original = if imported {
                fs::create_dir(&source).unwrap();
                fs::write(source.join("task_params.json"), &old_tasks).unwrap();
                store.import_folder(None, &source).unwrap()
            } else {
                let local = store.create_local_workspace(None).unwrap();
                let saved = store.save_task(local.revision.as_deref(), "guildboss",
                    json!({"allow_local_paid":true})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "guildwar",
                    json!({"fight":false,"claim_box":false,"max_fight":0})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "halidom",
                    json!({"do":true,"times":4,"per_id":2,"dry_run":false})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "interstellar",
                    json!({"do_fight":false})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "crossarena",
                    json!({"times":5,"dry_run":true})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "crossladder",
                    json!({"times":9,"dry_run":true})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "bag",
                    json!({"pages":2,"min_num":7})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "resources",
                    json!({"show_zero":true})).unwrap();
                let saved = store.save_task(saved.revision.as_deref(), "sign",
                    json!({"dry_run":true})).unwrap();
                store.save_task(saved.revision.as_deref(), "recruit",
                    json!({"high_times":4})).unwrap()
            };
            let accounts = temp.path().join("accounts-v1.json");
            let mut account = NewAccount::temporary("zip-fixture".into(), "synthetic-password".into(), Channel::H365);
            account.binding = Some(Binding { rid: 42, server_id: "ns_300".into(), name: "Fixture".into() });
            accounts::Store::new(accounts.clone()).add(None, account).unwrap();
            let ledger = if imported { source.as_path() } else { temp.path() }.join("diamond_spending.sqlite3");
            fs::write(&ledger, b"original unresolved settlement fixture").unwrap();
            let account_bytes = fs::read(&accounts).unwrap();
            let original_source = store.legacy_source().unwrap();
            let zip_bytes = |tasks: &Value| archive::encode(&Files::from([
                ("task_params.json".into(), serde_json::to_vec(tasks).unwrap()),
                ("desktop_settings.json".into(), serde_json::to_vec(&json!({
                    "schema":1, "close_to_tray":false, "prevent_sleep":true
                })).unwrap()),
            ])).unwrap();
            assert_eq!(original.params["arena"]["is_auto"], true);
            let preferences = json!({
                "arena":{"pick":"highest","is_auto":false,"dry_run":true},
                "guildboss":{"formation_type":11},
                "fastcombat":{"stop_on_empty":false},
                "element":{"skip_animation":false},
                "arenateam":{"times":5},
                "arenamany":{"times":3},
                "elitematch":{"times":4},
                "interstellar":{"skip_fight":false},
                "gemrealm":{"list_players":false,"show_detail":true},
                "crossarena":{"times":3},
                "crossladder":{"times":5},
                "bag":{"pages":3},
            });
            let selected = temp.path().join("legacy sparse.zip");
            write(FilePath::Path(selected.clone()), &zip_bytes(&preferences)).unwrap();
            let files = archive::decode(&read(FilePath::Path(selected)).unwrap()).unwrap();
            let before = fs::read(&path).unwrap();
            store.preview_backup_restore(original.revision.as_deref(), &files).unwrap();
            assert_eq!(fs::read(&path).unwrap(), before);
            let saved = store.restore_backup_files(original.revision.as_deref(), &files).unwrap();
            let reopened = settings::Store::new(path.clone());
            let view = reopened.snapshot().unwrap();
            assert_eq!(view.revision, saved.revision);
            for (task, patch) in preferences.as_object().unwrap() {
                let patch = patch.as_object().unwrap();
                for (field, value) in patch {
                    assert_eq!(view.params[task][field], *value, "{task}.{field}");
                }
                let mut expected = original.params[task].as_object().unwrap().clone();
                expected.extend(patch.clone());
                assert_eq!(view.params[task], Value::Object(expected), "{task}");
            }
            for task in ["recruit", "guildwar", "halidom", "pvp", "resources", "sign"] {
                assert_eq!(view.params[task], original.params[task], "{task}");
            }
            assert_eq!(view.selected, original.selected);
            assert_eq!(view.care, original.care);
            assert_eq!(reopened.legacy_source().unwrap(), original_source);
            assert_eq!(fs::read(&accounts).unwrap(), account_bytes);
            assert_eq!(fs::read(&ledger).unwrap(), b"original unresolved settlement fixture");
            if imported { assert_eq!(fs::read(source.join("task_params.json")).unwrap(), old_tasks); }
            assert!(store.preview_backup_restore(original.revision.as_deref(), &files).is_err());
            let revision = view.revision.as_deref();
            let protected = fs::read(&path).unwrap();
            for patch in [
                json!({"arena":{"pick":"not-a-choice"}}),
                json!({"arena":{"is_auto":0}}),
                json!({"arena":{"max_buy":3}}),
                json!({"arena":{"dry_run":false}}),
                json!({"arena":{"legacy_extra":true}}),
                json!({"guildboss":{"formation_type":31}}),
                json!({"guildboss":{"buy_limit":0}}),
                json!({"guildboss":{"allow_local_paid":imported}}),
                json!({"guildsecret":{"allow_guild_spend":true}}),
                json!({"guildwar":{"fight":true,"max_fight":1}}),
                json!({"pvp":{"fight":true}}),
                json!({"halidom":{"times":20}}),
                json!({"element":{"buy_count":true}}),
                json!({"arenamany":{"buy":true}}),
                json!({"interstellar":{"do_fight":true}}),
                json!({"gemrealm":{"show_detail":false,"buy_rob":true}}),
                json!({"gemrealm":{"nemesis_id":42}}),
                json!({"bag":{"pages":4},"crossarena":{"times":4,"dry_run":false}}),
                json!({"crossarena":{"times":6}}),
                json!({"crossladder":{"times":21}}),
                json!({"crossladder":{"dry_run":false}}),
            ] {
                let blocked = archive::decode(&zip_bytes(&patch)).unwrap();
                assert!(reopened.preview_backup_restore(revision, &blocked).is_err(), "{patch}");
                assert!(reopened.restore_backup_files(revision, &blocked).is_err(), "{patch}");
                assert_eq!(fs::read(&path).unwrap(), protected);
            }
            let disabled = reopened.save_task(revision, "elitematch", json!({"times":0})).unwrap();
            let blocked = archive::decode(&zip_bytes(&json!({"elitematch":{"times":3}}))).unwrap();
            assert!(reopened.restore_backup_files(disabled.revision.as_deref(), &blocked).is_err());
            assert_eq!(reopened.snapshot().unwrap().params["elitematch"]["times"], 0);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn original_backup114_zip_interop_and_isolated_restore(){
        use std::fs;
        let path=|key|PathBuf::from(std::env::var_os(key).expect("test document path"));
        let root=path("NVSHEN_BACKUP114_ROOT");let scratch=path("NVSHEN_BACKUP114_INTEROP");
        let scratch=scratch.canonicalize().unwrap();let temp=std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(scratch.parent(),Some(temp.as_path()));assert!(scratch.file_name().unwrap().to_string_lossy().starts_with("nvshen-interop114-"));
        let folder=nvshen_core::migration::generation::folder(&root).unwrap();
        let store=settings::Store::new(folder.join("settings-v1.protected"));
        let revision=std::env::var("NVSHEN_BACKUP114_REVISION").unwrap();
        let files=store.backup_files(Some(&revision)).unwrap();
        let exported=archive::encode(&files).unwrap();assert_eq!(archive::decode(&exported).unwrap(),files);
        write(FilePath::Path(scratch.join("from-native.zip")),&exported).unwrap();
        let imported=archive::decode(&read(FilePath::Path(scratch.join("from-legacy.zip"))).unwrap()).unwrap();
        assert!(imported.contains_key("task_params.json"));
        assert!(imported.contains_key("unattended_settings.json"));
        println!("BACKUP114 nativeSections={} originalPythonSections={}",files.len(),imported.len());
        let changed=archive::decode(&read(FilePath::Path(scratch.join("desktop-only.zip"))).unwrap()).unwrap();
        let owned=tempfile::tempdir().unwrap();let source=owned.path().join("legacy");fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),b"{}").unwrap();
        let file=owned.path().join("settings-v1.protected");
        let isolated=settings::Store::new(file.clone());
        let before=isolated.import_folder(None,&source).unwrap();
        for name in ["accounts-v1.json","free-rewards-v1.sqlite3","run-history-v1.sqlite3","scheduler-v1.json"]{fs::write(owned.path().join(name),b"fixture-original").unwrap();}
        fs::write(source.join("diamond_spending.sqlite3"),b"fixture-original").unwrap();
        let restored=isolated.restore_backup_files(before.revision.as_deref(),&changed).unwrap();
        let reopened=settings::Store::new(file);
        assert_eq!(reopened.snapshot().unwrap().revision,restored.revision);
        assert!(!reopened.desktop_preferences().unwrap().options.close_to_tray);
        assert!(reopened.desktop_preferences().unwrap().options.prevent_sleep);
        for name in ["accounts-v1.json","free-rewards-v1.sqlite3","run-history-v1.sqlite3","scheduler-v1.json"]{assert_eq!(fs::read(owned.path().join(name)).unwrap(),b"fixture-original");}
        assert_eq!(fs::read(source.join("diamond_spending.sqlite3")).unwrap(),b"fixture-original");
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(),b"{}");
        println!("BACKUP114 restoredInIsolatedStore=true productionRestore=false");
    }
}
