//! Local file-menu actions. Native state owns the directory; IPC supplies no path.
use crate::{desktop_lifecycle,migration_transfer,settings_backup};
use nvshen_core::{accounts::Store as AccountStore,diagnostics,settings::Store as SettingsStore};
use serde::{Deserialize,Serialize};
use std::path::{Path,PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::FilePath;

#[cfg(windows)]
#[path = "clipboard_windows.rs"]
mod clipboard_windows;

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct View{supported:bool,directory:Option<String>}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogRow { time:String, name:String, state:LogState, detail:String }

#[derive(Deserialize)]
#[serde(rename_all="lowercase")]
enum LogState { Success, Warning, Error }

const LOG_LIMIT:usize=1024*1024;
const SOURCE_ERROR:&str="会话日志的账号资料无法核实，未保存";
pub(super) const CLIPBOARD_BYTES: usize = 256 * 1024;

#[tauri::command]
pub async fn application_write_clipboard(
    window: tauri::Window, app: tauri::AppHandle, text: String,
) -> Result<(), String> {
    if window.label() != "main" || text.is_empty() || text.len() > CLIPBOARD_BYTES || text.contains('\0') {
        return Err("复制内容无效或过长".into());
    }
    migration_transfer::admit_new_work(&app)?;
    #[cfg(target_os = "android")]
    return tauri_plugin_nvshen_keystore::write_clipboard_text(&app, &text).await;
    #[cfg(windows)]
    {
        let epoch = app.state::<desktop_lifecycle::Controller>().foreground_epoch()?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let owner = app.clone();
        app.run_on_main_thread(move || {
            let result = migration_transfer::admit_new_work(&owner).and_then(|()| {
                owner.state::<desktop_lifecycle::Controller>().while_foreground(epoch, || {
                    let hwnd = window.hwnd().map_err(|_| "主窗口已关闭，未复制")?;
                    clipboard_windows::write_text(hwnd.0, &text)
                })
            });
            let _ = tx.send(result);
        }).map_err(|_| "剪贴板窗口线程不可用")?;
        rx.await.map_err(|_| "剪贴板窗口线程已关闭")?
    }
    #[cfg(not(any(windows, target_os = "android")))]
    Err("当前平台不支持原生剪贴板".into())
}

fn valid_time(time:&str)->bool {
    let mut split=time.split(':');
    let valid=|field:Option<&str>,min_len:usize,limit:u8|{
        field.is_some_and(|s| (min_len..=2).contains(&s.len()) && s.bytes().all(|b|b.is_ascii_digit())
            && s.parse::<u8>().is_ok_and(|v|v<limit))
    };
    valid(split.next(),1,24)&&valid(split.next(),2,60)&&valid(split.next(),2,60)&&split.next().is_none()
}
fn log_field(value:&str)->String {
    let declaration=value.to_ascii_lowercase();
    if ["authorization:","bearer ","-----begin private key","cookie:","set-cookie:"].iter().any(|key|declaration.contains(key)) ||
       declaration.split_inclusive(['=',':','：']).any(|part|{
           let Some(before)=part.strip_suffix(['=',':','：']) else{return false;};
           ["password","passwd","access_token","refresh_token","session_token","api_key","secret_key","密码","令牌"].iter()
               .any(|key|before.trim_end_matches([' ','\t','"','\'']).ends_with(key))
       }) { return "[已省略敏感内容]".into(); }
    value.chars().map(|c|if c.is_control()||matches!(c,'\u{2028}'|'\u{2029}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{061c}'|'\u{200e}'|'\u{200f}') {' '} else {c}).collect()
}
fn render_log(rows:&[LogRow],redact:&mut dyn FnMut(&str)->String)->Result<String,String> {
    if rows.is_empty()||rows.len()>200 {return Err("可导出 1 至 200 条本次会话记录".into());}
    let mut text=String::from("时间\t操作\t结果\t详情\n");
    for row in rows {
        text.push_str(&render_log_row(row, &mut *redact)?);
        if text.len()>LOG_LIMIT {return Err("本次会话日志超过 1 MiB".into());}
    }
    Ok(text)
}
pub(super) fn render_log_row(row:&LogRow,mut redact:impl FnMut(&str)->String)->Result<String,String>{
    if !valid_time(&row.time)||row.name.trim().is_empty()||row.name.len()>256||row.detail.len()>16*1024 {
        return Err("会话记录内容无效或过长".into());
    }
    let name=log_field(&redact(&row.name));
    if name.trim().is_empty(){return Err("会话记录操作名称为空".into());}
    let state=match row.state {LogState::Success=>"通过",LogState::Warning=>"待处理",LogState::Error=>"失败"};
    Ok(format!("{}\t{}\t{}\t{}\n",row.time,name,state,log_field(&redact(&row.detail))))
}
#[derive(PartialEq,Eq)]
struct LogSource{folder:PathBuf,legacy:Option<PathBuf>}
impl LogSource {
    fn capture(root:&Path)->Result<Self,String>{
        let folder=nvshen_core::migration::generation::folder(root).map_err(|_|SOURCE_ERROR)?;
        let legacy=SettingsStore::new(folder.join("settings-v1.protected")).legacy_source().map_err(|_|SOURCE_ERROR)?;
        Ok(Self{folder,legacy})
    }
}
struct PreparedLog {
    source: LogSource,
    rows: diagnostics::PreparedSessionRows<String>,
}
fn prepare_session_log(root:&Path,rows:&[LogRow])->Result<PreparedLog,String>{
    let source=LogSource::capture(root)?;
    let accounts=AccountStore::new(source.folder.join("accounts-v1.json"));
    let rows=diagnostics::prepare_session_rows(&accounts,source.legacy.as_deref(),|redact|render_log(rows,redact))?;
    Ok(PreparedLog{source,rows})
}
fn publish_session_log(root:&Path,prepared:PreparedLog,selected:FilePath)->Result<bool,String>{
    if LogSource::capture(root)?!=prepared.source{return Err(SOURCE_ERROR.into());}
    prepared.rows.current().map_err(|_|SOURCE_ERROR)?;
    let text=prepared.rows.rendered;
    #[cfg(target_os="android")]
    match selected {
        FilePath::Url(uri)=>tauri_plugin_nvshen_keystore::documents::write_new_document(uri.as_str(),text.as_bytes(),LOG_LIMIT)
            .map_err(|_|"日志未保存，请选择新的空文档")?,
        FilePath::Path(_)=>return Err("请选择系统文件窗口提供的新文档".into()),
    }
    #[cfg(not(target_os="android"))]
    match selected {
        FilePath::Path(path)=>{
            if !path.extension().and_then(|x|x.to_str()).is_some_and(|x|x.eq_ignore_ascii_case("txt")){
                return Err("会话日志只可保存为 .txt 文本文件".into());
            }
            crate::migration_transfer::write_new_document(&path,text.as_bytes(),LOG_LIMIT)
                .map_err(|_|"日志保存失败，请选择新的文本文件，已有文件不会覆盖")?;
        }
        FilePath::Url(_)=>return Err("请选择本地的新文本文件".into()),
    }
    Ok(true)
}
#[cfg(test)]
fn save_session_log(root:&Path,rows:&[LogRow],pick:impl FnOnce()->Result<Option<FilePath>,String>)->Result<bool,String>{
    let prepared=prepare_session_log(root,rows)?;
    let Some(selected)=pick()? else{return Ok(false);};
    publish_session_log(root,prepared,selected)
}
fn pick_session_log(app:&tauri::AppHandle)->Result<Option<FilePath>,String>{
    Ok(settings_backup::main_file_dialog(app)?
        .set_title("导出本次会话日志").add_filter("文本文件",&["txt"])
        .set_file_name("女神日常会话日志.txt").blocking_save_file())
}
#[tauri::command]
pub async fn export_session_log(window:tauri::Window,app:tauri::AppHandle,rows:Vec<LogRow>)->Result<bool,String>{
    if window.label()!="main"{return Err("请从主窗口导出会话日志".into());}
    desktop_lifecycle::allow_new_work(&app)?;
    let permit=app.state::<migration_transfer::Gate>().begin()?;
    let result=async{
        let root=crate::data_generation::root(&app).map_err(|_|SOURCE_ERROR)?;
        let (root,prepared)=tauri::async_runtime::spawn_blocking(move||{
            let prepared=prepare_session_log(&root,&rows)?;
            Ok::<_,String>((root,prepared))
        }).await.map_err(|_|"会话日志整理未完成")??;
        let ticket=desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker=app.clone();
        let selected=tauri::async_runtime::spawn_blocking(move||pick_session_log(&picker))
            .await.map_err(|_|"日志保存窗口未完成")??;
        let Some(selected)=selected else{return Ok(false);};
        let epoch=settings_backup::picker_ready(&app,ticket).await?;
        let host=app.clone();
        tauri::async_runtime::spawn_blocking(move||
            host.state::<desktop_lifecycle::Controller>().while_picker_foreground(ticket,epoch,||
                publish_session_log(&root,prepared,selected)))
            .await.map_err(|_|"会话日志未保存")?
    }.await;
    drop(permit);
    migration_transfer::release_picker(&app).await;
    result
}

pub(super) fn checked_directory(path:&Path)->Result<(),String>{
    if !path.is_absolute(){return Err("应用数据目录无效".into());}
    match std::fs::symlink_metadata(path){
        Ok(metadata)if metadata.is_dir()=>{
            if metadata.file_type().is_symlink(){return Err("应用数据目录已变化".into());}
            #[cfg(windows)]{
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes()&0x400!=0{return Err("应用数据目录已变化".into());}
            }
            Ok(())
        },
        Ok(_)=>Err("应用数据目录不是文件夹".into()),
        Err(error)if error.kind()==std::io::ErrorKind::NotFound=>Err("应用数据目录尚未建立，请先保存设置或导入数据".into()),
        Err(_)=>Err("应用数据目录不可读取".into()),
    }
}
fn current_directory(app:&tauri::AppHandle)->Result<PathBuf,String>{
    let path=crate::data_generation::folder(app)?;checked_directory(&path)?;Ok(path)
}
#[tauri::command]
pub fn application_tools_snapshot(app:tauri::AppHandle)->Result<View,String>{
    if cfg!(any(target_os="android",target_os="ios")){return Ok(View{supported:false,directory:None});}
    Ok(View{supported:true,directory:Some(current_directory(&app)?.to_string_lossy().into_owned())})
}
#[tauri::command]
pub async fn application_open_data_directory(app:tauri::AppHandle)->Result<(),String>{
    #[cfg(any(target_os="android",target_os="ios"))]
    {let _=app;Err("手机数据保存在应用私有目录，请通过数据迁移导出".into())}
    #[cfg(not(any(target_os="android",target_os="ios")))]
    {
        tauri::async_runtime::spawn_blocking(move||->Result<(),String>{
            let path=current_directory(&app)?;
            #[cfg(target_os="windows")]
            let mut command={
                use std::os::windows::process::CommandExt;
                let windows=std::env::var_os("SystemRoot").map(PathBuf::from).ok_or("Windows 目录不可用")?;
                let mut value=std::process::Command::new(windows.join("explorer.exe"));value.creation_flags(0x08000000);value
            };
            #[cfg(target_os="macos")]
            let mut command=std::process::Command::new("/usr/bin/open");
            #[cfg(not(any(target_os="windows",target_os="macos")))]
            let mut command=std::process::Command::new("xdg-open");
            command.arg(path).spawn().map(|_|()).map_err(|_|"数据目录打开请求未启动".to_owned())
        }).await.map_err(|_|"数据目录打开未完成".to_owned())?
    }
}

#[cfg(test)]mod tests{
    use super::*;
    fn row(time:&str,state:LogState,detail:&str)->LogRow{
        LogRow{time:time.into(),name:"运行状态".into(),state,detail:detail.into()}
    }
    #[cfg(not(target_os="android"))]
    #[test]fn session_log_exact_utf8_in_original_order_only_four_fields_and_no_weird_lines(){
        let dir=tempfile::tempdir().unwrap();
        let dest=dir.path().join("会话.txt");
        let rows=[row("23:59:59",LogState::Success,"保存\n原样\t记录"),row("00:00:00",LogState::Warning,"未完成\u{2028}核对\u{202e}"),
            row("0:00:01",LogState::Error,"{\"password\": \"not-for-log\"}")];
        assert!(save_session_log(dir.path(),&rows,||Ok(Some(FilePath::Path(dest.clone())))).unwrap());
        assert_eq!(std::fs::read(&dest).unwrap(),"时间\t操作\t结果\t详情\n23:59:59\t运行状态\t通过\t保存 原样 记录\n00:00:00\t运行状态\t待处理\t未完成 核对 \n0:00:01\t运行状态\t失败\t[已省略敏感内容]\n".as_bytes());
        for state in ["pending","successfully","完成"] {
            assert!(serde_json::from_value::<LogRow>(serde_json::json!({"time":"01:02:03","name":"n","state":state,"detail":""})).is_err());
        }
        assert!(serde_json::from_value::<LogRow>(serde_json::json!({"time":"01:02:03","name":"n","state":"success","detail":"","password":"private"})).is_err());
    }
    #[test]fn session_log_invalid_and_oversize_never_open_picker_or_write(){
        let dir=tempfile::tempdir().unwrap();
        let root=dir.path();
        let invalid=||panic!("invalid input opened the picker");
        assert!(save_session_log(root,&[],invalid).is_err());
        for time in ["12:60:11","24:00:00","01:02:300","01:2:\n","1:0:1"] {
            assert!(save_session_log(root,&[row(time,LogState::Success,"")],invalid).is_err());
        }
        let mut bad=row("08:01:01",LogState::Error,"");
        bad.name=" ".into();assert!(save_session_log(root,&[bad],invalid).is_err());
        assert!(save_session_log(root,&[row("08:01:01",LogState::Error,&"x".repeat(16*1024+1))],invalid).is_err());
        let many=(0..201).map(|_|row("08:01:01",LogState::Warning,"")).collect::<Vec<_>>();
        assert!(save_session_log(root,&many,invalid).is_err());
        let large=(0..100).map(|_|row("08:01:01",LogState::Warning,&"x".repeat(12*1024))).collect::<Vec<_>>();
        assert!(save_session_log(root,&large,invalid).is_err());
    }
    #[cfg(not(target_os="android"))]
    #[test]fn session_log_cancel_and_existing_files_remain_untouched(){
        let dir=tempfile::tempdir().unwrap();
        let rows=[row("12:00:01",LogState::Success,"完成")];
        assert!(!save_session_log(dir.path(),&rows,||Ok(None)).unwrap());
        assert_eq!(save_session_log(dir.path(),&rows,||Err("window unavailable".into())),Err("window unavailable".into()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(),0);
        for name in ["original.txt","diamond_spending.sqlite3","settings-v1.protected","pending-receipt.json"] {
            let path=dir.path().join(name);std::fs::write(&path,b"existing bytes").unwrap();
            assert!(save_session_log(dir.path(),&rows,||Ok(Some(FilePath::Path(path.clone())))).is_err());
            assert_eq!(std::fs::read(path).unwrap(),b"existing bytes");
        }
        let wrong=dir.path().join("candidate.exe");
        assert!(save_session_log(dir.path(),&rows,||Ok(Some(FilePath::Path(wrong.clone())))).is_err());assert!(!wrong.exists());
    }
    #[cfg(windows)]
    #[test]fn session_log_changed_source_cannot_publish_prepared_rows(){
        let dir=tempfile::tempdir().unwrap();let other=tempfile::tempdir().unwrap();
        let root=dir.path();let legacy=other.path();
        let dest=root.join("untouched.txt");
        let rows=[row("12:00:01",LogState::Success,"completed")];
        let prepared=prepare_session_log(root,&rows).unwrap();
        std::fs::write(legacy.join("task_params.json"),b"{}").unwrap();
        SettingsStore::new(root.join("settings-v1.protected")).import_folder(None,legacy).unwrap();
        assert_eq!(publish_session_log(root,prepared,FilePath::Path(dest.clone())),Err(SOURCE_ERROR.into()));
        assert!(!dest.exists());
    }
    #[cfg(windows)]
    #[test]fn session_log_manual_scrubs_native_and_legacy_credentials_before_writing(){
        use nvshen_core::{accounts::NewAccount,login::Channel};
        let root=tempfile::tempdir().unwrap();
        let legacy=tempfile::tempdir().unwrap();
        let accounts_path=root.path().join("accounts-v1.json");
        let settings_path=root.path().join("settings-v1.protected");
        let legacy_accounts=legacy.path().join("accounts_saved.json");
        std::fs::write(legacy.path().join("task_params.json"),b"{}").unwrap();
        std::fs::write(&legacy_accounts,br#"{"legacy-user":"legacy-fixture-secret"}"#).unwrap();
        SettingsStore::new(settings_path.clone()).import_folder(None,legacy.path()).unwrap();
        AccountStore::new(accounts_path.clone()).add(None,NewAccount::temporary("fixture".into(),"native-fixture-secret".into(),Channel::Gjx)).unwrap();
        let before=[&accounts_path,&settings_path,&legacy_accounts].map(|path|std::fs::read(path).unwrap());
        let mut source=row("12:00:01",LogState::Success,"完成 legacy-fixture-secret pwd=loosely-tagged\n下一步");
        source.name="检查 native-fixture-secret".into();
        let dest=root.path().join("saved.txt");
        assert!(save_session_log(root.path(),&[source],||Ok(Some(FilePath::Path(dest.clone())))).unwrap());
        assert_eq!(std::fs::read_to_string(dest).unwrap(),
            "时间\t操作\t结果\t详情\n12:00:01\t检查 [redacted]\t通过\t完成 [redacted] pwd=[redacted] 下一步\n");
        assert_eq!(before,[&accounts_path,&settings_path,&legacy_accounts].map(|path|std::fs::read(path).unwrap()));
    }
    #[cfg(windows)]
    #[test]fn session_log_manual_rejects_credential_changes_while_picker_is_open(){
        use nvshen_core::{accounts::NewAccount,login::Channel};
        let root=tempfile::tempdir().unwrap();
        let dest=root.path().join("saved.txt");
        let accounts=AccountStore::new(root.path().join("accounts-v1.json"));
        let rows=[row("12:00:01",LogState::Success,"unexpected fixture-while-picker-open")];
        let result=save_session_log(root.path(),&rows,||{
            accounts.add(None,NewAccount::temporary("fixture".into(),"fixture-while-picker-open".into(),Channel::Gjx)).unwrap();
            Ok(Some(FilePath::Path(dest.clone())))
        });
        assert_eq!(result,Err(SOURCE_ERROR.into()));
        assert!(!dest.exists());
        assert_eq!(accounts.snapshot().unwrap().accounts.len(),1);
    }
    #[test]fn session_log_manual_unreadable_account_data_never_opens_picker(){
        let root=tempfile::tempdir().unwrap();
        let accounts=root.path().join("accounts-v1.json");
        std::fs::write(&accounts,b"broken account bytes").unwrap();
        let rows=[row("12:00:01",LogState::Success,"完成")];
        assert!(save_session_log(root.path(),&rows,||panic!("unreadable data opened the picker")).is_err());
        assert_eq!(std::fs::read(accounts).unwrap(),b"broken account bytes");
    }
    #[test]fn application_data_directory_check_never_creates_or_replaces_data(){
        let root=tempfile::tempdir().unwrap();let missing=root.path().join("missing");
        assert!(checked_directory(&missing).is_err());assert!(!missing.exists());
        let file=root.path().join("retained.json");std::fs::write(&file,b"retained business bytes").unwrap();
        assert!(checked_directory(&file).is_err());assert_eq!(std::fs::read(&file).unwrap(),b"retained business bytes");
        assert!(checked_directory(Path::new("relative-directory")).is_err());assert!(checked_directory(root.path()).is_ok());
    }
}
