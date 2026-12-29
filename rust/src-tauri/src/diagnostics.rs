use crate::{data_generation,desktop_lifecycle,migration_transfer,settings_backup};
use nvshen_core::{accounts,diagnostics as core,migration::generation,settings};
use serde::{Deserialize,Serialize};
use std::path::{Path,PathBuf};
use tauri::{AppHandle,Manager,Window};

#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct Query{
    settings_revision:Option<String>,account_revision:Option<String>,
    label:String,date_from:String,date_to:String,
}
#[derive(Default,Serialize)]
pub struct Exported{cancelled:bool,settings:usize,history:usize,logs:usize,skipped:Vec<String>}
#[derive(Debug,PartialEq,Eq)]
struct Source{folder:PathBuf,legacy:Option<PathBuf>}
impl Source{
    fn capture(root:&Path,q:&Query)->Result<Self,String>{
        let folder=generation::folder(root)?;
        let settings=settings::Store::new(folder.join("settings-v1.protected"));
        let (_,legacy)=settings.task_admission(q.settings_revision.as_deref())?;
        if accounts::Store::new(folder.join("accounts-v1.json")).snapshot().map_err(|_|"账号库不可读取")?.revision!=q.account_revision{
            return Err("账号库已变化，请重新导出排错包".into());
        }
        Ok(Self{folder,legacy})
    }
    fn current(&self,root:&Path,q:&Query)->Result<(),String>{
        if Self::capture(root,q)?!=*self{return Err("排错资料的来源已变化，未输出文件".into());}
        Ok(())
    }
}
fn build(root:&Path,q:&Query)->Result<(Source,core::Package),String>{
    let owner=Source::capture(root,q)?;
    let filter=core::Filter{label:q.label.clone(),date_from:q.date_from.clone(),date_to:q.date_to.clone()};
    let accounts=accounts::Store::new(owner.folder.join("accounts-v1.json"));
    let package=core::build_with_session_logs(&owner.folder,root,owner.legacy.as_deref(),&accounts,&filter)?;
    owner.current(root,q)?;
    Ok((owner,package))
}
const MAX_ZIP:usize=core::ARCHIVE_LIMIT;
#[tauri::command]
pub async fn export_diagnostic_package(window:Window,app:AppHandle,query:Query)->Result<Exported,String>{
    settings_backup::main_window(&window)?;
    desktop_lifecycle::allow_new_work(&app)?;
    let permit=app.state::<migration_transfer::Gate>().begin()?;
    let result=async{
        settings_backup::require_idle(&app).await?;
        let root=data_generation::root(&app)?;
        let (owner,package,root,query)=tauri::async_runtime::spawn_blocking(move||{
            let (owner,package)=build(&root,&query)?;
            Ok::<_,String>((owner,package,root,query))
        }).await.map_err(|_|"排错资料整理未完成")??;
        if package.bytes.is_empty()||package.bytes.len()>MAX_ZIP{return Err("排错包大小无效，未创建文件".into());}
        let ticket=desktop_lifecycle::transfer_picker_begin(&app)?;
        let picker=app.clone();
        let selected=tauri::async_runtime::spawn_blocking(move||->Result<_,String>{
            Ok(settings_backup::main_file_dialog(&picker)?.add_filter("排错包",&["zip"])
                .set_title("导出排错包").set_file_name("女神日常排错.zip").blocking_save_file())
        }).await.map_err(|_|"系统文件选择未完成")??;
        let Some(selected)=selected else{return Ok(Exported{cancelled:true,..Default::default()})};
        let epoch=settings_backup::picker_ready(&app,ticket).await?;
        let host=app.clone();
        tauri::async_runtime::spawn_blocking(move||{
            owner.current(&root,&query)?;
            package.current()?;
            host.state::<desktop_lifecycle::Controller>().while_picker_foreground(ticket,epoch,||{
                settings_backup::write_zip(selected,&package.bytes,MAX_ZIP)?;
                Ok(Exported{cancelled:false,settings:package.settings,history:package.history,logs:package.logs,skipped:package.skipped})
            })
        }).await.map_err(|_|"排错包未保存")?
    }.await;
    drop(permit);migration_transfer::release_picker(&app).await;result
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn diagnostic116_host_does_not_accept_input_paths_or_peer_receipts(){
        let q=serde_json::json!({"settingsRevision":null,"accountRevision":null,"label":"test","dateFrom":"","dateTo":""});
        assert!(serde_json::from_value::<Query>(q.clone()).is_ok());
        for key in ["root","source","secret","accounts","filename","entries","destination"]{
            let mut v=q.clone();v[key]=true.into();assert!(serde_json::from_value::<Query>(v).is_err());
        }
    }
    #[cfg(windows)]
    #[test]fn diagnostic116_no_import_writes_a_valid_local_zip_without_creating_a_store(){
        let device=tempfile::tempdir().unwrap();let output=tempfile::tempdir().unwrap();
        let q=Query{settings_revision:None,account_revision:None,label:String::new(),date_from:String::new(),date_to:String::new()};
        let (owner,package)=build(device.path(),&q).unwrap();
        assert!(owner.legacy.is_none()&&package.history==0&&package.logs==0);
        assert!(nvshen_core::settings_backup::decode(&package.bytes).is_err());
        let zip=output.path().join("diagnostics.zip");
        assert!(settings_backup::write_zip(tauri_plugin_dialog::FilePath::Path(output.path().join("wrong.txt")),&package.bytes,MAX_ZIP).is_err());
        settings_backup::write_zip(tauri_plugin_dialog::FilePath::Path(zip.clone()),&package.bytes,MAX_ZIP).unwrap();
        assert!(settings_backup::write_zip(tauri_plugin_dialog::FilePath::Path(zip.clone()),b"replacement",MAX_ZIP).is_err());
        assert_eq!(std::fs::read(zip).unwrap(),package.bytes);assert!(device.path().read_dir().unwrap().next().is_none());
    }
    #[cfg(windows)]
    #[test]fn diagnostic116_source_change_rejects_unpublished_bytes(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path();
        let q=Query{settings_revision:None,account_revision:None,label:String::new(),date_from:String::new(),date_to:String::new()};
        let origin=Source::capture(root,&q).unwrap();
        let accounts=accounts::Store::new(root.join("accounts-v1.json"));
        accounts.add(None,accounts::NewAccount::temporary("fixture".into(),"fixture-secret".into(),nvshen_core::login::Channel::Gjx)).unwrap();
        assert!(origin.current(root,&q).is_err());
        let q=Query{account_revision:accounts.snapshot().unwrap().revision,..q};
        let origin=Source::capture(root,&q).unwrap();
        settings::Store::new(root.join("settings-v1.protected")).save_workspace(None,settings::Workspace::default(),vec![]).unwrap();
        assert!(origin.current(root,&q).is_err());assert!(!root.join("diamond_spending.sqlite3").exists());
    }
    // The original-data check writes only into a new temporary directory owned by the verifier.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn diagnostic116_original_filtered_export(){
        use std::fs;
        let root=PathBuf::from(std::env::var_os("NVSHEN_DIAG_ROOT").expect("existing device root"));
        let dest=PathBuf::from(std::env::var_os("NVSHEN_DIAG_OUTPUT").expect("new scratch folder")).canonicalize().unwrap();
        assert_eq!(dest.parent(),Some(std::env::temp_dir().canonicalize().unwrap().as_path()));
        assert!(dest.file_name().unwrap().to_string_lossy().starts_with("nvshen-diag116-"));
        let root=root.canonicalize().unwrap();
        let q=Query{settings_revision:Some(std::env::var("NVSHEN_SETTINGS_REV").unwrap()),account_revision:Some(std::env::var("NVSHEN_ACCOUNTS_REV").unwrap()),
            label:std::env::var("NVSHEN_DIAG_LABEL").unwrap(),date_from:std::env::var("NVSHEN_DIAG_DAY").unwrap(),date_to:std::env::var("NVSHEN_DIAG_DAY").unwrap()};
        assert!(!q.label.is_empty()&&!q.date_from.is_empty());
        let (original,data)=build(&root,&q).unwrap();
        assert!(original.legacy.is_some()&&data.history>0&&data.settings>0&&data.logs==0);
        assert!(nvshen_core::settings_backup::decode(&data.bytes).is_err());
        let path=dest.join("filtered.zip");assert!(!path.exists());
        original.current(&root,&q).unwrap();data.current().unwrap();
        settings_backup::write_zip(tauri_plugin_dialog::FilePath::Path(path.clone()),&data.bytes,MAX_ZIP).unwrap();
        assert!(settings_backup::write_zip(tauri_plugin_dialog::FilePath::Path(path.clone()),b"do not overwrite",MAX_ZIP).is_err());
        assert_eq!(fs::metadata(path).unwrap().len(),data.bytes.len() as u64);
        println!("DIAG116 settings={} history={} sharedLogs={} bytes={} skips={:?}",data.settings,data.history,data.logs,data.bytes.len(),data.skipped);
    }
}
