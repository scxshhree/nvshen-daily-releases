use super::*;
use serde_json::json;
use std::{fs,path::Path};
const PASSWORD:&str="device-transfer-fixture-9461";
const DISCOVERY_LEAF: &str =
    "0ccde94f93b851c1db174a54abcf6fa9a95a2acfb1e66d0d203a056076d6ffbb.json";
const DISCOVERY_SNAPSHOT: &[u8] = br#"{"schema":1,"scope":{"channel":"h365","srv_id":"ns_300","rid":7},"capturedAt":1000,"activities":{"1":{"bid":1,"camp_id":1,"panel_type":2,"cli_type":3,"title":"Act 1","end_time":0,"end_code":0}},"history":[{"first":true,"added":["1"],"removed":[],"changed":[],"capturedAt":1000}]}"#;

#[test]
fn password_envelope_randomizes_and_authenticates_all_header_and_cipher_bytes(){
    let raw=b"passwords, unknown=false, max=0, and old pending receipt";
    let first=envelope::seal(PASSWORD,raw).unwrap();let second=envelope::seal(PASSWORD,raw).unwrap();
    assert_ne!(first,second);assert_eq!(envelope::open(PASSWORD,&first).unwrap().as_slice(),raw);
    assert!(envelope::open("another-fixture-password",&first).is_err());
    for index in [0,8,9,10,14,29,30,41,42,49,50,first.len()-1]{
        let mut changed=first.clone();changed[index]^=1;
        assert!(envelope::open(PASSWORD,&changed).is_err(),"unauthenticated byte {index}");
    }
    for end in [0,7,49,50,first.len()-1]{assert!(envelope::open(PASSWORD,&first[..end]).is_err());}
    let mut appended=first;appended.push(0);assert!(envelope::open(PASSWORD,&appended).is_err());
    assert!(envelope::seal("short",raw).is_err());
}
fn entry(path:&str,raw:&[u8])->Entry{Entry{path:path.into(),kind:Kind::Raw,raw:Zeroizing::new(raw.to_vec())}}
#[test]
fn bundle_preserves_exact_sqlite_and_raw_receipt_bytes_and_rejects_paths_duplicates_lengths(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("source");fs::create_dir(&source).unwrap();
    let db=source.join("raw.sqlite3");let connection=rusqlite::Connection::open(&db).unwrap();
    connection.execute_batch("CREATE TABLE journal (id TEXT PRIMARY KEY,state TEXT,day INTEGER,unknown TEXT); INSERT INTO journal VALUES ('old','wire_entered',20762,'{\"false\":false,\"zero\":0}');").unwrap();drop(connection);
    let original=fs::read(&db).unwrap();
    let rows=vec![entry("data/raw.sqlite3",&original),entry("legacy/idle_reward_receipts/old.json",br#"{"pending":true,"day":20762,"unknown":false}"#)];
    let raw=files::encode(&rows,vec![files::fingerprint(&rows)]).unwrap();
    let(_,decoded)=files::decode(&raw).unwrap();assert_eq!(decoded[0].raw.as_slice(),original);
    let cloned=root.path().join("copy.sqlite3");fs::write(&cloned,&*decoded[0].raw).unwrap();
    let reopened=rusqlite::Connection::open_with_flags(&cloned,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let values:(String,i64,String)=reopened.query_row("SELECT state,day,unknown FROM journal WHERE id='old'",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    assert_eq!(values,("wire_entered".into(),20762,"{\"false\":false,\"zero\":0}".into()));
    for bad in ["../outside","/absolute","C:/drive","data/../../other","data/zero\0","data/back\\slash","data/AUX.json","data/tail.","data/./value"]{
        assert!(files::encode(&[entry(bad,b"secret")],vec![]).is_err(),"{bad:?}");
    }
    assert!(files::encode(&[entry("data/A.json",b"a"),entry("data/a.json",b"b")],vec![]).is_err());
    let mut changed=raw.to_vec();changed.push(0);assert!(files::decode(&changed).is_err());
    assert!(files::decode(&raw[..raw.len()-1]).is_err());
}
#[test]
fn capture_detects_equal_byte_physical_replacement_and_new_receipt(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("original.json");fs::write(&path,b"{\"x\":false}").unwrap();
    let captured=Captured::load(root.path(),None).unwrap();captured.recheck().unwrap();
    fs::rename(&path,root.path().join("retained.lock")).unwrap();fs::write(&path,b"{\"x\":false}").unwrap();
    assert!(captured.recheck().is_err());
    let next=Captured::load(root.path(),None).unwrap();fs::write(root.path().join("new-receipt.json"),b"{}").unwrap();
    assert!(next.recheck().is_err());
}
#[test]
fn session_log_rotation_does_not_change_the_captured_business_generation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::write(path.join("receipt.json"), br#"{"state":"attempted"}"#).unwrap();
    let logs = path.join("session-logs-v1");
    fs::create_dir(&logs).unwrap();
    let first = logs.join("first.log");
    fs::write(&first, b"first session entry").unwrap();
    let original = Captured::load(path, None).unwrap();
    assert_eq!(original.entries.len(), 1);
    assert_eq!(original.entries[0].path, "data/receipt.json");
    fs::write(&first, b"additional session entries").unwrap();
    fs::write(logs.join("second.log"), b"after rotation").unwrap();
    original.recheck().unwrap();
    fs::write(path.join("receipt.json"), br#"{"state":"confirmed"}"#).unwrap();
    assert!(original.recheck().is_err());
}
#[test]
fn activity_discovery_transfer_checks_role_filename_and_physical_aliases() {
    let legacy = format!("legacy/activity_discovery/{DISCOVERY_LEAF}");
    let alias = format!("data/{legacy}");
    let native = format!("data/activity_discovery/{DISCOVERY_LEAF}");
    let valid = files::encode(
        &[entry(&legacy, DISCOVERY_SNAPSHOT), entry(&native, DISCOVERY_SNAPSHOT)],
        vec![],
    )
    .unwrap();
    let (_, decoded) = files::decode(&valid).unwrap();
    assert_eq!(decoded[0].raw.as_slice(), DISCOVERY_SNAPSHOT);
    assert_eq!(decoded[1].raw.as_slice(), DISCOVERY_SNAPSHOT);
    let duplicate = files::encode(
        &[entry(&legacy, DISCOVERY_SNAPSHOT), entry(&alias, DISCOVERY_SNAPSHOT)],
        vec![],
    )
    .unwrap();
    assert!(files::decode(&duplicate).is_err());

    let mut wrong: serde_json::Value = serde_json::from_slice(DISCOVERY_SNAPSHOT).unwrap();
    wrong["scope"]["rid"] = json!(8);
    let corrupt = |value: &serde_json::Value| {
        files::encode(&[entry(&legacy, &serde_json::to_vec(value).unwrap())], vec![]).unwrap()
    };
    assert!(files::decode(&corrupt(&wrong)).is_err());
    wrong["scope"]["rid"] = json!(7);
    wrong["history"][0]["token"] = json!("fixture-extra-field");
    assert!(files::decode(&corrupt(&wrong)).is_err());
}

#[cfg(windows)]
#[test]
fn activity_discovery_transfer_carries_legacy_and_old_android_snapshots_and_retains_older_return() {
    let root = tempfile::tempdir().unwrap();
    let (source, legacy, _) = original_hardlinked_source(root.path());
    let pack = |root: &Path, scope: DataScope| {
        let mut sealed = Vec::new();
        export_scoped(root, scope, PASSWORD, |raw| {
            sealed = raw.to_vec();
            Ok(())
        }, || Ok(())).unwrap();
        sealed
    };
    let earlier = pack(&source, DataScope::LegacyAndroidPackage);
    let relative = Path::new("activity_discovery").join(DISCOVERY_LEAF);
    for folder in [&source, &legacy] {
        let snapshots = folder.join("activity_discovery");
        fs::create_dir(&snapshots).unwrap();
        fs::write(folder.join(&relative), DISCOVERY_SNAPSHOT).unwrap();
        fs::write(snapshots.join("activity-discovery.lock"), []).unwrap();
        fs::write(snapshots.join("abandoned.tmp"), b"non-snapshot file").unwrap();
    }
    fs::create_dir(source.join("app_webview")).unwrap();
    fs::write(source.join("app_webview/private-test"), b"not application data").unwrap();

    let captured = Captured::load_scoped(&source, Some(&legacy), true, true).unwrap();
    assert_eq!(captured.entries.iter().filter(|row| row.discovery_key().is_some()).count(), 2);
    assert!(!captured.entries.iter().any(|row|
        row.path.contains("app_webview") || row.path.ends_with("abandoned.tmp")
            || row.path.ends_with("activity-discovery.lock")));
    drop(captured);
    assert!(import_scoped(&source, DataScope::LegacyAndroidPackage, &earlier, PASSWORD, true, || Ok(())).is_err());
    let older_receiver = root.path().join("older-receiver");
    import(&older_receiver, &earlier, PASSWORD).unwrap();
    let returned = pack(&older_receiver, DataScope::DedicatedDirectory);
    import_scoped(&source, DataScope::LegacyAndroidPackage, &returned, PASSWORD, true, || Ok(())).unwrap();
    let returned_generation = generation::folder(&source).unwrap();
    assert_eq!(fs::read(returned_generation.join(&relative)).unwrap(), DISCOVERY_SNAPSHOT);
    assert_eq!(fs::read(returned_generation.join("legacy").join(&relative)).unwrap(), DISCOVERY_SNAPSHOT);
    assert_eq!(fs::read(source.join(&relative)).unwrap(), DISCOVERY_SNAPSHOT);
    assert_eq!(fs::read(legacy.join(&relative)).unwrap(), DISCOVERY_SNAPSHOT);

    let current = pack(&source, DataScope::LegacyAndroidPackage);
    let destination = root.path().join("destination");
    import(&destination, &current, PASSWORD).unwrap();
    let generation = generation::folder(&destination).unwrap();
    let restored_legacy = crate::settings::Store::new(generation.join("settings-v1.protected"))
        .legacy_source().unwrap().unwrap();
    assert_eq!(fs::read(generation.join(&relative)).unwrap(), DISCOVERY_SNAPSHOT);
    assert_eq!(fs::read(restored_legacy.join(&relative)).unwrap(), DISCOVERY_SNAPSHOT);
    assert!(!generation.join("app_webview").exists());
    assert!(!restored_legacy.join("activity_discovery/abandoned.tmp").exists());
}

#[test]
fn active_sqlite_sidecars_refuse_before_read_only_connection_can_write_shm(){
    let root=tempfile::tempdir().unwrap();let db=root.path().join("receipts.sqlite3");let connection=rusqlite::Connection::open(&db).unwrap();
    connection.execute_batch("CREATE TABLE receipts(state TEXT); INSERT INTO receipts VALUES('attempted');").unwrap();drop(connection);
    fs::write(root.path().join("receipts.sqlite3-wal"),b"original-wal").unwrap();
    let before=fs::read(&db).unwrap();assert!(Captured::load(root.path(),None).is_err());
    assert_eq!(fs::read(&db).unwrap(),before);assert!(!root.path().join("receipts.sqlite3-shm").exists());
}
#[test]
fn unowned_root_legacy_tree_is_ordinary_data_and_cannot_disappear_from_capture_or_recheck(){
    let root=tempfile::tempdir().unwrap();let legacy=root.path().join("legacy");fs::create_dir_all(legacy.join("backups")).unwrap();
    let sentinel=br#"{"unknown":false,"zero":0,"state":"attempted"}"#;
    fs::write(legacy.join("user-unknown.json"),sentinel).unwrap();
    fs::write(legacy.join("backups/retained.json"),b"original nested backup").unwrap();
    fs::write(legacy.join("accounts-v1.lock"),b"unowned nested name is user data").unwrap();
    let captured=Captured::load(root.path(),None).unwrap();
    assert_eq!(captured.entries.iter().find(|entry|entry.path=="data/legacy/user-unknown.json").unwrap().raw.as_slice(),sentinel);
    assert!(captured.entries.iter().any(|entry|entry.path=="data/legacy/backups/retained.json"));
    assert!(captured.entries.iter().any(|entry|entry.path=="data/legacy/accounts-v1.lock"));
    captured.recheck().unwrap();
    fs::write(legacy.join("new-receipt.json"),br#"{"state":"wire_entered"}"#).unwrap();
    assert!(captured.recheck().is_err());
    assert_eq!(fs::read(legacy.join("user-unknown.json")).unwrap(),sentinel);
}
#[test]
fn saved_root_legacy_is_scanned_once_with_canonical_namespace_and_foreign_root_collision_refuses(){
    let root=tempfile::tempdir().unwrap();let data=root.path().join("data");let legacy=data.join("legacy");
    fs::create_dir_all(legacy.join("idle_reward_receipts")).unwrap();
    fs::write(legacy.join("task_params.json"),b"{}").unwrap();
    fs::write(legacy.join("idle_reward_receipts/original.json"),br#"{"state":"pending"}"#).unwrap();
    let canonical=legacy.canonicalize().unwrap();let captured=Captured::load(&data,Some(&canonical)).unwrap();
    assert_eq!(captured.entries.iter().filter(|entry|entry.path=="legacy/task_params.json").count(),1);
    assert!(!captured.entries.iter().any(|entry|entry.path.starts_with("data/legacy/")));captured.recheck().unwrap();
    let foreign=root.path().join("foreign-source");fs::create_dir(&foreign).unwrap();fs::write(foreign.join("task_params.json"),b"{}").unwrap();
    assert!(Captured::load(&data,Some(&foreign)).is_err());
    assert_eq!(fs::read(legacy.join("idle_reward_receipts/original.json")).unwrap(),br#"{"state":"pending"}"#);
}

#[cfg(windows)]
fn full_source(root:&Path)->std::path::PathBuf{
    let data=root.join("app");fs::create_dir(&data).unwrap();
    let legacy_accounts=root.join("accounts-source.json");
    let original=json!([{"account":"migration-fixture-1","password":"fixture-password-1","channel":"gjx","enabled":false,"note":"original note","primary_role":{"rid":7,"srv_id":"ns_300","name":"迁移角色"},"futureUnknown":{"off":false,"count":0,"opaque":"retain"}}]);
    fs::write(&legacy_accounts,serde_json::to_vec(&original).unwrap()).unwrap();
    let accounts=crate::accounts::Store::new(data.join("accounts-v1.json"));accounts.import_legacy(None,&legacy_accounts).unwrap();
    let settings=crate::settings::Store::new(data.join("settings-v1.protected"));let before=settings.snapshot().unwrap();
    settings.save_workspace(before.revision.as_deref(),crate::settings::Workspace{dense:false,auto_reconnect:false,full_approval:false},vec![]).unwrap();
    // Use the owning full protected document to create a future setting that public
    // Snapshot intentionally omits. Transfer must preserve it exactly.
    let path=data.join("settings-v1.protected");let encoded=fs::read_to_string(&path).unwrap();let plain=crate::credentials::unprotect(&encoded).unwrap();
    let mut document:serde_json::Value=serde_json::from_slice(&plain).unwrap();document["params"]["future-module"]=json!({"enabled":false,"max":0,"opaque":{"keep":7}});
    document["archive"]["future-original.json"]=json!({"unknown":false,"count":0});
    fs::write(&path,crate::credentials::protect(&serde_json::to_vec(&document).unwrap()).unwrap()).unwrap();data
}
#[cfg(windows)]
#[test]
fn scheduler_transfer_retains_interrupted_owner_archived_row_and_role_fence_after_reopen(){
    use crate::scheduler::{Store,Target};
    let dir=tempfile::tempdir().unwrap();
    let source=full_source(dir.path());let destination=dir.path().join("receiver");
    let owner=crate::accounts::Store::new(source.join("accounts-v1.json")).snapshot().unwrap().accounts[0].id.clone();
    let row=|id:&str| json!({"id":id,"name":id,"enabled":true,"mode":"interval","time":"08:00",
        "interval_min":1,"days":[0,1,2,3,4,5,6],"tasks":["sign"],"accounts":[],
        "native_account_ids":[owner],"last_run":0,"last_date":"","run_count":0,"future":[false,0]});
    let mut held=row("interrupted");
    held["dispatch_state"]=json!("started");held["native_last_result"]=json!("running");
    held["native_run_id"]=json!(uuid::Uuid::new_v4());held["native_attempt"]=json!(uuid::Uuid::new_v4());
    held["native_targets"]=json!([{"accountId":owner,"rid":7,"serverId":"ns_300"}]);
    let mut removed=row("removed");removed["native_last_result"]=json!("completed");
    let original=serde_json::to_vec_pretty(&json!({"schema":1,"offsetSeconds":28800,"legacyArchive":null,
        "rows":[held,row("other")],"removedPlans":[removed]})).unwrap();
    let leaf="scheduler-v1.json";fs::write(source.join(leaf),&original).unwrap();
    let mut package=Vec::new();export(&source,PASSWORD,|bytes|{package=bytes.to_vec();Ok(())}).unwrap();
    import(&destination,&package,PASSWORD).unwrap();
    let active=generation::folder(&destination).unwrap();let path=active.join(leaf);
    assert_eq!(fs::read(&path).unwrap(),original);assert_eq!(fs::read(source.join(leaf)).unwrap(),original);
    let reopened=Store::new(path.clone());let view=reopened.snapshot(200000).unwrap();
    assert_eq!(view.rows.len(),2);assert!(view.rows.iter().all(|p|p.id!="removed"));
    let stopped=view.rows.iter().find(|p|p.id=="interrupted").unwrap();
    assert!(!stopped.due&&stopped.next_at.is_none());assert_eq!(stopped.targets[0].account_id,owner);
    let target=|rid|vec![Target{account_id:"other-alias".into(),rid,server_id:"ns_300".into()}];
    assert!(reopened.reserve(view.revision.as_deref(),"other",target(7),200000,true).is_err());
    assert_eq!(fs::read(&path).unwrap(),original);
    reopened.reserve(view.revision.as_deref(),"other",target(8),200000,true).unwrap();
    let saved:serde_json::Value=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["removedPlans"][0],removed);assert_eq!(saved["rows"][0],held);
}
#[cfg(windows)]
#[test]
fn xigu_profile_survives_legacy_android_package_transfer() {
    let root = tempfile::tempdir().unwrap();
    let source = full_source(root.path());
    let destination = root.path().join("xigu-receiver");
    let sdk = serde_json::to_vec(&json!({"game_id":"45","game_appid":"fixture-game",
        "game_name":"Fixture","access_key":"fixture-sdk-key",
        "game_url":"https://sdk.hdsedjem.com","promote_id":"",
        "promote_account":"","device_name":"android"})).unwrap();
    let cipher = crate::credentials::protect(&sdk).unwrap();
    let leaf = crate::login::xigu::PROFILE_FILE;
    assert!(files::android_package_data_entry(leaf));
    fs::write(source.join(leaf), &cipher).unwrap();
    fs::create_dir(source.join("app_webview")).unwrap();
    fs::write(source.join("app_webview/private"), b"not business data").unwrap();
    let mut package = Vec::new();
    export_scoped(&source, DataScope::LegacyAndroidPackage, PASSWORD, |bytes| {
        package = bytes.to_vec();
        Ok(())
    }, || Ok(())).unwrap();
    import(&destination, &package, PASSWORD).unwrap();
    let active = generation::folder(&destination).unwrap();
    let restored = fs::read_to_string(active.join(leaf)).unwrap();
    assert_ne!(restored, cipher);
    assert_eq!(crate::credentials::unprotect(&restored).unwrap().as_slice(), sdk);
    assert_eq!(crate::login::xigu::Profile::load(&active).unwrap().summary().game_name, "Fixture");
    assert!(!active.join("app_webview").exists());
}

#[cfg(windows)]
#[test]
fn full_password_transfer_keeps_account_unknown_bindings_settings_false_zero_and_round_trip(){
    let root=tempfile::tempdir().unwrap();let source=full_source(root.path());let destination=root.path().join("destination");
    let sdk = serde_json::to_vec(&json!({"game_id":"45","game_appid":"fixture-game","game_name":"Fixture",
        "access_key":"fixture-sdk-key","game_url":"https://sdk.hdsedjem.com",
        "promote_id":"","promote_account":"","device_name":"android"})).unwrap();
    let sdk_cipher = crate::credentials::protect(&sdk).unwrap();
    fs::write(source.join(crate::login::xigu::PROFILE_FILE), &sdk_cipher).unwrap();
    let original_account=fs::read(source.join("accounts-v1.json")).unwrap();let original_settings=fs::read(source.join("settings-v1.protected")).unwrap();
    let mut package=Vec::new();let exported=export(&source,PASSWORD,|sealed|{package=sealed.to_vec();Ok(())}).unwrap();
    assert!(generation::source_hold(&source).unwrap());
    let paused_settings=crate::settings::Store::new(source.join("settings-v1.protected"));
    let revision=paused_settings.snapshot().unwrap().revision;
    assert!(paused_settings.save_workspace(revision.as_deref(),crate::settings::Workspace{dense:true,auto_reconnect:true,full_approval:false},vec![]).is_err());
    let paused_accounts=crate::accounts::Store::new(source.join("accounts-v1.json"));
    let revision=paused_accounts.snapshot().unwrap().revision;
    let new=crate::accounts::NewAccount::temporary("paused-fixture".into(),"fixture-only".into(),crate::login::Channel::Gjx);
    assert!(paused_accounts.add(revision.as_deref(),new).is_err());
    assert_eq!(exported.accounts,1);assert!(!exported.generation_changed);
    assert!(!package.windows(b"fixture-password-1".len()).any(|part|part==b"fixture-password-1"));
    let imported=import(&destination,&package,PASSWORD).unwrap();assert_eq!(imported.accounts,1);assert!(imported.generation_changed);
    let active=generation::folder(&destination).unwrap();assert_ne!(active,destination);
    let moved_sdk = fs::read_to_string(active.join(crate::login::xigu::PROFILE_FILE)).unwrap();
    assert_ne!(moved_sdk, sdk_cipher);
    assert_eq!(crate::credentials::unprotect(&moved_sdk).unwrap().as_slice(), sdk);
    assert_eq!(crate::login::xigu::Profile::load(&active).unwrap().summary().game_name, "Fixture");
    let rows=crate::accounts::Store::new(active.join("accounts-v1.json")).snapshot().unwrap();
    assert!(!rows.accounts[0].enabled);assert_eq!(rows.accounts[0].primary_role.as_ref().unwrap().rid,7);
    let restored:serde_json::Value=serde_json::from_slice(&fs::read(active.join("accounts-v1.json")).unwrap()).unwrap();
    let unknown=crate::credentials::unprotect(restored["accounts"][0]["extraProtected"].as_str().unwrap()).unwrap();
    let unknown:serde_json::Value=serde_json::from_slice(&unknown).unwrap();assert_eq!(unknown["futureUnknown"],json!({"off":false,"count":0,"opaque":"retain"}));
    let current=fs::read_to_string(active.join("settings-v1.protected")).unwrap();let current=crate::credentials::unprotect(&current).unwrap();let current:serde_json::Value=serde_json::from_slice(&current).unwrap();
    assert_eq!(current["workspace"],json!({"dense":false,"autoReconnect":false}));assert_eq!(current["params"]["future-module"],json!({"enabled":false,"max":0,"opaque":{"keep":7}}));assert_eq!(current["archive"]["future-original.json"],json!({"unknown":false,"count":0}));
    assert_eq!(fs::read(source.join("accounts-v1.json")).unwrap(),original_account);assert_eq!(fs::read(source.join("settings-v1.protected")).unwrap(),original_settings);
    let mut back=Vec::new();export(&destination,PASSWORD,|sealed|{back=sealed.to_vec();Ok(())}).unwrap();
    let original_hold=fs::read(source.join("transfer-source-hold.protected")).unwrap();
    assert!(import_return(&source,&back,"wrong-return-password").is_err());
    assert!(import_return(&source,&package,PASSWORD).is_err());
    assert_eq!(generation::folder(&source).unwrap(),source);
    import_return(&source,&back,PASSWORD).unwrap();
    assert!(generation::source_hold(&source).unwrap());
    assert_eq!(fs::read(source.join("transfer-source-hold.protected")).unwrap(),original_hold);
    assert!(generation::source_hold(&destination).unwrap());
    assert_ne!(generation::folder(&source).unwrap(),source);
    let active=generation::folder(&source).unwrap();
    assert_eq!(crate::login::xigu::Profile::load(&active).unwrap().summary().game_name, "Fixture");
    let paused=crate::settings::Store::new(active.join("settings-v1.protected"));
    let revision=paused.snapshot().unwrap().revision;
    assert!(paused.save_workspace(revision.as_deref(),crate::settings::Workspace{dense:true,auto_reconnect:true,full_approval:false},vec![]).is_err());
    generation::clear_source_hold(&source).unwrap();
    assert!(paused.save_workspace(revision.as_deref(),crate::settings::Workspace{dense:true,auto_reconnect:true,full_approval:false},vec![]).is_ok());
}

#[cfg(windows)]
#[test]
fn transferred_store_locks_allow_send_and_old_active_generation_recovers() {
    use crate::{accounts::{Binding, NewAccount, Store}, login::Channel};

    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    let mut row = NewAccount::temporary("migrated-test".into(), "fixture-password".into(), Channel::Gjx);
    row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
    Store::new(source.join("accounts-v1.json")).add(None, row).unwrap();
    let mut package = Vec::new();
    export(&source, PASSWORD, |bytes| {
        package.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    import(&destination, &package, PASSWORD).unwrap();
    let data = generation::folder(&destination).unwrap();
    let account = data.join("accounts-v1.json");
    let settings = data.join("settings-v1.protected");
    let lock = data.join("accounts-v1.lock");
    let settings_lock = data.join("settings-v1.lock");
    let before = fs::read(&account).unwrap();
    let settings_before = fs::read(&settings).unwrap();
    let store = Store::new(account.clone());
    let saved = store.snapshot().unwrap();
    let id = saved.accounts[0].id.clone();
    let selected = store.select_batch(saved.revision.as_deref(), &[id.clone()]).unwrap();
    let guard = selected.guard_for(&id).unwrap().unwrap();
    drop(guard.send_permit().unwrap());

    fs::remove_file(&settings_lock).unwrap();
    generation::initialize_active_store_locks(&destination).unwrap();
    assert!(settings_lock.is_file(), "repair even when the account lock exists");

    fs::remove_file(&lock).unwrap();
    fs::remove_file(&settings_lock).unwrap();
    assert!(guard.send_permit().is_err());
    let exclusive = generation::Exclusive::acquire(&destination).unwrap();
    generation::set_source_hold(&exclusive).unwrap();
    drop(exclusive);
    generation::initialize_active_store_locks(&destination).unwrap();
    assert!(generation::source_hold(&destination).unwrap());
    assert!(!lock.exists() && !settings_lock.exists());

    generation::clear_source_hold(&destination).unwrap();
    generation::initialize_active_store_locks(&destination).unwrap();
    generation::initialize_active_store_locks(&destination).unwrap();
    assert!(settings_lock.is_file());
    drop(guard.send_permit().unwrap());
    assert_eq!(fs::read(&account).unwrap(), before);
    assert_eq!(fs::read(&settings).unwrap(), settings_before);
    assert_eq!(generation::folder(&destination).unwrap(), data);
}

#[cfg(windows)]
#[test]
fn first_device_transfer_accepts_only_local_preferences_and_retains_originals() {
    use crate::settings::{Store, Workspace};
    let temp = tempfile::tempdir().unwrap();
    let source = full_source(temp.path());
    let mut package = Vec::new();
    export(&source, PASSWORD, |sealed| {
        package = sealed.to_vec();
        Ok(())
    }).unwrap();

    let seed = |leaf: &str, local_task_change: bool| {
        let root = temp.path().join(leaf);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("settings-v1.protected");
        let store = Store::new(path.clone());
        let selected = if local_task_change { vec!["sign".into()] } else { store.snapshot().unwrap().selected };
        store.save_workspace(None, Workspace { dense: true, auto_reconnect: false, full_approval: false }, selected).unwrap();
        (root, fs::read(path).unwrap())
    };
    for leaf in ["desktop", "android-package/workbench-data-v1"] {
        let (destination, _) = seed(leaf, false);
        let store = Store::new(destination.join("settings-v1.protected"));
        let saved = store.snapshot().unwrap();
        store.save_activity_discovery_enabled(saved.revision.as_deref(), false).unwrap();
        if leaf.starts_with("android-package/") {
            assert_eq!(store.ensure_local_workspace().unwrap().task_source, Some(crate::settings::TaskSource::Local));
        }
        let original = fs::read(destination.join("settings-v1.protected")).unwrap();
        let backups = fs::read_dir(&destination).unwrap().filter_map(|item| {
            let path = item.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if name.ends_with(".recovery") || name.ends_with(".backup") {
                Some((path.clone(), fs::read(path).unwrap()))
            } else {
                None
            }
        }).collect::<Vec<_>>();
        assert!(!backups.is_empty());
        let imported = import(&destination, &package, PASSWORD).unwrap();
        assert_eq!(imported.accounts, 1);
        let active = generation::folder(&destination).unwrap();
        assert_ne!(active, destination);
        let accounts = crate::accounts::Store::new(active.join("accounts-v1.json")).snapshot().unwrap();
        assert_eq!(accounts.accounts[0].primary_role.as_ref().unwrap().rid, 7);
        let settings = Store::new(active.join("settings-v1.protected")).snapshot().unwrap();
        assert_eq!(settings.workspace, Workspace { dense: false, auto_reconnect: false, full_approval: false });
        assert_eq!(fs::read(destination.join("settings-v1.protected")).unwrap(), original);
        for (path, original) in backups {
            assert_eq!(fs::read(path).unwrap(), original);
        }
    }

    let (tasks, tasks_raw) = seed("task-change", true);
    let (receipt, receipt_raw) = seed("receipt", false);
    let auto_local = temp.path().join("initialized-with-business-data");
    let auto_settings = auto_local.join("settings-v1.protected");
    let auto_store = Store::new(auto_settings.clone());
    let first = auto_store.ensure_local_workspace().unwrap();
    assert_eq!(auto_store.ensure_local_workspace().unwrap().revision, first.revision);
    let auto_raw = fs::read(&auto_settings).unwrap();
    let gift = auto_store.legacy_source().unwrap().unwrap().join("giftcodes.txt");
    fs::write(&gift, b"PRESERVE_ORIGINAL_CODE").unwrap();
    let journal = receipt.join("free-rewards-v1.sqlite3");
    let connection = rusqlite::Connection::open(&journal).unwrap();
    connection.execute_batch("CREATE TABLE pending (state TEXT); INSERT INTO pending VALUES ('unknown');").unwrap();
    drop(connection);
    let journal_raw = fs::read(&journal).unwrap();
    let (exported, exported_raw) = seed("previously-exported", false);
    export(&exported, PASSWORD, |_| Ok(())).unwrap();
    generation::clear_source_hold(&exported).unwrap();
    let (old_roster, roster_settings) = seed("old-roster", false);
    let roster = old_roster.join("accounts_saved.json");
    fs::write(&roster, b"[]").unwrap();
    for (destination, original) in [(&tasks, tasks_raw), (&receipt, receipt_raw),
        (&exported, exported_raw), (&old_roster, roster_settings), (&auto_local, auto_raw)] {
        let result = import(destination, &package, PASSWORD);
        assert!(result.unwrap_err().contains("已有独立数据"));
        assert!(generation::pointer_revision(destination).unwrap().is_none());
        assert_eq!(fs::read(destination.join("settings-v1.protected")).unwrap(), original);
    }
    assert_eq!(fs::read(journal).unwrap(), journal_raw);
    assert_eq!(fs::read(roster).unwrap(), b"[]");
    assert_eq!(fs::read(gift).unwrap(), b"PRESERVE_ORIGINAL_CODE");
    let (cleared, _) = seed("cleared-task-selection", true);
    let store = Store::new(cleared.join("settings-v1.protected"));
    let saved = store.snapshot().unwrap();
    let defaults = Store::new(temp.path().join("defaults").join("settings-v1.protected")).snapshot().unwrap();
    store.save_workspace(saved.revision.as_deref(), saved.workspace, defaults.selected).unwrap();
    assert!(import(&cleared, &package, PASSWORD).unwrap_err().contains("已有独立数据"));
    assert!(generation::pointer_revision(&cleared).unwrap().is_none());
}

#[cfg(windows)]
#[test]
fn paused_return_never_adopts_an_unrelated_package_even_from_an_empty_source() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("empty-source");
    let other_root = root.path().join("other");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&other_root).unwrap();
    let other = full_source(&other_root);
    let mut unrelated = Vec::new();
    export(&other, PASSWORD, |bytes| { unrelated.extend_from_slice(bytes); Ok(()) }).unwrap();
    assert!(import_return(&source, &unrelated, PASSWORD).is_err());
    export(&source, PASSWORD, |_| Ok(())).unwrap();
    let checkpoint = fs::read(source.join("transfer-checkpoint.protected")).unwrap();
    let hold = fs::read(source.join("transfer-source-hold.protected")).unwrap();
    assert!(import_return(&source, &unrelated, PASSWORD).is_err());
    assert_eq!(generation::folder(&source).unwrap(), source);
    assert_eq!(fs::read(source.join("transfer-checkpoint.protected")).unwrap(), checkpoint);
    assert_eq!(fs::read(source.join("transfer-source-hold.protected")).unwrap(), hold);
}
#[cfg(windows)]
#[test]
fn execution_history_moves_between_device_keys_without_changing_record_or_source() {
    use crate::{
        free_rewards::Kind as ResultKind,
        history::{ManualDailyHistoryStep, Outcome, Query, Record, Store, Verification},
        login::service::ManualDailyPhase,
    };
    let root = tempfile::tempdir().unwrap();
    let source = full_source(root.path());
    let original = source.join(crate::history::migration::LEAF);
    let mut record = Record::failed_attempt(
        &crate::accounts::Binding { rid: 7, server_id: "ns_300".into(), name: "Original role".into() },
        vec![],
        "retained uncertain result".into(),
    );
    record.results.push(Outcome {
        task: "dispatch".into(), kind: ResultKind::Pending, done: 1,
        remaining_rewards: 0, detail: "Second assignment pending".into(), observations: vec![],
    });
    record.verification.push(Verification {
        task: "dispatch".into(), write_result_unknown: true, mirror_finalization_pending: false,
    });
    record.steps.push(ManualDailyHistoryStep {
        task: "dispatch".into(), phase: ManualDailyPhase::Completed, detail: "First assignment confirmed".into(),
    });
    record.steps.push(ManualDailyHistoryStep {
        task: "dispatch".into(), phase: ManualDailyPhase::Pending, detail: "Second assignment unknown".into(),
    });
    record.caretaker_maintenance = true;
    Store::new(&original).append(&record).unwrap();
    let source_before = fs::read(&original).unwrap();
    let cipher = |path: &Path| -> String {
        rusqlite::Connection::open(path).unwrap().query_row(
            "SELECT protected FROM task_run_history", [], |row| row.get(0),
        ).unwrap()
    };
    let original_cipher = cipher(&original);
    let mut bundle = Vec::new();
    export(&source, PASSWORD, |sealed| { bundle.extend_from_slice(sealed); Ok(()) }).unwrap();
    assert_eq!(fs::read(&original).unwrap(), source_before);
    let plain = envelope::open(PASSWORD, &bundle).unwrap();
    let (manifest, mut entries) = files::decode(&plain).unwrap();
    let leaf = format!("data/{}", crate::history::migration::LEAF);
    let portable = format!("secrets/{}", hash(original_cipher.as_bytes()));
    let raw = entries.iter().find(|entry| entry.path == portable).unwrap().raw.clone();
    assert_eq!(&*raw, &serde_json::to_vec(&record).unwrap());
    // Model a foreign Android key while retaining the authenticated history payload.
    let foreign_cipher = "android-keystore-aesgcm-v1:foreign-device-cipher";
    assert!(crate::credentials::unprotect(foreign_cipher).is_err());
    let copy = root.path().join("foreign.sqlite3");
    fs::copy(&original, &copy).unwrap();
    let db = rusqlite::Connection::open(&copy).unwrap();
    db.execute("UPDATE task_run_history SET protected=?1", [foreign_cipher]).unwrap();
    drop(db);
    let foreign = fs::read(&copy).unwrap();
    let incoming = entries.iter_mut().find(|entry| entry.path == &*leaf).unwrap();
    incoming.raw = Zeroizing::new(foreign.clone());
    let ancestors = {
        let mut values = manifest.ancestors.clone();
        values.push(files::fingerprint(&entries));
        values
    };
    let seal = |entries: &[Entry]| {
        envelope::seal(PASSWORD, &files::encode(entries, ancestors.clone()).unwrap()).unwrap()
    };
    let no_history_secret = seal(&entries);
    let refused = root.path().join("refused");
    assert!(import(&refused, &no_history_secret, PASSWORD).is_err());
    assert_eq!(generation::folder(&refused).unwrap(), refused);

    let portable = entries.iter_mut().find(|entry| entry.path == portable).unwrap();
    portable.path = format!("secrets/{}", hash(foreign_cipher.as_bytes()));
    let destination = root.path().join("destination-with-history");
    import(&destination, &seal(&entries), PASSWORD).unwrap();
    let active = generation::folder(&destination).unwrap().join(crate::history::migration::LEAF);
    let saved_cipher = cipher(&active);
    assert_ne!(saved_cipher, foreign_cipher);
    assert_eq!(&*crate::credentials::unprotect(&saved_cipher).unwrap(), &*raw);
    let reopened = Store::new(&active);
    let list = reopened.list(&Query { issues_only: true, limit: 5, ..Query::default() }).unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(serde_json::to_value(reopened.get(&record.id).unwrap().unwrap()).unwrap(),
        serde_json::to_value(&record).unwrap());
    assert_eq!(fs::read(&original).unwrap(), source_before);
    assert_eq!(fs::read(&copy).unwrap(), foreign);
}
#[cfg(windows)]
#[test]
fn wrong_password_tamper_unknown_destination_and_new_receipt_leave_original_generation_untouched(){
    let root=tempfile::tempdir().unwrap();let source=full_source(root.path());let mut package=Vec::new();
    export(&source,PASSWORD,|sealed|{package=sealed.to_vec();Ok(())}).unwrap();
    let target=root.path().join("destination");fs::create_dir(&target).unwrap();fs::write(target.join("user-unknown.json"),br#"{"keep":false}"#).unwrap();
    let before=fs::read(target.join("user-unknown.json")).unwrap();
    assert!(import(&target,&package,"wrong-password-1").is_err());assert!(!target.join("data-generations").exists());
    let index=package.len()-1;package[index]^=1;assert!(import(&target,&package,PASSWORD).is_err());package[index]^=1;
    assert!(import(&target,&package,PASSWORD).is_err());assert_eq!(fs::read(target.join("user-unknown.json")).unwrap(),before);assert_eq!(generation::folder(&target).unwrap(),target);
    // Old source is a valid ancestor, but a receipt written after export bars replacement.
    fs::write(source.join("new-receipt.json"),br#"{"state":"wire_entered"}"#).unwrap();
    assert!(import(&source,&package,PASSWORD).is_err());assert_eq!(generation::folder(&source).unwrap(),source);
}
#[cfg(windows)]
#[test]
fn generation_gate_excludes_store_writer_and_stale_store_after_pointer_switch(){
    let root=tempfile::tempdir().unwrap();let source=full_source(root.path());let accounts=crate::accounts::Store::new(source.join("accounts-v1.json"));
    let before=accounts.snapshot().unwrap();let row=before.accounts[0].clone();
    let exclusive=generation::Exclusive::acquire(&source).unwrap();
    assert!(accounts.edit(before.revision.as_deref(),&row.id,crate::accounts::EditAccount{account:row.account.clone(),channel:row.channel,note:"blocked".into(),enabled:true,password:None,clear_binding:false}).is_err());drop(exclusive);
    let staged=generation::Staged::new(&generation::Exclusive::acquire(&source).unwrap()).unwrap();
    staged.write("data/accounts-v1.json",&fs::read(source.join("accounts-v1.json")).unwrap()).unwrap();staged.commit(vec![],||Ok(())).unwrap();
    assert!(accounts.edit(before.revision.as_deref(),&row.id,crate::accounts::EditAccount{account:row.account,channel:row.channel,note:"stale".into(),enabled:true,password:None,clear_binding:false}).is_err());
    assert_eq!(accounts.snapshot().unwrap().revision,before.revision);
}
#[cfg(windows)]
#[test]
fn source_pause_precedes_export_publication_and_survives_sink_failure_and_restart(){
    let root=tempfile::tempdir().unwrap();let source=full_source(root.path());
    let error=export(&source,PASSWORD,|_|{
        assert!(generation::source_hold(&source).unwrap());
        Err("synthetic destination write failure".into())
    }).unwrap_err();
    assert_eq!(error,"synthetic destination write failure");assert!(generation::source_hold(&source).unwrap());
    generation::clear_source_hold(&source).unwrap();assert!(!generation::source_hold(&source).unwrap());
    fs::write(source.join("transfer-source-hold.protected"),b"corrupt original pause marker").unwrap();
    assert!(generation::source_hold(&source).is_err());
}
#[cfg(windows)]
#[test]
fn export_with_lost_publication_receipt_can_return_to_unchanged_paused_source() {
    let root = tempfile::tempdir().unwrap();
    let source = full_source(root.path());
    let original_settings = fs::read(source.join("settings-v1.protected")).unwrap();
    let pending = br#"{"state":"wire_entered","unknown":true}"#;
    fs::write(source.join("pending-receipt.json"), pending).unwrap();
    let document = root.path().join("published.nvtransfer");
    let error = export(&source, PASSWORD, |sealed| {
        assert!(generation::source_hold(&source).unwrap());
        fs::write(&document, sealed).unwrap();
        Err("synthetic provider close receipt failure".into())
    }).unwrap_err();
    assert_eq!(error, "synthetic provider close receipt failure");

    let package = fs::read(&document).unwrap();
    let receiver = root.path().join("receiver");
    assert_eq!(import(&receiver, &package, PASSWORD).unwrap().accounts, 1);
    let received = generation::folder(&receiver).unwrap();
    assert_eq!(fs::read(received.join("pending-receipt.json")).unwrap(), pending);
    let confirmed = br#"{"state":"confirmed"}"#;
    fs::write(received.join("confirmed-receipt.json"), confirmed).unwrap();
    let mut returning = Vec::new();
    export(&receiver, PASSWORD, |sealed| { returning.extend_from_slice(sealed); Ok(()) }).unwrap();

    assert!(generation::source_hold(&source).unwrap());
    assert!(import_return(&source, &package, PASSWORD).is_err());
    assert!(generation::pointer_revision(&source).unwrap().is_none());
    import_return(&source, &returning, PASSWORD).unwrap();
    let returned = generation::folder(&source).unwrap();
    assert!(generation::source_hold(&source).unwrap());
    assert_eq!(fs::read(returned.join("pending-receipt.json")).unwrap(), pending);
    assert_eq!(fs::read(returned.join("confirmed-receipt.json")).unwrap(), confirmed);
    assert_eq!(fs::read(source.join("settings-v1.protected")).unwrap(), original_settings);
    assert_eq!(fs::read(source.join("pending-receipt.json")).unwrap(), pending);
    assert!(!source.join("confirmed-receipt.json").exists());
}
#[cfg(windows)]
#[test]
fn failed_checkpoint_write_never_publishes_an_export() {
    let root = tempfile::tempdir().unwrap();
    let source = full_source(root.path());
    let checkpoint = source.join("transfer-checkpoint.protected");
    fs::create_dir(&checkpoint).unwrap();
    assert!(export(&source, PASSWORD, |_| panic!("export without a durable checkpoint")).is_err());
    assert!(generation::source_hold(&source).unwrap());
    assert!(checkpoint.is_dir());
}
#[cfg(windows)]
#[test]
fn transfer_publication_guard_rejects_revoked_export_and_import_without_changing_business_state(){
    let temp=tempfile::tempdir().unwrap();
    let source=full_source(temp.path());
    let accounts=source.join("accounts-v1.json");
    let settings=source.join("settings-v1.protected");
    let before=(fs::read(&accounts).unwrap(),fs::read(&settings).unwrap());
    let blocked=||Err::<(),_>("synthetic old picker epoch".to_owned());
    let fault=export_with_publication_guard(&source,PASSWORD,|_|panic!("revoked export wrote its sink"),blocked).unwrap_err();
    assert_eq!(fault,"synthetic old picker epoch");
    assert!(!generation::source_hold(&source).unwrap());
    assert!(!source.join("transfer-checkpoint.protected").exists());

    let fence=std::sync::Mutex::new(());
    let mut package=Vec::new();
    export_with_publication_guard(&source,PASSWORD,|sealed|{
        assert!(matches!(fence.try_lock(),Err(std::sync::TryLockError::WouldBlock)));
        assert!(generation::source_hold(&source).unwrap());
        package.extend_from_slice(sealed);
        Ok(())
    },||Ok(fence.lock().unwrap())).unwrap();
    assert!(fence.try_lock().is_ok());

    let target=temp.path().join("receiver");
    let fault=import_with_publication_guard(&target,&package,PASSWORD,false,||{
        assert!(generation::pointer_revision(&target).unwrap().is_none());
        assert_eq!(fs::read_dir(target.join("data-generations")).unwrap().count(),1);
        blocked()
    }).unwrap_err();
    assert_eq!(fault,"synthetic old picker epoch");
    assert_eq!(generation::folder(&target).unwrap(),target);
    assert_eq!(fs::read_dir(target.join("data-generations")).unwrap().count(),0);

    let summary=import_with_publication_guard(&target,&package,PASSWORD,false,||Ok(fence.lock().unwrap())).unwrap();
    assert_eq!(summary.accounts,1);
    let active=generation::folder(&target).unwrap();
    let reopened=crate::accounts::Store::new(active.join("accounts-v1.json")).snapshot().unwrap();
    assert_eq!(reopened.accounts[0].primary_role.as_ref().unwrap().rid,7);
    assert_eq!(fs::read(accounts).unwrap(),before.0);
    assert_eq!(fs::read(settings).unwrap(),before.1);
}
#[cfg(windows)]
#[test]
fn no_saved_source_exports_root_legacy_unknown_bytes_and_import_refuses_independent_destination_tree(){
    let root=tempfile::tempdir().unwrap();let source=full_source(root.path());
    let source_sentinel=source.join("legacy/user-unknown.json");fs::create_dir(source_sentinel.parent().unwrap()).unwrap();
    let sentinel=br#"{"original":false,"max":0,"pending":"retain"}"#;fs::write(&source_sentinel,sentinel).unwrap();
    let mut package=Vec::new();export(&source,PASSWORD,|sealed|{package=sealed.to_vec();Ok(())}).unwrap();
    let plain=envelope::open(PASSWORD,&package).unwrap();let(_,entries)=files::decode(&plain).unwrap();
    assert_eq!(entries.iter().find(|entry|entry.path=="data/legacy/user-unknown.json").unwrap().raw.as_slice(),sentinel);
    let independent=root.path().join("independent");fs::create_dir_all(independent.join("legacy")).unwrap();
    let original=br#"{"destination":true,"unknown":false}"#;fs::write(independent.join("legacy/user-unknown.json"),original).unwrap();
    assert!(import(&independent,&package,PASSWORD).is_err());
    assert_eq!(fs::read(independent.join("legacy/user-unknown.json")).unwrap(),original);
    assert_eq!(generation::folder(&independent).unwrap(),independent);
    assert!(generation::pointer_revision(&independent).unwrap().is_none());assert!(!independent.join("data-generations").exists());
    let fresh=root.path().join("fresh");import(&fresh,&package,PASSWORD).unwrap();
    assert_eq!(fs::read(generation::folder(&fresh).unwrap().join("legacy/user-unknown.json")).unwrap(),sentinel);
    assert_eq!(fs::read(source_sentinel).unwrap(),sentinel);
}

#[test]
fn pristine_sqlite_files_keep_zero_bytes_through_real_snapshot_and_semantic_readers(){
    let root=tempfile::tempdir().unwrap();let legacy=root.path().join("legacy");fs::create_dir(&legacy).unwrap();
    let free=root.path().join("free-rewards-v1.sqlite3");let spending=legacy.join("diamond_spending.sqlite3");
    fs::write(&free,[]).unwrap();fs::write(&spending,[]).unwrap();
    let captured=Captured::load(root.path(),Some(&legacy)).unwrap();captured.recheck().unwrap();
    assert!(captured.entries.iter().filter(|e|e.path.ends_with(".sqlite3")).all(|e|e.raw.is_empty()));
    let mut lineage=crate::migration_lineage::Capture::new();
    crate::migration_lineage::capture_databases(root.path(),Some(&legacy),&mut lineage).unwrap();
    crate::migration_lineage::verify_databases(root.path(),Some(&legacy)).unwrap();lineage.finish().unwrap();
    for path in [&free,&spending]{
        assert_eq!(fs::read(path).unwrap(),Vec::<u8>::new());
        for suffix in ["-journal","-wal","-shm"]{assert!(!std::path::PathBuf::from(format!("{}{suffix}",path.display())).exists());}
    }
    drop(captured);fs::write(&free,b"SQLite").unwrap();assert!(Captured::load(root.path(),Some(&legacy)).is_err());
    assert_eq!(fs::read(&free).unwrap(),b"SQLite");
}

#[cfg(windows)]
fn hardlink_count(path:&Path)->u32{
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
    let file=fs::File::open(path).unwrap();let mut information=BY_HANDLE_FILE_INFORMATION::default();
    assert_ne!(unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut information)},0);
    information.nNumberOfLinks
}
#[cfg(windows)]
fn original_hardlinked_source(root:&Path)->(std::path::PathBuf,std::path::PathBuf,std::path::PathBuf){
    let data=full_source(root);let legacy=root.join("original-legacy");let aliases=root.join("outside-links");
    fs::create_dir(&legacy).unwrap();fs::create_dir(&aliases).unwrap();
    let identity=crate::spending::identity("migration-fixture-1","gjx",7,"ns_300").unwrap();
    fs::write(legacy.join("task_params.json"),br#"{"sign":{"dry_run":false},"opaque":{"disabled":false,"amount":0}}"#).unwrap();
    fs::write(legacy.join("daily_presets.json"),br#"{"saved":{"name":"original","tasks":["sign"],"params":{"sign":{"dry_run":false},"opaque":{"disabled":false,"amount":0}}}}"#).unwrap();
    fs::write(legacy.join("unattended.json"),serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
        identity:{"daily_state":"blocked","daily_day":"2020-01-01","daily_reason":"original outcome unknown","daily_blocked":{"sign":"retain"}}
    }})).unwrap()).unwrap();
    fs::write(legacy.join("unattended.lock"),[0u8]).unwrap();
    fs::create_dir(legacy.join("care_reconciliation")).unwrap();fs::write(legacy.join("care_reconciliation/original-cancel.json"),br#"{"unknown":false,"count":0,"originalCancelProof":"retain"}"#).unwrap();
    for name in["daily_presets.json","unattended.lock"]{fs::hard_link(legacy.join(name),aliases.join(name)).unwrap();assert_eq!(hardlink_count(&legacy.join(name)),2);}
    let settings=crate::settings::Store::new(data.join("settings-v1.protected"));let before=settings.snapshot().unwrap();
    settings.import_folder(before.revision.as_deref(),&legacy).unwrap();
    (data,legacy,aliases)
}

#[test]
fn legacy_lists_reject_credential_fields_and_physical_path_aliases() {
    let bad = [
        vec![entry("legacy/whitelist.json", br#"{"names":[],"password":"fixture"}"#)],
        vec![entry("legacy/whitelist.json", br#"{"rids":[{"rid":7,"srv_id":"ns_300","token":"fixture"}]}"#)],
        vec![entry("legacy/all_roles.json", br#"{"known":{"roles":[{"rid":7,"password":"fixture"}]}}"#)],
        vec![entry("data/legacy/all_roles.json", br#"{"known":{"token":"fixture"}}"#)],
        vec![entry("data/LEGACY/whitelist.json", b"{}")],
        vec![entry("legacy/accounts_saved.json", b"{}")],
        vec![entry("legacy/result_history/ACCOUNTS_SAVED.JSON", b"{}")],
        vec![entry("data/user-backup/accounts_saved.json", b"{}")],
        vec![entry("legacy/whitelist.json", b"{}"), entry("data/legacy/whitelist.json", b"{}")],
    ];
    for entries in bad {
        assert!(files::decode(&files::encode(&entries, vec![]).unwrap()).is_err());
    }
}

#[test]
fn legacy_cycle_and_gem_files_reject_unsafe_data_and_path_aliases() {
    let rejected = [
        vec![entry("legacy/activity_cadence.json", br#"{"per_bid":{"123":{"Access_Token":"fixture"}}}"#)],
        vec![entry("legacy/reset_cycles.json", br#"{"weekly":[{"Password":"fixture"}]}"#)],
        vec![entry("legacy/gem_claims.json", br#"{"ns_300@1,2":{"ts":1,"opaque":{"secret":"fixture"}}}"#)],
        vec![entry("legacy/gem_claims.json", br#"{"ns_300@1,2":{"ts":1,"ts":2}}"#)],
        vec![entry("legacy/gem_claims.json", br#"{"ns_300@1,2":{"ts":"invalid"}}"#)],
        vec![entry("legacy/gem_claims.json", br#"{"ns_300@6,2":{"ts":1}}"#)],
        vec![entry("legacy/reset_cycles.json", b"[]")],
        vec![entry("legacy/ACTIVITY_CADENCE.JSON", b"{}")],
        vec![entry("data/LEGACY/reset_cycles.json", b"{}")],
        vec![entry("legacy/gem_claims.json", b"{}"), entry("data/legacy/gem_claims.json", b"{}")],
        vec![entry("legacy/gem_claims.json.publication-pending.json", b"{}")],
    ];
    for entries in rejected {
        assert!(files::decode(&files::encode(&entries, vec![]).unwrap()).is_err(), "{}", entries[0].path);
    }
}

#[test]
fn legacy_gem_publication_marker_refuses_capture_and_invalidates_previous_capture() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let legacy = root.path().join("legacy");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("gem_claims.json"), b"{}").unwrap();
    let captured = Captured::load_for_export(&data, Some(&legacy)).unwrap();
    let marker = legacy.join("gem_claims.json.publication-pending.json");
    fs::write(&marker, b"unresolved").unwrap();
    assert!(captured.recheck().is_err());
    assert!(Captured::load_for_export(&data, Some(&legacy)).is_err());
    assert_eq!(fs::read(marker).unwrap(), b"unresolved");
}

#[cfg(windows)]
#[test]
fn legacy_cycle_and_gem_settings_keep_exact_bytes_through_older_return_and_roundtrip() {
    let root = tempfile::tempdir().unwrap();
    let (source, legacy, _) = original_hardlinked_source(root.path());
    let export_package = |path: &Path| {
        let mut package = Vec::new();
        export(path, PASSWORD, |sealed| { package = sealed.to_vec(); Ok(()) }).unwrap();
        package
    };
    // The predecessor knew about lists, but not these three top-level inputs.
    fs::write(legacy.join("whitelist.json"), br#"{"names":["Fixture"]}"#).unwrap();
    let initial = export_package(&source);
    let cadence = br#"{"per_bid":{"123":{"period_days":7,"notes":"keep"}}}"#;
    let reset = br#"{"weekly":[{"system":"Fixture","module":"manual","cmds":[],"notes":"keep"}]}"#;
    let claims = br#"{"ns_471-480@2,3":{"account":"fixture","name":"Fixture","srv_group":"ns_471-480","ts":35000.5,"opaque":false},"4,1":{"ts":10000}}"#;
    let originals = [
        ("activity_cadence.json", cadence.as_slice()),
        ("reset_cycles.json", reset.as_slice()),
        ("gem_claims.json", claims.as_slice()),
    ];
    for (leaf, bytes) in originals { fs::write(legacy.join(leaf), bytes).unwrap(); }
    fs::write(legacy.join("gem_claims.lock"), b"not business data").unwrap();
    assert!(import_return(&source, &initial, PASSWORD).is_err());

    let older_device = root.path().join("older-device");
    import(&older_device, &initial, PASSWORD).unwrap();
    let returned = export_package(&older_device);
    import_return(&source, &returned, PASSWORD).unwrap();
    let restored = generation::folder(&source).unwrap();
    for (leaf, bytes) in originals {
        assert_eq!(fs::read(restored.join("legacy").join(leaf)).unwrap(), bytes);
    }

    let package = export_package(&source);
    let destination = root.path().join("new-device");
    import(&destination, &package, PASSWORD).unwrap();
    let active = generation::folder(&destination).unwrap();
    let settings = crate::settings::Store::new(active.join("settings-v1.protected"));
    let moved = settings.legacy_source().unwrap().unwrap();
    assert_eq!(moved, active.join("legacy").canonicalize().unwrap());
    for (leaf, bytes) in originals {
        assert_eq!(fs::read(moved.join(leaf)).unwrap(), bytes);
        assert_eq!(fs::read(legacy.join(leaf)).unwrap(), bytes);
    }
    assert!(!moved.join("gem_claims.lock").exists());
    let cadence = settings.activity_cadence_override().unwrap().unwrap();
    let classified = crate::cycle_groups::classify_cadence(&cadence, 35001, [(123, 999, 36000)]).unwrap();
    assert_eq!(classified, vec![(123, crate::cycle_groups::Cadence::Weekly)]);
    let reset = serde_json::from_slice(&fs::read(moved.join("reset_cycles.json")).unwrap()).unwrap();
    assert_eq!(crate::cycle_groups::reset_rows("reset_weekly", &reset).unwrap()[0]["status"], "catalog-reference");
    assert_eq!(crate::settings::gemrealm_legacy::auto_claims(&moved, "ns_472", 37000).unwrap(),
        std::collections::BTreeSet::from([(2, 3)]));
    assert!(crate::settings::gemrealm_legacy::auto_claims(&moved, "ns_414", 37000).unwrap().is_empty());

    // Model the old client's legacy walk without altering the exported data on either source.
    let roundtrip = export_package(&destination);
    let plain = envelope::open(PASSWORD, &roundtrip).unwrap();
    let (manifest, mut entries) = files::decode(&plain).unwrap();
    entries.retain(|entry| !entry.legacy_transfer_file().is_some_and(files::LegacyTransferFile::is_cycle_or_claims));
    let missing_fingerprint = files::fingerprint(&entries);
    let mut ancestors = manifest.ancestors;
    ancestors.push(missing_fingerprint);
    let plain = files::encode(&entries, ancestors).unwrap();
    let older_roundtrip = envelope::seal(PASSWORD, &plain).unwrap();
    import_return(&source, &older_roundtrip, PASSWORD).unwrap();
    let current = generation::folder(&source).unwrap().join("legacy");
    for (leaf, bytes) in originals {
        assert_eq!(fs::read(current.join(leaf)).unwrap(), bytes);
    }
}

#[cfg(windows)]
#[test]
fn legacy_lists_transfer_exact_rules_via_restored_source_and_keep_older_return_local_rules() {
    let root = tempfile::tempdir().unwrap();
    let (source, legacy, _aliases) = original_hardlinked_source(root.path());
    let export_package = |path: &Path| {
        let mut package = Vec::new();
        export(path, PASSWORD, |sealed| { package = sealed.to_vec(); Ok(()) }).unwrap();
        package
    };
    let whitelist = br#"{"enabled":true,"rids":[["7","ns_300"],{"rid":21,"srv_id":null},37],"names":["Friend"],"name_keywords":[],"auto_from_roles":true,"allow_robots":false}"#;
    let roles = br#"{"known":{"channel":"gjx","roles":[{"rid":7,"srv":"ns_300","name":"Own","lev":71},{"rid":"9","srv_id":"ns_301","name":"Second"}]}}"#;
    fs::write(legacy.join("accounts_saved.json"), b"excluded plaintext legacy account list").unwrap();
    let legacy_copy = legacy.join("care_reconciliation/ACCOUNTS_SAVED.JSON");
    fs::write(&legacy_copy, b"excluded nested legacy account list").unwrap();
    let native_copy = source.join("user-backup/accounts_saved.json");
    fs::create_dir(native_copy.parent().unwrap()).unwrap();
    fs::write(&native_copy, b"excluded nested native account copy").unwrap();

    // This first package represents the format emitted before lists were shipped.
    let initial = export_package(&source);
    fs::write(legacy.join("whitelist.json"), whitelist).unwrap();
    fs::write(legacy.join("all_roles.json"), roles).unwrap();
    assert!(import_return(&source, &initial, PASSWORD).is_err());
    let older_device = root.path().join("older-device");
    import(&older_device, &initial, PASSWORD).unwrap();
    let returned = export_package(&older_device);
    import_return(&source, &returned, PASSWORD).unwrap();
    let restored = generation::folder(&source).unwrap();
    assert_eq!(fs::read(restored.join("legacy/whitelist.json")).unwrap(), whitelist);
    assert_eq!(fs::read(restored.join("legacy/all_roles.json")).unwrap(), roles);

    let package = export_package(&source);
    let plain = envelope::open(PASSWORD, &package).unwrap();
    let (_, entries) = files::decode(&plain).unwrap();
    assert_eq!(entries.iter().filter(|entry| entry.is_legacy_list()).count(), 2);
    assert!(entries.iter().all(|entry| !entry.path.to_ascii_lowercase().ends_with("/accounts_saved.json")));
    let destination = root.path().join("new-device");
    import(&destination, &package, PASSWORD).unwrap();
    let active = generation::folder(&destination).unwrap();
    let settings = crate::settings::Store::new(active.join("settings-v1.protected"));
    let moved = settings.legacy_source().unwrap().unwrap();
    assert_eq!(moved, active.join("legacy").canonicalize().unwrap());
    assert_eq!(fs::read(moved.join("whitelist.json")).unwrap(), whitelist);
    assert_eq!(fs::read(moved.join("all_roles.json")).unwrap(), roles);
    assert!(!moved.join("accounts_saved.json").exists());
    assert!(!moved.join("care_reconciliation/ACCOUNTS_SAVED.JSON").exists());
    assert!(!active.join("user-backup/accounts_saved.json").exists());
    assert_eq!(fs::read(legacy_copy).unwrap(), b"excluded nested legacy account list");
    assert_eq!(fs::read(native_copy).unwrap(), b"excluded nested native account copy");
    let snapshot = settings.snapshot().unwrap();
    let rules = crate::settings::crossarena::Original::capture(
        &settings, snapshot.revision.as_deref(), Some(&moved),
    ).unwrap();
    let evidence = rules.evidence();
    assert_eq!(evidence["whitelistSha256"], crate::migration::hash(whitelist));
    assert_eq!(evidence["allRolesSha256"], crate::migration::hash(roles));
    assert_eq!(crate::accounts::Store::new(active.join("accounts-v1.json")).snapshot().unwrap().accounts.len(), 1);
}

#[cfg(windows)]
#[test]
fn legacy_hardlink_original_presets_and_lock_export_as_regular_bytes_with_pending_preserved(){
    let root=tempfile::tempdir().unwrap();let(data,legacy,aliases)=original_hardlinked_source(root.path());
    let preset=fs::read(legacy.join("daily_presets.json")).unwrap();let lock=fs::read(legacy.join("unattended.lock")).unwrap();let state=fs::read(legacy.join("unattended.json")).unwrap();
    let settings=fs::read(data.join("settings-v1.protected")).unwrap();let accounts=fs::read(data.join("accounts-v1.json")).unwrap();
    assert!(Captured::load(&data,Some(&legacy)).is_err(),"destination/import capture must retain its single-file policy");
    let mut package=Vec::new();let summary=export(&data,PASSWORD,|sealed|{package=sealed.to_vec();Ok(())}).unwrap();assert_eq!(summary.accounts,1);assert!(summary.original_device_must_remain_stopped);
    let plain=envelope::open(PASSWORD,&package).unwrap();let(_,entries)=files::decode(&plain).unwrap();
    for(name,expected)in[("daily_presets.json",&preset),("unattended.lock",&lock),("unattended.json",&state)]{
        let key=format!("legacy/{name}");let rows=entries.iter().filter(|entry|entry.path==key).collect::<Vec<_>>();assert_eq!(rows.len(),1);assert_eq!(rows[0].raw.as_slice(),expected.as_slice());
    }
    assert!(!entries.iter().any(|entry|entry.path.contains("outside-links")));
    let evidence=fs::read(legacy.join("care_reconciliation/original-cancel.json")).unwrap();assert_eq!(entries.iter().find(|entry|entry.path=="legacy/care_reconciliation/original-cancel.json").unwrap().raw.as_slice(),evidence.as_slice());
    let destination=root.path().join("destination");import(&destination,&package,PASSWORD).unwrap();let active=generation::folder(&destination).unwrap();let restored=active.join("legacy");
    assert_eq!(fs::read(restored.join("care_reconciliation/original-cancel.json")).unwrap(),evidence);
    let identity=crate::spending::identity("migration-fixture-1","gjx",7,"ns_300").unwrap();
    for _restart in 0..2{
        let store=crate::settings::Store::new(active.join("settings-v1.protected"));let original=store.legacy_source().unwrap().unwrap();assert_eq!(original,restored.canonicalize().unwrap());
        assert!(crate::legacy_admission::Guard::acquire(&original,&identity,"sign").is_err(),"historical pending survives reopening without a new-day exemption");
    }
    for(name,expected)in[("daily_presets.json",&preset),("unattended.lock",&lock),("unattended.json",&state)]{
        assert_eq!(fs::read(restored.join(name)).unwrap(),*expected);assert_eq!(hardlink_count(&restored.join(name)),1);assert_eq!(fs::read(legacy.join(name)).unwrap(),*expected);
    }
    for name in["daily_presets.json","unattended.lock"]{assert_eq!(hardlink_count(&legacy.join(name)),2);assert_eq!(fs::read(legacy.join(name)).unwrap(),fs::read(aliases.join(name)).unwrap());}
    assert_eq!(fs::read(data.join("settings-v1.protected")).unwrap(),settings);assert_eq!(fs::read(data.join("accounts-v1.json")).unwrap(),accounts);assert!(generation::source_hold(&data).unwrap());
    assert!(!active.join("free-rewards-v1.sqlite3").exists(),"pending is not replaced by a synthetic empty receipt database");
    let mut returned=Vec::new();export(&destination,PASSWORD,|sealed|{returned=sealed.to_vec();Ok(())}).unwrap();
    assert!(import(&data,&returned,PASSWORD).is_err(),"ordinary import does not relax hardlink custody");
    import_return(&data,&returned,PASSWORD).unwrap();
    let reopened=generation::folder(&data).unwrap();
    assert_eq!(fs::read(reopened.join("legacy/unattended.json")).unwrap(),state);
    assert_eq!(hardlink_count(&reopened.join("legacy/daily_presets.json")),1);
    assert!(generation::source_hold(&data).unwrap());
    assert_eq!(fs::read(aliases.join("daily_presets.json")).unwrap(),preset);
}

#[cfg(windows)]
#[test]
fn legacy_hardlink_export_never_relaxes_native_accounts_protected_or_free_journal_files(){
    for leaf in["accounts-v1.json","settings-v1.protected","free-rewards-v1.sqlite3"]{
        let root=tempfile::tempdir().unwrap();let data=full_source(root.path());let path=data.join(leaf);if leaf=="free-rewards-v1.sqlite3"{fs::write(&path,[]).unwrap();}
        let before=fs::read(&path).unwrap();let outside=root.path().join("outside-native-link");fs::hard_link(&path,&outside).unwrap();assert_eq!(hardlink_count(&path),2);
        assert!(Captured::load_for_export(&data,None).is_err(),"native file {leaf} cannot become a readonly legacy exemption");
        let called=std::cell::Cell::new(false);assert!(export(&data,PASSWORD,|_|{called.set(true);Ok(())}).is_err());assert!(!called.get());assert!(!generation::source_hold(&data).unwrap());
        assert_eq!(fs::read(&path).unwrap(),before);assert_eq!(fs::read(outside).unwrap(),before);assert_eq!(hardlink_count(&path),2);
    }
}

#[cfg(windows)]
#[test]
fn legacy_hardlink_external_alias_mutation_during_sink_refuses_without_repair_or_resume(){
    use std::io::Write;
    for leaf in["daily_presets.json","unattended.lock"]{
        let root=tempfile::tempdir().unwrap();let(data,legacy,aliases)=original_hardlinked_source(root.path());let settings=fs::read(data.join("settings-v1.protected")).unwrap();let state=fs::read(legacy.join("unattended.json")).unwrap();
        let fingerprint=Captured::load_for_export(&data,Some(&legacy)).unwrap().fingerprint();
        let before=fs::read(legacy.join(leaf)).unwrap();
        let changed=if leaf=="daily_presets.json"{br#"{"changed":{"disabled":false,"amount":0}}"#.as_slice()}else{b"foreign-lock-change".as_slice()};
        let mut published=Vec::new();let result=export(&data,PASSWORD,|sealed|{
            published.extend_from_slice(sealed);assert!(generation::source_hold(&data).unwrap());
            if leaf=="unattended.lock"{
                // Keep the real shared byte lock. Open without create/truncate:
                // WriteFile through the other name must be denied before bytes change.
                let mut writer=fs::OpenOptions::new().write(true).open(aliases.join(leaf)).unwrap();
                let error=writer.write_all(changed).unwrap_err();assert_eq!(error.raw_os_error(),Some(33));
                assert_eq!(fs::read(legacy.join(leaf)).unwrap(),before);
            }else{
                fs::write(aliases.join(leaf),changed).unwrap();assert_eq!(fs::read(legacy.join(leaf)).unwrap(),changed);
            }Ok(())
        });
        assert!(!published.is_empty(),"exercise the actual held source lock or post-publication recheck");
        assert!(generation::source_hold(&data).unwrap());
        assert!(generation::checkpoint_matches(&data,&fingerprint).unwrap());
        if leaf=="unattended.lock"{
            assert!(result.is_ok(),"denied foreign write leaves the captured original current: {result:?}");
            assert_eq!(fs::read(legacy.join(leaf)).unwrap(),before);assert_eq!(fs::read(aliases.join(leaf)).unwrap(),before);
        }else{
            assert!(result.is_err());assert_eq!(fs::read(legacy.join(leaf)).unwrap(),changed);assert_eq!(fs::read(aliases.join(leaf)).unwrap(),changed);
            let current=Captured::load_for_export(&data,Some(&legacy)).unwrap().fingerprint();
            assert!(!generation::checkpoint_matches(&data,&current).unwrap());
            let receiver=root.path().join("receiver");
            import(&receiver,&published,PASSWORD).unwrap();
            let mut returning=Vec::new();
            export(&receiver,PASSWORD,|sealed|{returning.extend_from_slice(sealed);Ok(())}).unwrap();
            assert!(import_return(&data,&returning,PASSWORD).is_err());
            assert!(generation::pointer_revision(&data).unwrap().is_none());
        }
        assert_eq!(hardlink_count(&legacy.join(leaf)),2);
        assert_eq!(fs::read(legacy.join("unattended.json")).unwrap(),state);assert_eq!(fs::read(data.join("settings-v1.protected")).unwrap(),settings);
    }
}

#[cfg(windows)]
#[test]
fn legacy_hardlink_link_count_change_after_readonly_capture_is_not_adopted(){
    let root=tempfile::tempdir().unwrap();let(data,legacy,aliases)=original_hardlinked_source(root.path());
    let original=fs::read(legacy.join("daily_presets.json")).unwrap();let captured=Captured::load_for_export(&data,Some(&legacy)).unwrap();captured.recheck().unwrap();
    fs::hard_link(legacy.join("daily_presets.json"),aliases.join("additional-link")).unwrap();assert_eq!(hardlink_count(&legacy.join("daily_presets.json")),3);
    assert!(captured.recheck().is_err());assert_eq!(fs::read(legacy.join("daily_presets.json")).unwrap(),original);assert_eq!(fs::read(aliases.join("additional-link")).unwrap(),original);assert_eq!(hardlink_count(&legacy.join("daily_presets.json")),3);
}

fn bundle_header_body(raw:&[u8])->(serde_json::Value,Vec<u8>){
    assert_eq!(&raw[..8],b"NVBNDL2\0");let size=u32::from_le_bytes(raw[8..12].try_into().unwrap())as usize;
    (serde_json::from_slice(&raw[12..12+size]).unwrap(),raw[12+size..].to_vec())
}
fn bundle_rebuild(header:&serde_json::Value,body:&[u8])->Vec<u8>{
    let json=serde_json::to_vec(header).unwrap();let mut raw=b"NVBNDL2\0".to_vec();raw.extend_from_slice(&(json.len()as u32).to_le_bytes());raw.extend_from_slice(&json);raw.extend_from_slice(body);raw
}
fn compressible_original_rows()->Vec<Entry>{
    (0..3).map(|index|{
        let raw=format!("{{\"state\":\"wire_entered\",\"oldDay\":20762,\"disabled\":false,\"amount\":0,\"opaque\":\"{}\",\"entry\":{index}}}","original-unknown-".repeat(2048));
        entry(&format!("legacy/result_history/original-{index}.json"),raw.as_bytes())
    }).collect()
}

#[test]
fn bundle_v2_separate_expanded_and_package_bounds_preserve_original_unknown_bytes(){
    let rows=compressible_original_rows();let total:usize=rows.iter().map(|row|row.raw.len()).sum();let package_limit=8*1024;let expanded_limit=128*1024;
    assert!(total>package_limit&&total<expanded_limit);
    let fingerprint=files::fingerprint(&rows);
    let encoded=files::encode_with_limits(&rows,vec![fingerprint.clone()],expanded_limit,package_limit).unwrap();assert!(encoded.len()<package_limit);
    let(header,body)=bundle_header_body(&encoded);assert_eq!(header["schema"],2);assert_eq!(header["rows"].as_array().unwrap().len(),3);
    assert!(header["rows"].as_array().unwrap().iter().all(|row|row["codec"]=="zlib"&&row["storedSize"].as_u64().unwrap()<row["size"].as_u64().unwrap()));
    assert_eq!(header["rows"].as_array().unwrap().iter().map(|row|row["storedSize"].as_u64().unwrap()as usize).sum::<usize>(),body.len());
    let(_,decoded)=files::decode_with_limits(&encoded,expanded_limit,package_limit).unwrap();assert_eq!(files::fingerprint(&decoded),fingerprint);
    for(original,restored)in rows.iter().zip(&decoded){assert_eq!(restored.path,original.path);assert_eq!(restored.raw.as_slice(),original.raw.as_slice());let value:serde_json::Value=serde_json::from_slice(&restored.raw).unwrap();assert_eq!(value["state"],"wire_entered");assert_eq!(value["oldDay"],20762);assert_eq!(value["disabled"],false);assert_eq!(value["amount"],0);}
    assert!(files::encode_with_limits(&rows,vec![],total-1,package_limit).is_err());assert!(files::decode_with_limits(&encoded,total-1,package_limit).is_err());
    assert!(files::encode_with_limits(&rows,vec![],expanded_limit,128).is_err());assert!(files::decode_with_limits(&encoded,expanded_limit,encoded.len()-1).is_err());
}

#[test]
fn bundle_v1_original_uncompressed_manifest_remains_exact_and_cannot_adopt_v2_fields(){
    let original=br#"{"state":"attempted","oldDay":20762,"future":{"disabled":false,"amount":0}}"#;
    let rows=vec![entry("legacy/idle_reward_receipts/original.json",original)];
    let header=json!({"schema":1,"id":uuid::Uuid::new_v4().to_string(),"platform":"windows","ancestors":[],"fingerprint":files::fingerprint(&rows),"rows":[{"path":rows[0].path,"kind":"raw","size":original.len(),"digest":hash(original)}]});
    let encoded=bundle_rebuild(&header,original);let(_,decoded)=files::decode(&encoded).unwrap();assert_eq!(decoded.len(),1);assert_eq!(decoded[0].raw.as_slice(),original);assert_eq!(files::fingerprint(&decoded),files::fingerprint(&rows));
    for field in["codec","storedSize"]{for explicit_null in[false,true]{let mut changed=header.clone();changed["rows"][0][field]=if explicit_null{serde_json::Value::Null}else if field=="codec"{json!("raw")}else{json!(original.len())};assert!(files::decode(&bundle_rebuild(&changed,original)).is_err(),"v1 must reject present v2 field {field}, null={explicit_null}");}}
}

#[test]
fn bundle_v2_noncompressible_entry_uses_raw_and_retains_binary_bytes(){
    let original=(0u16..=255).map(|n|n as u8).collect::<Vec<_>>();let rows=vec![entry("data/opaque-original.bin",&original)];
    let encoded=files::encode_with_limits(&rows,vec![],1024,4096).unwrap();let(header,body)=bundle_header_body(&encoded);
    assert_eq!(header["schema"],2);assert_eq!(header["rows"][0]["codec"],"raw");assert_eq!(header["rows"][0]["storedSize"],original.len());assert_eq!(body,original);
    let(_,decoded)=files::decode_with_limits(&encoded,1024,4096).unwrap();assert_eq!(decoded[0].raw.as_slice(),original);
    let mut size=header;size["rows"][0]["storedSize"]=json!(original.len()-1);assert!(files::decode_with_limits(&bundle_rebuild(&size,&body),1024,4096).is_err());
}

#[test]
fn bundle_v2_declared_raw_stored_total_ratio_and_codec_faults_are_refused(){
    let rows=compressible_original_rows();let encoded=files::encode_with_limits(&rows,vec![],128*1024,8*1024).unwrap();let(header,body)=bundle_header_body(&encoded);
    let size=header["rows"][0]["size"].as_u64().unwrap();let stored=header["rows"][0]["storedSize"].as_u64().unwrap();
    for fault in 0..10{let mut changed=header.clone();match fault{
        0=>changed["rows"][0]["size"]=json!(size-1),
        1=>changed["rows"][0]["size"]=json!(size+1),
        2=>changed["rows"][0]["size"]=json!(256u64*1024*1024+1),
        3=>changed["rows"][0]["storedSize"]=json!(stored-1),
        4=>changed["rows"][0]["storedSize"]=json!(stored+1),
        5=>changed["rows"][0]["codec"]=json!("gzip"),
        6=>{changed["rows"][0].as_object_mut().unwrap().remove("storedSize");},
        7=>{changed["rows"][0].as_object_mut().unwrap().remove("codec");},
        8=>{changed["rows"][0]["size"]=json!(4097);changed["rows"][0]["storedSize"]=json!(1);},
        _=>changed["rows"][0]["digest"]=json!("0".repeat(64)),
    }assert!(files::decode_with_limits(&bundle_rebuild(&changed,&body),128*1024,8*1024).is_err(),"fault {fault}");}
    // These are valid individually sized rows, but the declarations alone exceed
    // the entire raw budget and must fail the aggregate preflight.
    let mut aggregate=header;for row in aggregate["rows"].as_array_mut().unwrap(){row["size"]=json!(64*1024);}
    assert!(files::decode_with_limits(&bundle_rebuild(&aggregate,&body),128*1024,8*1024).is_err());
}

#[test]
fn bundle_v2_exact_zlib_stream_end_rejects_trailing_concatenated_truncated_and_corrupt_body(){
    let raw=format!("{{\"pending\":true,\"oldDay\":20762,\"opaque\":\"{}\"}}","retain-original-".repeat(2048));let rows=vec![entry("legacy/result_history/old.json",raw.as_bytes())];
    let encoded=files::encode_with_limits(&rows,vec![],128*1024,8*1024).unwrap();let(header,body)=bundle_header_body(&encoded);assert_eq!(header["rows"][0]["codec"],"zlib");
    for concat in[false,true]{let mut changed=header.clone();let mut extra=body.clone();if concat{extra.extend_from_slice(&body);}else{extra.extend_from_slice(b"unowned-trailing-bytes");}changed["rows"][0]["storedSize"]=json!(extra.len());assert!(files::decode_with_limits(&bundle_rebuild(&changed,&extra),128*1024,8*1024).is_err(),"concat={concat}");}
    let mut truncated_header=header.clone();truncated_header["rows"][0]["storedSize"]=json!(body.len()-1);assert!(files::decode_with_limits(&bundle_rebuild(&truncated_header,&body[..body.len()-1]),128*1024,8*1024).is_err());
    // Change the zlib checksum; arbitrary deflate padding bits may decode to
    // the same exact plaintext and are authenticated by the outer AEAD.
    let mut corrupt=body.clone();let checksum=corrupt.len()-1;corrupt[checksum]^=0x40;assert!(files::decode_with_limits(&bundle_rebuild(&header,&corrupt),128*1024,8*1024).is_err());
    let mut extra_frame=encoded.to_vec();extra_frame.push(0);assert!(files::decode_with_limits(&extra_frame,128*1024,8*1024).is_err());
}

#[test]
fn bundle_v2_compression_does_not_relax_path_duplicate_or_schema_validation(){
    let rows=compressible_original_rows();let encoded=files::encode_with_limits(&rows,vec![],128*1024,8*1024).unwrap();let(header,body)=bundle_header_body(&encoded);
    for path in["../outside","data/../outside","data/back\\slash","C:/drive","legacy/receipts/NUL.json"]{let mut changed=header.clone();changed["rows"][0]["path"]=json!(path);assert!(files::decode_with_limits(&bundle_rebuild(&changed,&body),128*1024,8*1024).is_err(),"{path}");}
    let mut duplicate=header.clone();duplicate["rows"][1]["path"]=duplicate["rows"][0]["path"].clone();assert!(files::decode_with_limits(&bundle_rebuild(&duplicate,&body),128*1024,8*1024).is_err());
    let mut unknown=header;unknown["schema"]=json!(3);assert!(files::decode_with_limits(&bundle_rebuild(&unknown,&body),128*1024,8*1024).is_err());
}

#[cfg(windows)]
#[test]
fn bundle_v2_full_password_transfer_keeps_compressed_original_receipts_and_old_pending(){
    let root=tempfile::tempdir().unwrap();let(data,legacy,_outside)=original_hardlinked_source(root.path());let state=fs::read(legacy.join("unattended.json")).unwrap();
    let history=legacy.join("result_history");fs::create_dir(&history).unwrap();let rows=compressible_original_rows();
    for(index,row)in rows.iter().enumerate(){fs::write(history.join(format!("original-{index}.json")),&row.raw).unwrap();}
    let mut package=Vec::new();export(&data,PASSWORD,|sealed|{package=sealed.to_vec();Ok(())}).unwrap();
    let plain=envelope::open(PASSWORD,&package).unwrap();let(header,_)=bundle_header_body(&plain);assert_eq!(header["schema"],2);assert!(header["rows"].as_array().unwrap().iter().filter(|row|row["path"].as_str().unwrap().starts_with("legacy/result_history/")).all(|row|row["codec"]=="zlib"));
    let destination=root.path().join("compressed-destination");import(&destination,&package,PASSWORD).unwrap();let active=generation::folder(&destination).unwrap();
    for(index,row)in rows.iter().enumerate(){assert_eq!(fs::read(active.join(format!("legacy/result_history/original-{index}.json"))).unwrap(),row.raw.as_slice());assert_eq!(fs::read(history.join(format!("original-{index}.json"))).unwrap(),row.raw.as_slice());}
    let identity=crate::spending::identity("migration-fixture-1","gjx",7,"ns_300").unwrap();assert!(crate::legacy_admission::Guard::acquire(&active.join("legacy"),&identity,"sign").is_err());assert_eq!(fs::read(active.join("legacy/unattended.json")).unwrap(),state);assert_eq!(fs::read(legacy.join("unattended.json")).unwrap(),state);
}

#[cfg(windows)]
#[test]
fn legacy_ledger_auxiliary_statistics_and_audits_transfer_exactly_without_clearing_pending(){
    let root=tempfile::tempdir().unwrap();let(data,legacy,_)=original_hardlinked_source(root.path());
    let path=legacy.join("diamond_spending.sqlite3");let db=rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE entries (id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,category TEXT NOT NULL,reserved INTEGER NOT NULL,spent INTEGER,income INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE TABLE dispatch_rewards(identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key));
        CREATE TABLE resolution_audit(entry_id TEXT PRIMARY KEY,identity TEXT NOT NULL,original_state TEXT NOT NULL,resolution TEXT NOT NULL,reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);
        CREATE TABLE blocked_send_reconciliation(entry_id TEXT PRIMARY KEY,audit_file TEXT NOT NULL,reason TEXT NOT NULL);
        CREATE TABLE local_guard_reconciliations(entry_id TEXT PRIMARY KEY,original TEXT NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);
        CREATE TABLE operation_settlement_audit(entry_id TEXT PRIMARY KEY,original TEXT NOT NULL,evidence TEXT NOT NULL);").unwrap();
    let identity=crate::spending::identity("migration-fixture-1","gjx",7,"ns_300").unwrap();let id="a".repeat(32);let pending="b".repeat(32);
    for (key,state,spent) in [(&id,"accounted",Some(20)),(&pending,"pending",None)]{
        db.execute("INSERT INTO entries VALUES (?,?,20774,'dispatch',20,?,0,?,1790000000,1790000000)",rusqlite::params![key,&identity,spent,state]).unwrap();
    }
    db.execute("INSERT INTO entries VALUES (?,?,20774,'dispatch',20,0,0,'cancelled',1790000000,1790000000)",rusqlite::params!["d".repeat(32),&identity]).unwrap();
    db.execute("INSERT INTO dispatch_rewards VALUES (?, ?,20774,NULL,'pending')",rusqlite::params![&identity,"c".repeat(64)]).unwrap();
    db.execute("INSERT INTO resolution_audit VALUES (?,?,'pending','accounted',20,'retained original evidence',1790000000)",rusqlite::params![&id,&identity]).unwrap();
    db.execute("INSERT INTO blocked_send_reconciliation VALUES (?,'old/audit.json','retained prior cancellation')",[&id]).unwrap();
    db.execute("INSERT INTO local_guard_reconciliations VALUES (?,'[\"pending\",20]','original guard evidence',1790000000)",[&id]).unwrap();
    db.execute("INSERT INTO operation_settlement_audit VALUES (?,'[\"pending\",20]','original operation evidence')",[&id]).unwrap();drop(db);
    let before=fs::read(&path).unwrap();let mut package=Vec::new();export(&data,PASSWORD,|bytes|{package=bytes.to_vec();Ok(())}).unwrap();
    let destination=root.path().join("legacy-ledger-target");import(&destination,&package,PASSWORD).unwrap();let active=generation::folder(&destination).unwrap();
    let restored=active.join("legacy/diamond_spending.sqlite3");assert_eq!(fs::read(&restored).unwrap(),before);assert_eq!(fs::read(&path).unwrap(),before);
    let db=rusqlite::Connection::open_with_flags(&restored,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let state:String=db.query_row("SELECT state FROM entries WHERE id=?",[&pending],|row|row.get(0)).unwrap();assert_eq!(state,"pending");
    let cancelled:(String,Option<i64>)=db.query_row("SELECT state,spent FROM entries WHERE id=?",["d".repeat(32)],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();assert_eq!(cancelled,("cancelled".into(),Some(0)));
    assert!(!crate::migration_lineage::active());assert!(crate::legacy_admission::Guard::acquire(&active.join("legacy"),&identity,"sign").is_err());
    // A known table name cannot carry an unexpected schema or injected writer.
    drop(db);let db=rusqlite::Connection::open(&restored).unwrap();db.execute("UPDATE entries SET spent=0 WHERE id=?",[&pending]).unwrap();drop(db);
    assert!(crate::migration_lineage::verify_databases(&active,Some(&active.join("legacy"))).is_err(),"pending with an invented spent amount remains invalid");
    let db=rusqlite::Connection::open(restored).unwrap();db.execute("UPDATE entries SET spent=NULL WHERE id=?",[pending]).unwrap();db.execute_batch("ALTER TABLE blocked_send_reconciliation ADD COLUMN injected TEXT").unwrap();drop(db);
    assert!(crate::migration_lineage::verify_databases(&active,Some(&active.join("legacy"))).is_err());
}
