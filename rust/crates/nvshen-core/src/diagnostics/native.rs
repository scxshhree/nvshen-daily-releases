use super::{bad, json_bytes, Bundle, Range, Redactor, Result, CONFIGS};
use crate::{history, settings};
use std::path::Path;

pub(super) fn collect(root:&Path, native_settings:bool, range:&Range, red:&Redactor, bundle:&mut Bundle)->Result<()>{
    if native_settings {
        let store=settings::Store::new(root.join("settings-v1.protected"));
        if let Some(revision)=store.snapshot()?.revision{
            for (name,raw) in store.backup_files(Some(&revision))? {
                if !CONFIGS.contains(&name.as_str()){return Err(bad());}
                let value=settings::strict_config_object(&raw)?;
                bundle.add(format!("settings/{name}"),json_bytes(&red.value(&value)?,bundle.left())?)?;
                bundle.settings+=1;
            }
        }
    }
    let store=history::Store::new(&root.join("run-history-v1.sqlite3"));
    let mut native_count=0;
    let skipped=store.visit_for_diagnostics(50usize.saturating_sub(bundle.history),
        |name,at|range.record(name,at),|row|{
            let value=serde_json::to_value(row).map_err(|_|bad())?;
            let cleaned=red.value(&value)?;
            let Ok(body)=json_bytes(&cleaned,bundle.left())else{return Ok(false)};
            native_count+=1;
            bundle.add(format!("history/native-{native_count:03}.json"),body)?;
            bundle.history+=1;
            Ok(true)
        })?;
    if let Some(reason)=skipped{bundle.skip.insert(reason);}
    Ok(())
}

#[cfg(all(test,windows))]
mod tests{
    use crate::{accounts,diagnostics::{build,Filter},history,settings};
    use std::{fs,io::{Cursor,Read}};
    #[test]
    fn native_only_uses_saved_preferences_and_filters_protected_execution_history(){
        let tmp=tempfile::tempdir().unwrap();let root=tmp.path();
        let settings_path=root.join("settings-v1.protected");
        let accounts=accounts::Store::new(root.join("accounts-v1.json"));
        settings::Store::new(settings_path.clone()).save_workspace(None,settings::Workspace::default(),vec![]).unwrap();
        let file=root.join("run-history-v1.sqlite3");
        let history=history::Store::new(&file);
        for (name,day) in [("Chosen","10"),("Second","10"),("Chosen","09")]{
            let role=accounts::Binding{rid:7,server_id:"fixture_1".into(),name:name.into()};
            let mut row=history::Record::failed_attempt(&role,vec!["x".into()],"token=supersecret".into());
            row.at=format!("2026-11-{day}T18:00:00+08:00");
            history::ManualDailyHistoryStep::collect(&mut row.steps,"goldtouch",
                crate::login::service::ManualDailyPhase::Pending,"step token=stepsecret");
            history.append(&row).unwrap();
        }
        let before=(fs::read(&settings_path).unwrap(),fs::read(&file).unwrap());
        let f=Filter{label:"CHOSEN".into(),date_from:"2026-11-10".into(),date_to:"2026-11-10".into()};
        let data=build(root,None,&accounts,&f).unwrap();
        assert_eq!((data.settings,data.history,data.logs),(3,1,0));
        let mut zip=zip::ZipArchive::new(Cursor::new(data.bytes)).unwrap();
        let mut text=String::new();
        zip.by_name("history/native-001.json").unwrap().read_to_string(&mut text).unwrap();
        assert!(text.contains("Chosen")&&!text.contains("supersecret")&&!text.contains("Second"));
        let json:serde_json::Value=serde_json::from_str(&text).unwrap();
        assert_eq!(json["steps"][0]["phase"],"pending");
        assert!(json["steps"][0]["detail"].as_str().unwrap().starts_with("step "));
        assert!(!text.contains("stepsecret"));
        assert!(zip.by_name("settings/desktop_settings.json").is_ok());
        assert_eq!((fs::read(&settings_path).unwrap(),fs::read(&file).unwrap()),before);
        assert!(!root.join("accounts-v1.json").exists());
    }
}
