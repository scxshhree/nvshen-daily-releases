//! Definitions only: UNCOMPILED/UNRUN. Real protected Store/FileID/OS locks.
use super::*;
use crate::accounts::{Binding,NewAccount};
use serde_json::{json,Value};
use std::{fs,path::PathBuf};

struct Fixture {
    root:tempfile::TempDir, source:PathBuf, store:Store, accounts:crate::accounts::Store,
    selected:BatchSelection, execution:ExecutionAdmission, original_settings:Vec<u8>, original_config:Vec<u8>,
}
impl Fixture {
    fn new(present:bool)->Self {
        Self::with_caretaker(present,None)
    }
    fn with_caretaker(present:bool,caretaker:Option<Value>)->Self {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("source");fs::create_dir(&source).unwrap();
        let config=serde_json::to_vec(&json!({"arena":{"times":1,"daily_only":false,"target_fights":1,"max_fights":1,"max_buy":0,"dry_run":false},
            "sweep":{"times":1,"use_max":true,"allow_tickets":true,"dry_run":false},
            "stonedun":{"max_sweep":0,"sweep":false,"clear_free":false,"star_full":false,"do_challenge":false,"types":[],"hidden_empty":[],"hidden_zero":0,"hidden_false":false}})).unwrap();
        fs::write(source.join("task_params.json"),&config).unwrap();if present {fs::write(source.join("unattended.lock"),b"original nonempty source lock").unwrap();}
        if let Some(caretaker)=caretaker{fs::write(source.join("unattended.json"),serde_json::to_vec(&caretaker).unwrap()).unwrap();}
        let store=Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();
        let accounts=crate::accounts::Store::new(root.path().join("accounts.json"));
        let mut row=NewAccount::temporary("source-lifecycle".into(),"source-lifecycle-private-password".into(),crate::login::Channel::Gjx);
        row.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Lifecycle".into()});let saved_accounts=accounts.add(None,row).unwrap();
        let selected=accounts.select_batch(saved_accounts.revision.as_deref(),&[saved_accounts.accounts[0].id.clone()]).unwrap();
        let execution=ExecutionAdmission::load(&store,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
        Self {original_settings:fs::read(root.path().join("settings.protected")).unwrap(),root,source,store,accounts,selected,execution,original_config:config}
    }
    fn prepare(&self,cancel:CancellationToken)->Result<ExecutionAdmission,String> {
        self.execution.prepare_batch_source(&self.selected,&["arena".into()],cancel)
    }
    fn paths(&self)->(PathBuf,PathBuf) {crate::settings::stonedun::source_initialization_paths(&self.store,self.execution.settings_revision()).unwrap()}
    fn preserved(&self) {assert_eq!(fs::read(self.root.path().join("settings.protected")).unwrap(),self.original_settings);assert_eq!(fs::read(self.source.join("task_params.json")).unwrap(),self.original_config);}
    fn target(&self)->PathBuf {let path=self.root.path().join("new-source");fs::create_dir(&path).unwrap();fs::write(path.join("task_params.json"),b"{}").unwrap();path}
}
struct Reset;
impl Drop for Reset {fn drop(&mut self){crate::settings::stonedun::source_initialization_stage(None);}}
fn hook(callback:impl FnMut(&str)->Result<(),String>+'static)->Reset {crate::settings::stonedun::source_initialization_stage(Some(Box::new(callback)));Reset}

#[test]
fn source_lifecycle_original_present_nonempty_leaf_is_never_replaced_or_receipted() {
    let f=Fixture::new(true);let before=fs::read(f.source.join("unattended.lock")).unwrap();
    let prepared=f.prepare(CancellationToken::new()).unwrap();prepared.recheck_settings().unwrap();
    let(completed,pending)=f.paths();assert!(!completed.exists()&&!pending.exists());assert_eq!(fs::read(f.source.join("unattended.lock")).unwrap(),before);f.preserved();
}

fn nonclear_original_caretaker()->(Value,String,String){
    let selected=crate::spending::identity("source-lifecycle","gjx",7,"ns_300").unwrap();
    let pending=crate::spending::identity("other-original-role","gjx",8,"ns_300").unwrap();
    (json!({"schema":1,"enabled":false,"roles":{
        (selected.clone()):{"daily_state":"done","goldtouch_state":"done","daily_blocked":{"hangji":"original unknown idle result"},"future":{"off":false,"zero":0}},
        (pending.clone()):{"daily_state":"reserved","daily_day":"2020-01-01","history":[{"state":"wire_entered","unknown":false}]}
    }}),selected,pending)
}
fn assert_nonclear_proof(f:&Fixture){
    let raw=fs::read(f.root.path().join("settings.protected")).unwrap();
    let plain=crate::credentials::unprotect(std::str::from_utf8(&raw).unwrap()).unwrap();
    let saved:Value=serde_json::from_slice(&plain).unwrap();
    assert_eq!(saved["stonedunImport"]["caretaker"]["clearAtImport"],false);
}
#[test]
fn source_present_original_nonclear_caretaker_reuses_same_lock_and_keeps_task_and_other_role_pending(){
    let(caretaker,selected,pending)=nonclear_original_caretaker();
    let f=Fixture::with_caretaker(true,Some(caretaker));
    assert_nonclear_proof(&f);
    let state=fs::read(f.source.join("unattended.json")).unwrap();
    let lock=fs::read(f.source.join("unattended.lock")).unwrap();
    let(completed,intent)=f.paths();
    let prepared=f.execution.prepare_batch_source(&f.selected,
        &["resources","sign","dailygift","online","goldtouch"].map(str::to_owned),CancellationToken::new()).unwrap();
    assert!(prepared.source_initialization.is_some());prepared.recheck_settings().unwrap();
    for task in ["sign","dailygift","online","goldtouch"]{
        let guard=crate::legacy_admission::Guard::acquire(&f.source,&selected,task).unwrap();
        guard.check_task(&selected,task).unwrap();
        assert!(crate::legacy_admission::Guard::acquire(&f.source,&pending,task).is_err(),"{task}: original other-role reservation survived");
    }
    assert!(crate::legacy_admission::Guard::acquire(&f.source,&selected,"hangji").is_err());
    assert!(!completed.exists()&&!intent.exists());
    assert_eq!(fs::read(f.source.join("unattended.json")).unwrap(),state);
    assert_eq!(fs::read(f.source.join("unattended.lock")).unwrap(),lock);
    assert!(!f.source.join("diamond_spending.sqlite3").exists());
    assert!(!f.root.path().join("free-rewards-v1.sqlite3").exists());
    f.preserved();drop(prepared);
    // Reopening on a later process/day cannot turn the old pending row clear.
    let reopened=ExecutionAdmission::load(&f.store,f.execution.settings_revision(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
    reopened.prepare_batch_source(&f.selected,&["sign".into()],CancellationToken::new()).unwrap().recheck_settings().unwrap();
    assert!(crate::legacy_admission::Guard::acquire(&f.source,&pending,"sign").is_err());
    assert!(f.store.import_folder(f.execution.settings_revision(),&f.target()).is_err());
    assert_nonclear_proof(&f);assert_eq!(fs::read(f.source.join("unattended.json")).unwrap(),state);f.preserved();
}
#[test]
fn source_absent_nonclear_caretaker_still_cannot_create_a_lock_or_initialization_certificate(){
    let(caretaker,_,pending)=nonclear_original_caretaker();
    let f=Fixture::with_caretaker(false,Some(caretaker));
    assert_nonclear_proof(&f);
    let state=fs::read(f.source.join("unattended.json")).unwrap();let(completed,intent)=f.paths();
    assert!(f.execution.prepare_batch_source(&f.selected,&["sign".into()],CancellationToken::new()).is_err());
    assert!(!f.source.join("unattended.lock").exists()&&!completed.exists()&&!intent.exists());
    // Inspect the original immutable projection through the read-only path;
    // never call the mutating Guard on an Absent source just for an assertion.
    assert!(crate::legacy_admission::PreflightGuard::capture(&f.source,&pending,"sign").is_err());
    assert_eq!(fs::read(f.source.join("unattended.json")).unwrap(),state);f.preserved();
}
#[test]
fn source_present_nonclear_caretaker_still_rejects_physical_drift_and_active_original_writer(){
    for fault in ["state","lock","config","writer"]{
        let(caretaker,_,_)=nonclear_original_caretaker();
        let f=Fixture::with_caretaker(true,Some(caretaker));let(completed,intent)=f.paths();
        let state=f.source.join("unattended.json");let original=fs::read(&state).unwrap();
        if fault!="writer"{
            let path=match fault{"state"=>state.clone(),"lock"=>f.source.join("unattended.lock"),_=>f.source.join("task_params.json")};
            let bytes=fs::read(&path).unwrap();
            fs::rename(&path,f.root.path().join(format!("retained-{fault}"))).unwrap();fs::write(&path,&bytes).unwrap();
            assert!(f.execution.prepare_batch_source(&f.selected,&["sign".into()],CancellationToken::new()).is_err());
        }else{
            let locked=fs::OpenOptions::new().read(true).write(true).open(f.source.join("unattended.lock")).unwrap();
            fs2::FileExt::try_lock_exclusive(&locked).unwrap();
            assert!(f.execution.prepare_batch_source(&f.selected,&["sign".into()],CancellationToken::new()).is_err());
            drop(locked);
        }
        assert!(!completed.exists()&&!intent.exists());
        assert_eq!(fs::read(state).unwrap(),original);f.preserved();
    }
}

#[test]
fn source_lifecycle_absent_real_create_new_preserves_settings_and_accepts_controlled_switch_after_drop() {
    let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();
    assert!(Arc::ptr_eq(&prepared.origin,&f.execution.origin));assert_eq!(prepared.revision,f.execution.revision);prepared.recheck_settings().unwrap();
    let(completed,pending)=f.paths();assert!(completed.is_file()&&!pending.exists());assert_eq!(fs::read(f.source.join("unattended.lock")).unwrap(),b"");f.preserved();
    // Original strict comparison remains authoritative for unowned calls.
    assert!(f.store.source_initialization_strict_previous_for_test(f.execution.settings_revision()).is_err());
    let target=f.target();assert!(f.store.import_folder(f.execution.settings_revision(),&target).is_err());drop(prepared);
    let switched=f.store.import_folder(f.execution.settings_revision(),&target).unwrap();assert_ne!(switched.revision,f.execution.revision);assert!(completed.exists());
    assert_eq!(fs::read(f.source.join("task_params.json")).unwrap(),f.original_config);
}

#[test]
fn source_lifecycle_readonly_zero_and_dry_saved_options_create_no_source_or_metadata() {
    let f=Fixture::new(false);let(completed,pending)=f.paths();
    for key in ["resources","stonedun"] {
        let prepared=f.execution.prepare_batch_source(&f.selected,&[key.into()],CancellationToken::new()).unwrap();
        assert!(prepared.source_initialization.is_none());assert!(!f.source.join("unattended.lock").exists());assert!(!completed.exists()&&!pending.exists());
    }
    let saved=f.store.snapshot().unwrap();let saved=f.store.save_task(saved.revision.as_deref(),"arena",json!({"dry_run":true})).unwrap();
    let execution=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
    execution.prepare_batch_source(&f.selected,&["arena".into()],CancellationToken::new()).unwrap();assert!(!f.source.join("unattended.lock").exists());assert!(!completed.exists()&&!pending.exists());
    let saved=f.store.save_task(saved.revision.as_deref(),"goldtouch",json!({"do_base":true,"dry_run":true})).unwrap();
    let receipt=f.root.path().join("free-rewards-v1.sqlite3");
    let execution=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&receipt).unwrap();
    execution.prepare_selected_reward_journals(&["resources".into(),"goldtouch".into()]).unwrap();
    assert!(!receipt.exists()&&!f.source.join("diamond_spending.sqlite3").exists());
}

#[test]
fn source_lifecycle_late_foreign_empty_lock_and_equal_byte_replacement_are_not_adopted() {
    let f=Fixture::new(false);fs::write(f.source.join("unattended.lock"),b"").unwrap();
    assert!(f.prepare(CancellationToken::new()).is_err());let(completed,pending)=f.paths();assert!(!completed.exists()&&!pending.exists());f.preserved();
    let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();let lock=f.source.join("unattended.lock");let retained=f.root.path().join("retained-created-lock");
    fs::rename(&lock,&retained).unwrap();fs::write(&lock,b"").unwrap();
    assert!(prepared.recheck_settings().is_err());drop(prepared);assert!(f.store.import_folder(f.execution.settings_revision(),&f.target()).is_err());assert_eq!(fs::read(retained).unwrap(),b"");
}

#[test]
fn source_lifecycle_created_leaf_mtime_or_bytes_change_blocks_current_and_switch() {
    for bytes in [false,true] {
        let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();let lock=f.source.join("unattended.lock");
        if bytes {fs::write(&lock,b"changed").unwrap();}else{let file=fs::OpenOptions::new().write(true).open(&lock).unwrap();let time=file.metadata().unwrap().modified().unwrap();file.set_times(fs::FileTimes::new().set_modified(time+std::time::Duration::from_secs(2))).unwrap();}
        assert!(prepared.recheck_settings().is_err());drop(prepared);assert!(f.store.import_folder(f.execution.settings_revision(),&f.target()).is_err());
    }
}

#[test]
fn source_lifecycle_cancel_before_create_creates_no_lock_but_retains_intent_if_already_published() {
    for stage in ["before-intent","before-create"] {
        let f=Fixture::new(false);let cancel=CancellationToken::new();let token=cancel.clone();let _hook=hook(move|name|{if name==stage{token.cancel();}Ok(())});
        assert!(f.prepare(cancel).is_err());let(completed,pending)=f.paths();assert!(!completed.exists());assert_eq!(pending.exists(),stage=="before-create");assert!(!f.source.join("unattended.lock").exists());f.preserved();
    }
}

#[test]
fn source_lifecycle_cancel_after_create_record_or_before_dispose_retains_same_unknown_evidence() {
    for stage in ["after-create","before-record","after-record","before-dispose"] {
        let f=Fixture::new(false);let cancel=CancellationToken::new();let token=cancel.clone();let _hook=hook(move|name|{if name==stage{token.cancel();}Ok(())});
        assert!(f.prepare(cancel).is_err());let(completed,pending)=f.paths();assert!(pending.exists());assert!(f.source.join("unattended.lock").exists());assert_eq!(completed.exists(),matches!(stage,"after-record"|"before-dispose"));
        let bytes=fs::read(&pending).unwrap();drop(_hook);assert!(f.prepare(CancellationToken::new()).is_err());assert_eq!(fs::read(pending).unwrap(),bytes);f.preserved();
    }
}

#[test]
fn source_lifecycle_each_local_api_or_metadata_failure_stays_pending_without_automatic_recovery() {
    for stage in ["before-create","after-create","before-record","after-record","before-dispose"] {
        let f=Fixture::new(false);let _hook=hook(move|name|if name==stage{Err("injected actual boundary failure".into())}else{Ok(())});
        assert!(f.prepare(CancellationToken::new()).is_err());let(completed,pending)=f.paths();let old_pending=fs::read(&pending).unwrap();let old_completed=fs::read(&completed).ok();drop(_hook);
        let reopened=Store::new(f.root.path().join("settings.protected"));assert!(reopened.import_folder(f.execution.settings_revision(),&f.target()).is_err());assert!(reopened.guildboss_replacement_guard().is_err());
        assert_eq!(fs::read(pending).unwrap(),old_pending);assert_eq!(fs::read(completed).ok(),old_completed);f.preserved();
    }
}

#[test]
fn source_lifecycle_create_new_race_never_overwrites_or_adopts_the_late_foreign_leaf() {
    let f=Fixture::new(false);let lock=f.source.join("unattended.lock");let foreign=lock.clone();let _hook=hook(move|name|{if name=="before-create"{fs::write(&foreign,b"foreign-owner").unwrap();}Ok(())});
    assert!(f.prepare(CancellationToken::new()).is_err());assert_eq!(fs::read(lock).unwrap(),b"foreign-owner");let(completed,pending)=f.paths();assert!(!completed.exists()&&pending.exists());f.preserved();
}

#[test]
fn source_lifecycle_metadata_json_without_a_native_creation_owner_is_rejected() {
    for kind in ["pending","plain-json-completed","protected-malformed"] {
        let f=Fixture::new(false);let(completed,pending)=f.paths();
        let path=if kind=="pending"{pending}else{completed};
        let raw=if kind=="protected-malformed"{crate::credentials::protect(b"{\"schema\":1,\"createdLock\":{}}").unwrap().into_bytes()}else{b"{\"schema\":1,\"phase\":\"complete\",\"enabled\":true}".to_vec()};
        fs::write(&path,&raw).unwrap();assert!(f.prepare(CancellationToken::new()).is_err());assert_eq!(fs::read(path).unwrap(),raw);assert!(!f.source.join("unattended.lock").exists());f.preserved();
    }
}

#[test]
fn source_lifecycle_existing_shared_execution_blocks_user_setting_mutation_and_other_initializer() {
    let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();
    assert!(f.store.save_task(f.execution.settings_revision(),"sweep",json!({"times":0})).is_err());
    let same=f.prepare(CancellationToken::new()).unwrap();assert!(Arc::ptr_eq(&same.origin,&prepared.origin));same.recheck_settings().unwrap();
    drop(same);drop(prepared);let saved=f.store.save_task(f.execution.settings_revision(),"sweep",json!({"times":0})).unwrap();
    assert_eq!(saved.params["sweep"]["times"],0);
    let execution=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let prepared=execution.prepare_batch_source(&f.selected,&["arena".into()],CancellationToken::new()).unwrap();prepared.recheck_settings().unwrap();
    assert_eq!(fs::read(f.source.join("task_params.json")).unwrap(),f.original_config);
}

#[test]
fn source_lifecycle_update_guard_observes_absence_without_initializing_the_source_leaf() {
    let f=Fixture::new(false);let(completed,pending)=f.paths();
    let guard=f.store.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();assert!(!f.source.join("unattended.lock").exists());assert!(!completed.exists()&&!pending.exists());
    fs::write(f.source.join("unattended.lock"),b"late").unwrap();assert!(guard.recheck().is_err());f.preserved();
}

#[test]
fn source_lifecycle_changed_source_config_or_account_blocks_before_source_creation() {
    for account in [false,true] {
        let f=Fixture::new(false);
        if account {let saved=f.accounts.snapshot().unwrap();f.accounts.remove(saved.revision.as_deref(),&saved.accounts[0].id).unwrap();}
        else {let path=f.source.join("task_params.json");let raw=fs::read(&path).unwrap();fs::rename(&path,f.root.path().join("old-config")).unwrap();fs::write(path,raw).unwrap();}
        assert!(f.prepare(CancellationToken::new()).is_err());assert!(!f.source.join("unattended.lock").exists());let(completed,pending)=f.paths();assert!(!completed.exists()&&!pending.exists());
    }
}

#[test]
fn source_lifecycle_incomplete_or_duplicate_saved_selection_has_no_initialization_authority() {
    let f=Fixture::new(false);let guard=f.selected.guard_for(&f.selected[0].0.id).unwrap().unwrap();let role=Role {rid:7,server_id:"ns_300".into(),name:"Lifecycle".into(),level:0};
    let row=(guard,"source-lifecycle".to_owned(),"gjx".to_owned(),role);
    assert!(f.execution.prepare_source_roles(&["arena".into()],vec![row.clone(),row],CancellationToken::new(),false).is_err());
    assert!(f.execution.prepare_source_roles(&["arena".into()],vec![],CancellationToken::new(),false).is_err());assert!(!f.source.join("unattended.lock").exists());
}

#[test]
fn source_lifecycle_completed_metadata_own_id_and_mtime_cannot_be_replaced_on_reopen() {
    for replace in [false,true] {
        let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();drop(prepared);let(completed,_)=f.paths();let bytes=fs::read(&completed).unwrap();
        if replace {fs::rename(&completed,f.root.path().join("retained-metadata")).unwrap();fs::write(&completed,&bytes).unwrap();}
        else {let file=fs::OpenOptions::new().write(true).open(&completed).unwrap();let time=file.metadata().unwrap().modified().unwrap();file.set_times(fs::FileTimes::new().set_modified(time+std::time::Duration::from_secs(2))).unwrap();}
        assert!(ExecutionAdmission::load(&f.store,f.execution.settings_revision(),&f.root.path().join("free-rewards-v1.sqlite3")).is_err());assert!(f.store.guildboss_replacement_guard().is_err());assert_eq!(fs::read(completed).unwrap(),bytes);f.preserved();
    }
}

#[test]
fn source_lifecycle_real_completed_create_collision_keeps_foreign_path_and_original_pending() {
    let f=Fixture::new(false);let(completed,pending)=f.paths();let foreign=completed.clone();
    let _hook=hook(move|name|{if name=="before-record"{fs::create_dir(&foreign).unwrap();}Ok(())});
    assert!(f.prepare(CancellationToken::new()).is_err());assert!(completed.is_dir());assert!(pending.is_file());assert!(f.source.join("unattended.lock").exists());f.preserved();
}

#[test]
fn source_lifecycle_real_owned_marker_disposition_failure_keeps_commit_and_blocks_reopen() {
    let f=Fixture::new(false);let(completed,pending)=f.paths();let marker=pending.clone();
    let _hook=hook(move|name|{if name=="before-dispose"{let mut permissions=fs::metadata(&marker).unwrap().permissions();permissions.set_readonly(true);fs::set_permissions(&marker,permissions).unwrap();}Ok(())});
    assert!(f.prepare(CancellationToken::new()).is_err());assert!(completed.is_file()&&pending.is_file());drop(_hook);
    assert!(ExecutionAdmission::load(&f.store,f.execution.settings_revision(),&f.root.path().join("free-rewards-v1.sqlite3")).is_err());assert!(f.store.import_folder(f.execution.settings_revision(),&f.target()).is_err());
    let mut permissions=fs::metadata(&pending).unwrap().permissions();permissions.set_readonly(false);fs::set_permissions(&pending,permissions).unwrap();
    assert!(pending.exists());f.preserved();
}

#[test]
fn source_lifecycle_unsafe_source_or_created_leaf_reparse_never_changes_unrelated_target() {
    fn junction(path:&std::path::Path,target:&std::path::Path) {
        let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"]).arg(path).arg(target).output().unwrap();
        assert!(output.status.success(),"temporary junction definition could not be constructed");
    }
    for before in [false,true] {
        let f=Fixture::new(false);let target=f.root.path().join("unrelated");fs::create_dir(&target).unwrap();fs::write(target.join("sentinel"),b"unrelated remains").unwrap();
        if before {
            let source=f.source.clone();let old=f.root.path().join("retained-source");let linked=target.clone();let _hook=hook(move|name|{if name=="before-create"{let held_config=old.with_extension("held-config");fs::rename(source.join("task_params.json"),&held_config).unwrap();fs::rename(&source,&old).unwrap();fs::rename(&held_config,old.join("task_params.json")).unwrap();junction(&source,&linked);}Ok(())});
            assert!(f.prepare(CancellationToken::new()).is_err());drop(_hook);assert!(!target.join("unattended.lock").exists());fs::remove_dir(&f.source).unwrap();
        } else {
            let prepared=f.prepare(CancellationToken::new()).unwrap();let leaf=f.source.join("unattended.lock");fs::rename(&leaf,f.root.path().join("retained-lock")).unwrap();junction(&leaf,&target);
            assert!(prepared.recheck_settings().is_err());drop(prepared);assert!(f.store.import_folder(f.execution.settings_revision(),&f.target()).is_err());fs::remove_dir(leaf).unwrap();
        }
        assert_eq!(fs::read(target.join("sentinel")).unwrap(),b"unrelated remains");
    }
}

#[test]
fn source_lifecycle_protected_owner_equal_bytes_new_id_or_changed_mtime_never_adopts_created_provenance() {
    for replace in [false,true] {
        let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();drop(prepared);let path=f.root.path().join("settings.protected");let raw=fs::read(&path).unwrap();
        if replace {fs::rename(&path,f.root.path().join("retained-protected")).unwrap();fs::write(&path,&raw).unwrap();}
        else {let file=fs::OpenOptions::new().write(true).open(&path).unwrap();let modified=file.metadata().unwrap().modified().unwrap();file.set_times(fs::FileTimes::new().set_modified(modified+std::time::Duration::from_secs(2))).unwrap();}
        assert!(ExecutionAdmission::load(&f.store,f.execution.settings_revision(),&f.root.path().join("free-rewards-v1.sqlite3")).is_err());assert!(f.store.guildboss_replacement_guard().is_err());assert_eq!(fs::read(path).unwrap(),raw);
    }
}

#[test]
fn source_lifecycle_actual_user_save_carries_only_same_source_proof_and_keeps_all_original_hidden_fields() {
    let f=Fixture::new(false);let before=f.store.snapshot().unwrap();let prepared=f.prepare(CancellationToken::new()).unwrap();drop(prepared);
    let saved=f.store.save_task(before.revision.as_deref(),"sweep",json!({"times":0,"dry_run":false})).unwrap();assert_ne!(saved.revision,before.revision);
    assert_eq!(saved.care,before.care);assert_eq!(saved.selected,before.selected);assert_eq!(saved.params["sweep"]["times"],0);
    let raw=fs::read(f.root.path().join("settings.protected")).unwrap();let text=std::str::from_utf8(&raw).unwrap();let document:Value=serde_json::from_slice(&crate::credentials::unprotect(text).unwrap()).unwrap();
    assert_eq!(document["archive"]["task_params.json"]["stonedun"]["hidden_empty"],json!([]));assert_eq!(document["archive"]["task_params.json"]["stonedun"]["hidden_zero"],0);assert_eq!(document["archive"]["task_params.json"]["stonedun"]["hidden_false"],false);
    let loaded=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();let prepared=loaded.prepare_batch_source(&f.selected,&["arena".into()],CancellationToken::new()).unwrap();prepared.recheck_settings().unwrap();drop(prepared);
    assert!(f.store.import_folder(saved.revision.as_deref(),&f.target()).is_ok());assert_eq!(fs::read(f.source.join("task_params.json")).unwrap(),f.original_config);
}

#[test]
fn source_lifecycle_settings_metadata_failure_before_or_after_real_publication_retains_exact_pending() {
    for boundary in ["settings-after-record","settings-after-publication"] {
        let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();drop(prepared);let(_,pending)=f.paths();
        let _hook=hook(move|stage|if stage==boundary{Err("injected settings companion failure".into())}else{Ok(())});
        assert!(f.store.save_task(f.execution.settings_revision(),"sweep",json!({"times":0})).is_err());drop(_hook);assert!(pending.exists());let marker=fs::read(&pending).unwrap();
        let current=f.store.snapshot().unwrap();assert_eq!(current.params["sweep"]["times"],if boundary=="settings-after-publication"{json!(0)}else{json!(1)});
        assert_eq!(current.revision==f.execution.revision,boundary=="settings-after-record");
        assert!(ExecutionAdmission::load(&f.store,current.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).is_err());assert!(f.store.import_folder(current.revision.as_deref(),&f.target()).is_err());assert!(f.store.guildboss_replacement_guard().is_err());
        assert_eq!(fs::read(pending).unwrap(),marker);assert_eq!(fs::read(f.source.join("task_params.json")).unwrap(),f.original_config);
    }
}

#[test]
fn source_compat_readonly_and_original_present_selection_do_not_require_a_creation_guard() {
    for present in [false,true] {
        let f=Fixture::new(present);let saved=f.accounts.snapshot().unwrap();let ids=vec![saved.accounts[0].id.clone()];
        let fake=BatchSelection::fixture(f.accounts.batch_login(saved.revision.as_deref(),&ids).unwrap());
        let readonly=f.execution.prepare_batch_source(&fake,&["resources".into()],CancellationToken::new()).unwrap();assert!(readonly.source_initialization.is_none());
        let(completed,pending)=f.paths();assert!(!completed.exists()&&!pending.exists());
        if present {let prepared=f.execution.prepare_batch_source(&fake,&["arena".into()],CancellationToken::new()).unwrap();prepared.recheck_settings().unwrap();}
        else {assert!(f.execution.prepare_batch_source(&fake,&["arena".into()],CancellationToken::new()).is_err());assert!(!f.source.join("unattended.lock").exists());}
        f.preserved();
    }
}
#[test]
fn source_compat_managed_completion_rechecks_without_minting_another_creation_request() {
    let f=Fixture::new(false);let prepared=f.prepare(CancellationToken::new()).unwrap();drop(prepared);let(completed,pending)=f.paths();let raw=fs::read(&completed).unwrap();
    let saved=f.accounts.snapshot().unwrap();let ids=vec![saved.accounts[0].id.clone()];let fake=BatchSelection::fixture(f.accounts.batch_login(saved.revision.as_deref(),&ids).unwrap());
    let prepared=f.execution.prepare_batch_source(&fake,&["arena".into()],CancellationToken::new()).unwrap();prepared.recheck_settings().unwrap();
    assert!(f.store.save_task(f.execution.settings_revision(),"sweep",json!({"times":0})).is_err());
    assert_eq!(fs::read(completed).unwrap(),raw);assert!(!pending.exists());f.preserved();
}
#[test]
fn source_compat_readonly_load_does_not_adopt_unmanaged_late_lock_or_grant_native_initialization() {
    let f=Fixture::new(false);fs::write(f.source.join("unattended.lock"),b"").unwrap();
    let loaded=ExecutionAdmission::load(&f.store,f.execution.settings_revision(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
    loaded.prepare_batch_source(&f.selected,&["resources".into()],CancellationToken::new()).unwrap();
    assert!(loaded.prepare_batch_source(&f.selected,&["arena".into()],CancellationToken::new()).is_err());
    assert!(f.store.source_initialization_strict_previous_for_test(f.execution.settings_revision()).is_err());
    let(completed,pending)=f.paths();assert!(!completed.exists()&&!pending.exists());assert_eq!(fs::read(f.source.join("unattended.lock")).unwrap(),b"");f.preserved();
}

#[test]
fn source_lifecycle_dedicated_modes_prepare_saved_selection_and_keep_preview_without_new_lock(){
    for key in ["crossarena","crossladder","stargodup","wish","exchange","mallbuy","mallbuy_daily","arenateam","arenamany","practise","primus","gemrealm","elitematch","homeworld","halidom","yanfu","act_weekly","reset_2day","recruit","endless2","sweep","festivalclaim","heavenruins","actclaim","starup","chains","valentine","totem","guildrace","guildwar","actchain"] {
        for dry in [true,false] {
            let f=Fixture::new(false);let mut row=json!({"dry_run":dry});
            match key {"starup"=>{row["do"]=json!(true);},"totem"=>{row["allow_items"]=json!(true);},"halidom"=>{row["do"]=json!(true);row["times"]=json!(1);row["per_id"]=json!(1);},"gemrealm"=>{row["do_occupy"]=json!(true);row["max_act"]=json!(1);},"wish"=>{row["allow_items"]=json!(true);},"practise"|"primus"=>{row["fight"]=json!(true);},_=>{}}
            let current=f.store.snapshot().unwrap();let saved=f.store.save_task(current.revision.as_deref(),key,row).unwrap();
            let execution=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
            let original=fs::read(f.source.join("task_params.json")).unwrap();
            let prepared=execution.prepare_batch_source(&f.selected,&[key.into()],CancellationToken::new()).unwrap_or_else(|error|panic!("{key} dry={dry}: {error}"));
            assert_eq!(f.source.join("unattended.lock").exists(),!dry,"{key}");
            assert_eq!(prepared.source_initialization.is_some(),!dry,"{key}");
            assert_eq!(fs::read(f.source.join("task_params.json")).unwrap(),original);
            assert!(!f.source.join("diamond_spending.sqlite3").exists(),"{key}");
        }
    }
}

#[test]
fn pvp_complete_prepared_source_uses_saved_binding_and_preserves_parent_child_raw_options(){
 let f=Fixture::new(false);let saved=f.store.snapshot().unwrap();let saved=f.store.save_task(saved.revision.as_deref(),"pvp",json!({"fight":true,"dry_run":false})).unwrap();
 let execution=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
 let before=fs::read(f.root.path().join("settings.protected")).unwrap();let prepared=execution.prepare_batch_source(&f.selected,&["pvp".into()],CancellationToken::new()).unwrap();assert!(prepared.source_initialization.is_some());
 let child=prepared.pvp_child("arena").unwrap();let original=child.arena235_original().unwrap();assert_eq!(original.options()["max_fights"],1);assert_eq!(original.options()["max_buy"],0);assert_eq!(original.options()["__pvpDelegation"]["savedChild"],serde_json::from_slice::<Value>(&f.original_config).unwrap()["arena"]);assert_eq!(original.options()["__pvpDelegation"]["savedPvp"],saved.params["pvp"]);
 assert_eq!(fs::read(f.root.path().join("settings.protected")).unwrap(),before);assert_eq!(fs::read(f.source.join("task_params.json")).unwrap(),f.original_config);
 let mut changed=f.original_config.clone();changed.extend(b"\n");fs::write(f.source.join("task_params.json"),changed).unwrap();assert!(original.current().is_err());assert!(child.pvp_options().is_err());
}
#[test]
fn pvp_complete_all_four_children_use_original_single_fight_and_source_changes_revoke_parent(){
 let f=Fixture::new(true);let snapshot=f.store.snapshot().unwrap();let saved=f.store.save_task(snapshot.revision.as_deref(),"pvp",json!({"fight":true,"dry_run":false})).unwrap();let execution=ExecutionAdmission::load(&f.store,saved.revision.as_deref(),&f.root.path().join("free-rewards-v1.sqlite3")).unwrap();
 let arena=execution.pvp_child("arena").unwrap().arena235_original().unwrap();assert_eq!(arena.options()["target_fights"],1);assert_eq!(arena.options()["daily_only"],false);
 let elite=execution.pvp_child("elitematch").unwrap().elitematch_original().unwrap();assert_eq!(elite.options()["times"],1);assert_eq!(elite.options()["buy"],false);assert_eq!(elite.options()["dry_run"],false);
 let ladder=execution.pvp_child("ladder").unwrap().crossladder_original().unwrap();assert_eq!(ladder.options()["times"],1);assert_eq!(ladder.options()["dry_run"],false);
 let war=execution.pvp_child("guildwar").unwrap().guild_modes_original().unwrap();assert_eq!(war.options()["guildwar"]["max_fight"],1);assert_eq!(war.options()["guildwar"]["claim_box"],false);
 assert!(execution.pvp_child("unknown").is_err());let _=f.store.save_task(saved.revision.as_deref(),"pvp",json!({"fight":false})).unwrap();assert!(arena.current().is_err());assert!(elite.current().is_err());assert!(ladder.current().is_err());assert!(war.current().is_err());
}

#[test]fn pvp_complete_partial_setting_edit_preserves_hidden_only_order_show_rank_and_opaque(){let f=Fixture::new(true);let raw=serde_json::json!({"pvp":{"fight":true,"dry_run":false,"only":["guildwar","arena"],"show_rank":false,"opaque":{"off":false,"zero":0,"null":null}}});fs::write(f.source.join("task_params.json"),serde_json::to_vec(&raw).unwrap()).unwrap();let store=crate::settings::Store::new(f.root.path().join("pvp-edits.protected"));let saved=store.import_folder(None,&f.source).unwrap();let mut expected=saved.params["pvp"].clone();expected["fight"]=serde_json::json!(false);let edited=store.save_task(saved.revision.as_deref(),"pvp",serde_json::json!({"fight":false})).unwrap();assert_eq!(edited.params["pvp"],expected);assert_eq!(edited.params["pvp"]["only"],serde_json::json!(["guildwar","arena"]));assert_eq!(edited.params["pvp"]["show_rank"],false);}
