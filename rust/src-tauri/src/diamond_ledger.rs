use nvshen_core::{accounts::Store as AccountsStore,diamond_ledger::{self,Snapshot},settings::Store as SettingsStore};
use serde::{Deserialize,Serialize};
use std::path::Path;
use tauri::AppHandle;

fn with_device_stores<T>(root:&Path,read:impl FnOnce(&SettingsStore,&AccountsStore)->Result<T,String>)->Result<T,String>{
    let active=||{
        #[cfg(windows)]
        nvshen_core::legacy_attach::require_ready(root)?;
        nvshen_core::migration::generation::folder(root)
    };
    let folder=active()?;
    let result=read(&SettingsStore::new(folder.join("settings-v1.protected")),&AccountsStore::new(folder.join("accounts-v1.json")))?;
    if active()?!=folder{return Err("数据目录已切换，请重新读取钻石账本".into());}
    Ok(result)
}

#[derive(Debug,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct Query{settings_revision:Option<String>,account_revision:Option<String>}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct LedgerPage{
    source_available:bool,settings_revision:Option<String>,account_revision:Option<String>,
    #[serde(flatten)]snapshot:Snapshot,
}
fn page_from(settings:&SettingsStore,accounts:&AccountsStore,query:&Query,at:i64)->Result<LedgerPage,String>{page_from_checked(settings,accounts,query,at,||Ok(()))}
fn page_from_checked(settings:&SettingsStore,accounts:&AccountsStore,query:&Query,at:i64,after_read:impl FnOnce()->Result<(),String>)->Result<LedgerPage,String>{
    with_saved_source(settings,accounts,query.settings_revision.as_deref(),query.account_revision.as_deref(),|saved,source|{
    let snapshot=match source{
        Some(folder)=>diamond_ledger::read(&folder.join("diamond_spending.sqlite3"),&saved.accounts,at)?,
        None=>Snapshot{day:nvshen_core::spending::server_day(at).map_err(|e|e.to_string())?,observed_at:at,available:false,initialized:false,rows:vec![]},
    };
    after_read()?;
    Ok(LedgerPage{source_available:source.is_some(),settings_revision:query.settings_revision.clone(),account_revision:saved.revision.clone(),snapshot})
    })
}
fn with_saved_source<T>(settings:&SettingsStore,accounts:&AccountsStore,settings_revision:Option<&str>,account_revision:Option<&str>,
    read:impl FnOnce(&nvshen_core::accounts::Snapshot,Option<&std::path::Path>)->Result<T,String>)->Result<T,String>{
    let(_,source)=settings.task_admission(settings_revision)?;
    let saved=accounts.snapshot().map_err(|e|e.to_string())?;
    if saved.revision.as_deref()!=account_revision{return Err("账号资料已变化，请刷新钻石账本".into());}
    let value=read(&saved,source.as_deref())?;
    let(_,current_source)=settings.task_admission(settings_revision)?;
    if current_source!=source{return Err("旧版目录已变化，请刷新钻石账本".into());}
    if accounts.snapshot().map_err(|e|e.to_string())?.revision!=saved.revision{return Err("账号资料已变化，请刷新钻石账本".into());}
    Ok(value)
}
#[derive(Debug,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct HistoryQuery {
    settings_revision:Option<String>, account_revision:Option<String>,
    rid:u32, server_id:String, from_day:Option<i64>, to_day:Option<i64>,
    state:Option<String>, category:Option<String>, offset:u32, limit:u32,
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct HistoryPage {
    settings_revision:Option<String>,account_revision:Option<String>,
    #[serde(flatten)] data:diamond_ledger::HistoryPage,
}
fn history_from(settings:&SettingsStore,accounts:&AccountsStore,q:&HistoryQuery)->Result<HistoryPage,String>{
    with_saved_source(settings,accounts,q.settings_revision.as_deref(),q.account_revision.as_deref(),|saved,source|{
        let filter=diamond_ledger::HistoryQuery{rid:q.rid,server_id:q.server_id.clone(),from_day:q.from_day,to_day:q.to_day,state:q.state.clone(),
            category:q.category.clone(),offset:q.offset,limit:q.limit};
        let path=source.map(|s|s.join("diamond_spending.sqlite3"));
        let data=diamond_ledger::history(path.as_deref(),&saved.accounts,&filter)?;
        Ok(HistoryPage{settings_revision:q.settings_revision.clone(),account_revision:saved.revision.clone(),data})
    })
}
fn history_for_device(root:&Path,q:&HistoryQuery)->Result<HistoryPage,String>{
    with_device_stores(root,|settings,accounts|history_from(settings,accounts,q))
}
#[tauri::command]
pub async fn diamond_ledger_history(app:AppHandle,query:HistoryQuery)->Result<HistoryPage,String>{
    tauri::async_runtime::spawn_blocking(move||history_for_device(&crate::data_generation::root(&app)?,&query))
        .await.map_err(|_|"历史钻石明细读取未完成".to_owned())?
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct DispatchQuery {account_id:String,settings_revision:Option<String>,account_revision:Option<String>}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct DispatchPage {account_id:String,settings_revision:Option<String>,account_revision:Option<String>,rid:u32,server_id:String,day:i64,summary:Option<diamond_ledger::DispatchSummary>}
fn dispatch_from(settings:&SettingsStore,accounts:&AccountsStore,query:&DispatchQuery,at:i64)->Result<DispatchPage,String>{
    with_saved_source(settings,accounts,query.settings_revision.as_deref(),query.account_revision.as_deref(),|saved,source|{
        let row=saved.accounts.iter().find(|a|a.id==query.account_id&&a.enabled).ok_or("托管账号已变更或停用")?;
        let binding=row.primary_role.as_ref().ok_or("托管账号未绑定角色")?;
        let summary=match source {Some(folder)=>diamond_ledger::dispatch_summary(&folder.join("diamond_spending.sqlite3"),row,at)?,None=>None};
        Ok(DispatchPage{account_id:row.id.clone(),settings_revision:query.settings_revision.clone(),account_revision:saved.revision.clone(),
            rid:binding.rid,server_id:binding.server_id.clone(),day:nvshen_core::spending::server_day(at).map_err(|e|e.to_string())?,summary})
    })
}
fn now()->Result<i64,String>{
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|"本机日期无效")?.as_secs().try_into().map_err(|_|"本机日期无效".into())
}
#[tauri::command]
pub async fn care_dispatch_summary(app:AppHandle,query:DispatchQuery)->Result<DispatchPage,String>{
    tauri::async_runtime::spawn_blocking(move||{
        with_device_stores(&crate::data_generation::root(&app)?,|settings,accounts|dispatch_from(settings,accounts,&query,now()?))
    }).await.map_err(|_|"派遣统计读取未完成".to_owned())?
}
#[tauri::command]
pub async fn today_diamond_ledger(app:AppHandle,query:Query)->Result<LedgerPage,String>{
    tauri::async_runtime::spawn_blocking(move||{
        with_device_stores(&crate::data_generation::root(&app)?,|settings,accounts|page_from(settings,accounts,&query,now()?))
    }).await.map_err(|_|"钻石账本读取未完成".to_owned())?
}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    use nvshen_core::{accounts::NewAccount,login::Channel};
    use std::{collections::BTreeMap,fs,path::Path};
    const NOW:i64=1_794_796_200;
    fn query(settings:&SettingsStore,accounts:&AccountsStore)->Query{Query{settings_revision:settings.snapshot().unwrap().revision,account_revision:accounts.snapshot().unwrap().revision}}
    fn imported(root:&Path,folder:&Path)->SettingsStore{fs::create_dir_all(folder).unwrap();fs::write(folder.join("task_params.json"),b"{}").unwrap();let store=SettingsStore::new(root.join("settings.protected"));store.import_folder(None,folder).unwrap();store}
    fn bytes(root:&Path)->BTreeMap<String,Vec<u8>>{
        fn visit(root:&Path,path:&Path,out:&mut BTreeMap<String,Vec<u8>>){for row in fs::read_dir(path).unwrap(){let row=row.unwrap();if row.path().is_dir(){visit(root,&row.path(),out);}else{out.insert(row.path().strip_prefix(root).unwrap().to_string_lossy().into_owned(),fs::read(row.path()).unwrap());}}}
        let mut out=BTreeMap::new();visit(root,root,&mut out);out
    }
    #[test]
    fn no_import_creates_neither_settings_accounts_nor_database(){
        let temp=tempfile::tempdir().unwrap();let settings=SettingsStore::new(temp.path().join("settings.protected"));let accounts=AccountsStore::new(temp.path().join("accounts.json"));
        let result=page_from(&settings,&accounts,&query(&settings,&accounts),NOW).unwrap();assert!(!result.source_available&&!result.snapshot.available);assert!(result.snapshot.rows.is_empty());assert!(bytes(temp.path()).is_empty());
    }
    #[test]
    fn imported_missing_database_is_distinct_and_keeps_every_original_byte(){
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("legacy");let settings=imported(temp.path(),&source);let accounts=AccountsStore::new(temp.path().join("accounts.json"));
        let before=bytes(temp.path());let result=page_from(&settings,&accounts,&query(&settings,&accounts),NOW).unwrap();assert!(result.source_available&&!result.snapshot.available);assert_eq!(bytes(temp.path()),before);
        let json=serde_json::to_string(&result).unwrap();assert!(!json.contains(&source.to_string_lossy().into_owned()));
    }
    #[test]
    fn changed_settings_or_saved_account_revision_refuses_the_inflight_result(){
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("legacy");let settings=imported(temp.path(),&source);let accounts=AccountsStore::new(temp.path().join("accounts.json"));let old=query(&settings,&accounts);
        let result=page_from_checked(&settings,&accounts,&old,NOW,||{accounts.add(None,NewAccount::temporary("new-account".into(),"secret".into(),Channel::Gjx)).unwrap();Ok(())});assert!(result.is_err());
        assert!(page_from(&settings,&accounts,&old,NOW).is_err());
        let current=query(&settings,&accounts);let second=temp.path().join("second");fs::create_dir(&second).unwrap();fs::write(second.join("task_params.json"),b"{}").unwrap();
        assert!(page_from_checked(&settings,&accounts,&current,NOW,||{settings.import_folder(current.settings_revision.as_deref(),&second).unwrap();Ok(())}).is_err());
        assert!(!source.join("diamond_spending.sqlite3").exists()&&!second.join("diamond_spending.sqlite3").exists());
    }
    #[test]
    fn transfer_publication_discards_an_in_flight_ledger_result(){
        use nvshen_core::{migration,settings::Workspace};
        const PASSWORD:&str="isolated-ledger-fixture";
        let donor=tempfile::tempdir().unwrap();
        let donor_root=donor.path().canonicalize().unwrap();
        SettingsStore::new(donor_root.join("settings-v1.protected"))
            .save_workspace(None,Workspace{dense:true,auto_reconnect:false,full_approval:false},vec!["sign".into()]).unwrap();
        let mut sealed=Vec::new();
        migration::export(&donor_root,PASSWORD,|bytes|{sealed.extend_from_slice(bytes);Ok(())}).unwrap();

        let target=tempfile::tempdir().unwrap();
        let root=target.path().canonicalize().unwrap();
        let result=with_device_stores(&root,|settings,accounts|{
            let old=query(settings,accounts);
            assert!(old.settings_revision.is_none()&&old.account_revision.is_none());
            page_from_checked(settings,accounts,&old,NOW,||{
                migration::import(&root,&sealed,PASSWORD)?;
                Ok(())
            })
        });
        assert_eq!(result.unwrap_err(),"数据目录已切换，请重新读取钻石账本");
        with_device_stores(&root,|settings,accounts|{
            let current=query(settings,accounts);
            assert!(current.settings_revision.is_some());
            assert!(settings.snapshot().unwrap().workspace.dense);
            page_from(settings,accounts,&current,NOW)
        }).unwrap();
    }
    #[test]
    fn ipc_query_never_accepts_paths_hashes_or_a_fabricated_clock(){
        for extra in ["path","identity","day","at","spent"]{let mut value=serde_json::json!({"settingsRevision":null,"accountRevision":null});value[extra]=serde_json::json!("attacker-value");assert!(serde_json::from_value::<Query>(value).is_err());}
    }
    #[test]
    fn caretaker_dispatch_requires_saved_account_and_both_revisions(){
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("legacy");let settings=imported(temp.path(),&source);let accounts=AccountsStore::new(temp.path().join("accounts.json"));
        let mut input=NewAccount::temporary("fixture".into(),"fixture-secret".into(),Channel::Gjx);
        input.binding=Some(nvshen_core::accounts::Binding{rid:42,server_id:"ns_42".into(),name:"Fixture".into()});
        let saved=accounts.add(None,input).unwrap();let mut q=DispatchQuery{account_id:saved.accounts[0].id.clone(),account_revision:saved.revision,settings_revision:settings.snapshot().unwrap().revision};
        let before=bytes(temp.path());let out=dispatch_from(&settings,&accounts,&q,NOW).unwrap();assert!(out.summary.is_none());assert_eq!((out.rid,out.server_id.as_str()),(42,"ns_42"));
        q.account_id="foreign".into();assert!(dispatch_from(&settings,&accounts,&q,NOW).is_err());q.account_id=out.account_id;
        q.account_revision=Some("stale".into());assert!(dispatch_from(&settings,&accounts,&q,NOW).is_err());q.account_revision=out.account_revision;
        q.settings_revision=Some("stale".into());assert!(dispatch_from(&settings,&accounts,&q,NOW).is_err());assert_eq!(bytes(temp.path()),before);
    }
    #[test]
    fn history113_only_accepts_original_role_and_current_revisions(){
        let dir=tempfile::tempdir().unwrap();let root=dir.path();
        let settings=SettingsStore::new(root.join("settings-v1.protected"));
        let accounts=AccountsStore::new(root.join("accounts-v1.json"));
        let mut new=NewAccount::temporary("saved-original".into(),"fixture-only".into(),Channel::Gjx);
        new.binding=Some(nvshen_core::accounts::Binding{rid:42,server_id:"ns_42".into(),name:"fixture".into()});
        let saved=accounts.add(None,new).unwrap();
        let mut q=HistoryQuery{account_revision:saved.revision,settings_revision:None,rid:42,server_id:"ns_42".into(),
            from_day:None,to_day:None,state:None,category:None,offset:0,limit:20};
        assert!(!history_for_device(root,&q).unwrap().data.available);
        let source=root.join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),b"{}").unwrap();
        q.settings_revision=settings.import_folder(None,&source).unwrap().revision;
        let before=bytes(root);
        let page=history_for_device(root,&q).unwrap().data;
        assert!(!page.available&&!page.initialized&&page.entries.is_empty()&&page.total==0);
        q.server_id="ns_43".into();assert!(history_for_device(root,&q).is_err());q.server_id="ns_42".into();
        q.rid=43;assert!(history_for_device(root,&q).is_err());q.rid=42;
        q.account_revision=Some("stale".into());assert!(history_for_device(root,&q).is_err());
        q.account_revision=accounts.snapshot().unwrap().revision;q.settings_revision=Some("stale".into());assert!(history_for_device(root,&q).is_err());
        assert_eq!(bytes(root),before);
        for field in ["path","identity","spent","action","resolution"]{
            let mut v=serde_json::json!({"rid":42,"serverId":"ns_42","offset":0,"limit":20});
            v[field]=serde_json::json!("unexpected");assert!(serde_json::from_value::<HistoryQuery>(v).is_err());
        }
    }

    #[test]
    fn legacy_preset_import_keeps_confirmed_and_unverified_ledger_rows_visible() {
        use nvshen_core::spending::{Gate, Options, Policy};

        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("legacy");
        let alternate = temp.path().join("alternate");
        let settings = imported(temp.path(), &source);
        let accounts_path = temp.path().join("accounts-v1.json");
        let accounts = AccountsStore::new(accounts_path.clone());
        let mut account = NewAccount::temporary("preset-ledger-fixture".into(), "fixture-only".into(), Channel::Gjx);
        account.binding = Some(nvshen_core::accounts::Binding { rid: 42, server_id: "ns_42".into(), name: "Fixture".into() });
        let saved = accounts.add(None, account).unwrap();
        let ledger = source.join("diamond_spending.sqlite3");
        let gate = Gate::new(&ledger, "preset-ledger-fixture", "gjx", 42, "ns_42", Policy::default()).unwrap();
        let mut debit = gate.begin("dispatch", 30, 9000, NOW, Options::default()).unwrap();
        debit.mark_sent(NOW).unwrap();
        debit.confirm(30, 4).unwrap();
        let mut uncertain = gate.begin("dispatch", 40, 9000, NOW, Options::default()).unwrap();
        uncertain.mark_sent(NOW).unwrap();
        drop(uncertain);
        let before_ledger = fs::read(&ledger).unwrap();
        let before_accounts = fs::read(&accounts_path).unwrap();
        let mut query = HistoryQuery {
            settings_revision: settings.snapshot().unwrap().revision, account_revision: saved.revision,
            rid: 42, server_id: "ns_42".into(), from_day: None, to_day: None, state: None, category: None,
            offset: 0, limit: 20,
        };
        let before = history_from(&settings, &accounts, &query).unwrap().data;
        assert!(before.available && before.initialized);
        assert_eq!(before.total, 2);
        assert!(before.entries.iter().any(|entry| entry.state == "confirmed" && entry.spent == Some(30) && entry.income == 4));
        assert!(before.entries.iter().any(|entry| entry.state == "pending" && entry.reserved == 40));

        fs::create_dir(&alternate).unwrap();
        fs::write(alternate.join("gui_state.json"), br#"{"checked":["mail"]}"#).unwrap();
        fs::write(alternate.join("daily_presets.json"), br#"{"imported":{"name":"New","tasks":["mail"],"params":{}}}"#).unwrap();
        assert!(settings.import_folder_preserving_records(query.settings_revision.as_deref(), &alternate).is_err());
        let imported = settings.import_legacy_presets(query.settings_revision.as_deref(), &alternate).unwrap();
        assert!(imported.presets.contains_key("imported"));
        query.settings_revision = imported.revision;
        let after = history_from(&settings, &accounts, &query).unwrap().data;
        assert_eq!(after.total, before.total);
        assert_eq!(after.entries, before.entries);
        assert_eq!(fs::read(&accounts_path).unwrap(), before_accounts);
        assert_eq!(fs::read(&ledger).unwrap(), before_ledger);
        assert!(!alternate.join("diamond_spending.sqlite3").exists());
    }

    // The independent SQLite comparison supplies ordered pages as a test-only stream.
    #[test]
    #[ignore]
    fn original_history113_sqlite_comparison(){
        use std::io::BufRead;
        #[derive(Deserialize)]
        struct Expected{query:HistoryQuery,total:u64,entries:Vec<serde_json::Value>}
        let root=std::path::PathBuf::from(std::env::var_os("NVSHEN_DISPATCH_ACCEPTANCE_ROOT").expect("existing device root"));
        assert!(root.is_dir()&&root.is_absolute());
        let mut count=0usize;let mut rows=0usize;
        for line in std::io::stdin().lock().lines(){
            let want:Expected=serde_json::from_str(&line.unwrap()).unwrap();
            let page=history_for_device(&root,&want.query).unwrap();
            assert_eq!(page.account_revision,want.query.account_revision);assert_eq!(page.settings_revision,want.query.settings_revision);
            let page=page.data;
            assert!(page.available&&page.initialized);
            assert_eq!(page.total,want.total);assert_eq!(page.offset,want.query.offset);assert_eq!(page.limit,want.query.limit);
            assert_eq!(page.rid,want.query.rid);assert_eq!(page.server_id,want.query.server_id);
            assert_eq!(page.entries.len(),want.entries.len());
            for (actual,expected) in page.entries.iter().zip(&want.entries){
                assert!(serde_json::to_value(actual).unwrap()==*expected,"actual entry differed from independent SQL");
            }
            rows+=page.entries.len();count+=1;
        }
        assert!(count>0&&rows>0);println!("HISTORY113 verifiedPages={count} checkedRowAppearances={rows}");
        let folder=nvshen_core::migration::generation::folder(&root).unwrap();
        let store=nvshen_core::history::Store::new(&folder.join("run-history-v1.sqlite3"));
        let mut query=nvshen_core::history::Query{limit:20,..Default::default()};
        let mut expected=Vec::new();let mut runs=0;
        loop{
            let page=store.list(&query).unwrap();
            for r in &page.rows{
                let reopened=store.get(&r.id).unwrap().unwrap();
                assert!(serde_json::to_value(&reopened).unwrap()==serde_json::to_value(r).unwrap());
                if r.has_issue(){expected.push(r.id.clone());}
            }
            runs+=page.rows.len();if runs as u64==page.total{break;}
            assert!(!page.rows.is_empty());query.offset=u32::try_from(runs).unwrap();
        }
        query.issues_only=true;query.offset=0;
        let mut actual=Vec::new();
        loop{
            let page=store.list(&query).unwrap();assert_eq!(page.total,expected.len() as u64);
            for r in &page.rows{actual.push(r.id.clone());}
            if actual.len()==expected.len(){break;}
            assert!(!page.rows.is_empty());query.offset=u32::try_from(actual.len()).unwrap();
        }
        assert_eq!(actual,expected);println!("RUNHISTORY113 reopened={runs} incomplete={}",actual.len());
    }

    // Explicit offline compatibility check against an existing acceptance device root.
    #[test]
    #[ignore]
    fn original_saved_dispatch_comparison(){
        let root=std::path::PathBuf::from(std::env::var_os("NVSHEN_DISPATCH_ACCEPTANCE_ROOT").expect("existing device root"));
        let ar=std::env::var("NVSHEN_DISPATCH_ACCOUNT_REV").unwrap();let sr=std::env::var("NVSHEN_DISPATCH_SETTINGS_REV").unwrap();
        assert!(root.is_absolute()&&root.is_dir());assert!(!nvshen_core::migration::generation::source_hold(&root).unwrap());
        let folder=nvshen_core::migration::generation::folder(&root).unwrap();
        let settings=SettingsStore::new(folder.join("settings-v1.protected"));let accounts=AccountsStore::new(folder.join("accounts-v1.json"));
        let saved=accounts.snapshot().unwrap();assert_eq!(saved.revision.as_deref(),Some(ar.as_str()));
        let at=now().unwrap();let mut n=0;
        for row in saved.accounts.iter().filter(|r|r.enabled&&r.primary_role.is_some()){
            let q=DispatchQuery{account_id:row.id.clone(),account_revision:Some(ar.clone()),settings_revision:Some(sr.clone())};
            let out=dispatch_from(&settings,&accounts,&q,at).unwrap();
            println!("DISPATCH_ROW {}",serde_json::json!({"rid":out.rid,"server":out.server_id,"at":at,"summary":out.summary.expect("original ledger")}));
            n+=1;
        }
        assert!(n>0);
    }
}
