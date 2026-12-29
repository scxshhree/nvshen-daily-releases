//! Actual original captures and physical filesystem mutations; authored UNRUN.
use super::*;
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};

struct HookReset223;
impl Drop for HookReset223 {fn drop(&mut self) {source_files::clear_midset223();}}
fn install223(callback:impl FnMut(usize,&str)+'static)->HookReset223 {
    source_files::install_midset223(Box::new(callback));HookReset223
}
fn snapshot_source223(path:&Path)->BTreeMap<String,Vec<u8>> {
    fs::read_dir(path).unwrap().map(|entry| {
        let entry=entry.unwrap();assert!(entry.file_type().unwrap().is_file());
        (entry.file_name().into_string().unwrap(),fs::read(entry.path()).unwrap())
    }).collect()
}
fn replace_parent223(source:&Path,retained:&Path,bytes:&BTreeMap<String,Vec<u8>>) {
    // Windows cannot rename a parent with these retained child handles in it.
    // Move the SAME original children out first; no Original handle is closed.
    let held_parent=Directory::capture(source).unwrap();let parent_id=held_parent.id().clone();
    let ids=bytes.keys().map(|name| {
        let file=SourceFile::capture(&source.join(name),MAX_BYTES as u64).unwrap().unwrap();
        (name.clone(),serde_json::to_value(file.mark()).unwrap()["id"].clone())
    }).collect::<BTreeMap<_,_>>();
    let detached=retained.with_extension("detached-children");fs::create_dir(&detached).unwrap();
    for name in bytes.keys() {fs::rename(source.join(name),detached.join(name)).unwrap();}
    fs::rename(source,retained).unwrap();
    for name in bytes.keys() {
        fs::rename(detached.join(name),retained.join(name)).unwrap();
        let file=SourceFile::capture(&retained.join(name),MAX_BYTES as u64).unwrap().unwrap();
        assert_eq!(serde_json::to_value(file.mark()).unwrap()["id"],ids[name]);
    }
    fs::remove_dir(&detached).unwrap();fs::create_dir(source).unwrap();
    for (name,bytes) in bytes {fs::write(source.join(name),bytes).unwrap();}
    assert_eq!(Directory::capture(retained).unwrap().id(),&parent_id);
    assert_ne!(Directory::capture(source).unwrap().id(),&parent_id);
    assert_eq!(held_parent.id(),&parent_id);
    assert_eq!(snapshot_source223(source),snapshot_source223(retained));
}

#[test]
fn recruit223_actual_original_fixed_set_unchanged_and_rejects_wrong_names_or_foreign_capture_without_mutation() {
    let fixture=Fixture::new(Some(json!({"high_times":0,"normal_times":0,"allow_gold":false})));
    let original=fixture.load().unwrap();let clone=original.clone();let before=tree(fixture.root.path());
    assert_eq!(original.0.configs.len(),source_files::CONFIGS.len());
    assert!(source_files::CONFIGS.iter().all(|name|original.0.configs.contains_key(*name)));
    original.recheck_current().unwrap();clone.recheck_current().unwrap();
    let directory=original.0.source.as_ref().unwrap();
    let mut missing=original.0.configs.clone();missing.remove("gui_state.json");
    assert!(source_files::recheck_recruit_configs223(directory,&missing).is_err());
    let mut renamed=original.0.configs.clone();let value=renamed.remove("gui_state.json").unwrap();
    renamed.insert("other.json".into(),value);
    assert!(source_files::recheck_recruit_configs223(directory,&renamed).is_err());
    let elsewhere=fixture.root.path().join("elsewhere.json");fs::write(&elsewhere,b"{}").unwrap();
    let foreign=SourceFile::capture(&elsewhere,MAX_BYTES as u64).unwrap().unwrap();
    let mut wrong_parent=original.0.configs.clone();wrong_parent.insert("task_params.json".into(),Some(foreign));
    assert!(source_files::recheck_recruit_configs223(directory,&wrong_parent).is_err());
    fs::remove_file(&elsewhere).unwrap();
    assert_eq!(tree(fixture.root.path()),before);original.recheck_current().unwrap();
}

#[test]
fn recruit223_actual_midset_equal_bytes_new_parent_and_source_file_identity_are_never_adopted() {
    for boundary in [0_usize,source_files::CONFIGS.len()-1] {
        let fixture=Fixture::new(Some(json!({"high_times":1})));
        let original=fixture.load().unwrap();let bytes=snapshot_source223(&fixture.source);
        let source=fixture.source.clone();let retained=fixture.root.path().join("retained-parent");
        let retained_read=retained.clone();let source_read=source.clone();
        let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
        let _reset=install223(move |index,_| {
            if index==boundary&&!called.swap(true,Ordering::SeqCst) {replace_parent223(&source,&retained,&bytes);}
        });
        assert!(original.recheck_current().is_err());assert!(fired.load(Ordering::SeqCst));
        original.check_result_custody().unwrap();
        assert_eq!(snapshot_source223(&source_read),snapshot_source223(&retained_read));
    }
    let fixture=Fixture::new(Some(json!({"high_times":1})));
    let original=fixture.load().unwrap();let path=fixture.source.join("task_params.json");
    let old=path.with_extension("retained-original");let bytes=fs::read(&path).unwrap();
    let original_bytes=bytes.clone();let path_read=path.clone();let old_read=old.clone();
    let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
    let _reset=install223(move |index,_| {
        if index==0&&!called.swap(true,Ordering::SeqCst) {
            fs::rename(&path,&old).unwrap();fs::write(&path,&bytes).unwrap();
        }
    });
    assert!(original.recheck_current().is_err());assert!(fired.load(Ordering::SeqCst));
    assert_eq!(fs::read(&path_read).unwrap(),original_bytes);assert_eq!(fs::read(&old_read).unwrap(),original_bytes);
    original.check_result_custody().unwrap();
}

#[test]
fn recruit223_actual_midset_absent_config_appearance_and_publication_presence_keep_original_error_and_bytes() {
    for publication_marker in [false,true] {
        let fixture=Fixture::new(Some(json!({"high_times":1})));
        let original=fixture.load().unwrap();let params=fixture.source.join("task_params.json");let before=fs::read(&params).unwrap();
        let path=if publication_marker {fixture.source.join("task_params.json.publication-pending.json")}
            else {fixture.source.join("gui_state.json")};
        let path_read=path.clone();assert!(!path.exists());let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
        let _reset=install223(move |index,_| {
            if index==0&&!called.swap(true,Ordering::SeqCst) {fs::write(&path,b"{retained-unresolved").unwrap();}
        });
        let actual=original.recheck_current().unwrap_err();assert!(fired.load(Ordering::SeqCst));
        if publication_marker {assert_eq!(actual,publication::check_clear(&params).unwrap_err());}
        else {assert_eq!(actual,invalid());}
        assert_eq!(fs::read(&params).unwrap(),before);assert_eq!(fs::read(&path_read).unwrap(),b"{retained-unresolved");
        original.check_result_custody().unwrap();
    }
}

struct Junction223(PathBuf);
impl Drop for Junction223 {
    fn drop(&mut self) {let _=fs::remove_dir(&self.0);}
}
fn junction223(path:&Path,target:&Path)->Junction223 {
    let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"])
        .arg(path).arg(target).output().unwrap();
    assert!(output.status.success(),"temporary native junction setup failed");
    use std::os::windows::fs::MetadataExt;
    assert_ne!(fs::symlink_metadata(path).unwrap().file_attributes()&0x400,0,"actual native reparse attribute required");
    Junction223(path.into())
}
#[test]
fn recruit223_actual_leaf_reparse_and_default_shared_source_full_ancestor_checks_remain_blocking() {
    let fixture=Fixture::new(Some(json!({"high_times":1})));
    let original=fixture.load().unwrap();let target=fixture.root.path().join("outside-target");fs::create_dir(&target).unwrap();
    let leaf=fixture.source.join("gui_state.json");let leaf_read=leaf.clone();let target_read=target.clone();
    let holder=Arc::new(std::sync::Mutex::new(None::<Junction223>));let retained=holder.clone();
    let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
    let _reset=install223(move |index,_| {
        if index==0&&!called.swap(true,Ordering::SeqCst) {*retained.lock().unwrap()=Some(junction223(&leaf,&target));}
    });
    assert!(original.recheck_current().is_err());assert!(fired.load(Ordering::SeqCst));
    use std::os::windows::fs::MetadataExt;
    assert_ne!(fs::symlink_metadata(&leaf_read).unwrap().file_attributes()&0x400,0);
    assert_eq!(fs::read_dir(&target_read).unwrap().count(),0);drop(holder.lock().unwrap().take());
    source_files::clear_midset223();

    // A default shared SourceFile caller keeps full ancestry verification.
    let ordinary=fixture.root.path().join("ordinary-source");let retained=fixture.root.path().join("ordinary-retained");
    let foreign=fixture.root.path().join("ordinary-foreign");fs::create_dir(&ordinary).unwrap();fs::create_dir(&foreign).unwrap();
    fs::write(ordinary.join("config.json"),b"{}").unwrap();fs::write(foreign.join("config.json"),b"{}").unwrap();
    let file=SourceFile::capture(&ordinary.join("config.json"),MAX_BYTES as u64).unwrap().unwrap();file.recheck().unwrap();
    let original_id=serde_json::to_value(file.mark()).unwrap()["id"].clone();
    let bytes=snapshot_source223(&ordinary);replace_parent223(&ordinary,&retained,&bytes);
    fs::remove_file(ordinary.join("config.json")).unwrap();fs::remove_dir(&ordinary).unwrap();
    let junction=junction223(&ordinary,&foreign);
    assert!(file.recheck().is_err());assert_eq!(fs::read(retained.join("config.json")).unwrap(),b"{}");
    assert_eq!(fs::read(foreign.join("config.json")).unwrap(),b"{}");
    drop(junction);
    let _same_original_junction=junction223(&ordinary,&retained);
    let retained_file=SourceFile::capture(&retained.join("config.json"),MAX_BYTES as u64).unwrap().unwrap();
    assert_eq!(serde_json::to_value(retained_file.mark()).unwrap()["id"],original_id);
    assert_eq!(fs::read(ordinary.join("config.json")).unwrap(),b"{}");
    assert!(file.recheck().is_err(),"full ancestry must reject a junction even when it resolves to the SAME captured file");
}

fn arena_original235(fixture:&Fixture)->crate::settings::arena235::Original {
    crate::settings::arena235::Original::capture(&fixture.store,Some(&fixture.revision),Some(&fixture.canonical())).unwrap()
}
fn arena_wins_file235(fixture:&Fixture)->PathBuf {
    let path=fixture.source.join("arena_daily_wins.sqlite3");
    let db=rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE daily_wins (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL, wins INTEGER NOT NULL, pending INTEGER NOT NULL, PRIMARY KEY (rid, server, day)); INSERT INTO daily_wins VALUES (7,'ns_300',20759,2,0);").unwrap();
    drop(db);path
}
#[test]
fn arena235_set_current_preserves_present_absent_wins_and_exact_source_bytes() {
    for present in [false,true] {
        let fixture=Fixture::new(Some(json!({"high_times":0,"unknown":{"keep":true}})));
        if present {arena_wins_file235(&fixture);}
        let original=arena_original235(&fixture);let before=tree(fixture.root.path());
        original.current().unwrap();original.current().unwrap();
        assert_eq!(original.legacy_wins(7,"ns_300",20759).unwrap(),if present {2}else{0});
        assert_eq!(tree(fixture.root.path()),before);
    }
}
#[test]
fn arena235_set_current_rejects_equal_byte_wins_replacement_inside_same_check() {
    let fixture=Fixture::new(Some(json!({"high_times":0})));
    let path=arena_wins_file235(&fixture);let bytes=fs::read(&path).unwrap();let original=arena_original235(&fixture);
    let retained=path.with_extension("original-wins");let path_read=path.clone();let retained_read=retained.clone();
    let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
    let _reset=install223(move |_,name| {
        if name=="arena_daily_wins.sqlite3-wal"&&!called.swap(true,Ordering::SeqCst) {
            fs::rename(&path,&retained).unwrap();fs::write(&path,&bytes).unwrap();
        }
    });
    assert!(original.current().is_err());assert!(fired.load(Ordering::SeqCst));
    assert_eq!(fs::read(path_read).unwrap(),fs::read(retained_read).unwrap());
    assert!(original.current().is_err());
}
#[test]
fn arena235_set_current_checks_every_sidecar_and_the_second_absence_pass() {
    for suffix in ["-wal","-shm","-journal"] {
        let fixture=Fixture::new(Some(json!({"high_times":0})));
        let original=arena_original235(&fixture);
        let path=fixture.source.join(format!("arena_daily_wins.sqlite3{suffix}"));
        fs::write(&path,b"unresolved-sidecar").unwrap();
        assert!(original.current().is_err());assert_eq!(fs::read(path).unwrap(),b"unresolved-sidecar");
    }
    let fixture=Fixture::new(Some(json!({"high_times":0})));
    let original=arena_original235(&fixture);let path=fixture.source.join("arena_daily_wins.sqlite3-wal");
    let observed=path.clone();let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
    let _reset=install223(move |_,name| {
        if name=="arena_daily_wins.sqlite3-journal"&&!called.swap(true,Ordering::SeqCst) {
            fs::write(&path,b"late-sidecar").unwrap();
        }
    });
    assert!(original.current().is_err());assert!(fired.load(Ordering::SeqCst));
    assert_eq!(fs::read(observed).unwrap(),b"late-sidecar");
}
#[test]
fn arena235_set_current_rejects_equal_bytes_new_parent_during_ledger_bracket() {
    let fixture=Fixture::new(Some(json!({"high_times":0})));
    arena_wins_file235(&fixture);let original=arena_original235(&fixture);
    let bytes=snapshot_source223(&fixture.source);let source=fixture.source.clone();
    let retained=fixture.root.path().join("arena-original-parent");
    let source_read=source.clone();let retained_read=retained.clone();
    let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
    let _reset=install223(move |_,name| {
        if name=="arena_daily_wins.sqlite3-wal"&&!called.swap(true,Ordering::SeqCst) {
            replace_parent223(&source,&retained,&bytes);
        }
    });
    assert!(original.current().is_err());assert!(fired.load(Ordering::SeqCst));
    assert_eq!(snapshot_source223(&source_read),snapshot_source223(&retained_read));
}
#[test]
fn arena235_set_current_rejects_real_sidecar_junction_without_touching_target() {
    let fixture=Fixture::new(Some(json!({"high_times":0})));
    let original=arena_original235(&fixture);let target=fixture.root.path().join("arena-outside");fs::create_dir(&target).unwrap();
    let path=fixture.source.join("arena_daily_wins.sqlite3-journal");
    let junction=junction223(&path,&target);
    assert!(original.current().is_err());assert_eq!(fs::read_dir(&target).unwrap().count(),0);
    drop(junction);original.current().unwrap();
}

#[test]
fn arena235_config_publication_keeps_exact_error_marker_bytes_and_physical_error_prefix() {
    let fixture=Fixture::new(Some(json!({"high_times":0})));
    let original=arena_original235(&fixture);
    let config=fixture.source.join("task_params.json");let bytes=fs::read(&config).unwrap();
    let marker=fixture.source.join("task_params.json.publication-pending.json");
    let marker_bytes=b"{retained-unresolved-publication";let mut expected_tree=tree(fixture.root.path());
    fs::write(&marker,marker_bytes).unwrap();
    expected_tree.insert(marker.strip_prefix(fixture.root.path()).unwrap().into(),marker_bytes.to_vec());
    let expected=publication::check_clear(&config).unwrap_err();
    assert_eq!(expected,"Protected settings publication is unresolved; original evidence was retained");
    assert_eq!(original.current().unwrap_err(),expected);
    assert_eq!(fs::read(&marker).unwrap(),marker_bytes);
    assert_eq!(fs::read(&config).unwrap(),bytes);
    assert_eq!(tree(fixture.root.path()),expected_tree);
    fs::remove_file(&marker).unwrap();original.current().unwrap();
    let retained=config.with_extension("publication-fix-original");
    fs::rename(&config,&retained).unwrap();fs::write(&config,&bytes).unwrap();
    assert_eq!(original.current().unwrap_err(),"Original arena source/account settings changed");
    assert_eq!(fs::read(&config).unwrap(),bytes);assert_eq!(fs::read(&retained).unwrap(),bytes);
}

#[test]
fn arena235_no_legacy_source_checks_present_and_missing_protected_parent_without_creating_data() {
    for present in [true,false] {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("protected-parent");
        if present {fs::create_dir(&parent).unwrap();}
        let path=parent.join("settings.protected");let store=Store::new(path.clone());
        let before=tree(root.path());
        let original=crate::settings::arena235::Original::capture(&store,None,None).unwrap();
        assert!(original.source().is_none());
        assert!(original.evidence()["legacyArenaWinsSha256"].is_null());
        original.current().unwrap();original.current().unwrap();
        assert!(!original.legacy_pending(7,"ns_300").unwrap());
        assert_eq!(original.legacy_wins(7,"ns_300",20759).unwrap(),0);
        assert_eq!(tree(root.path()),before);assert_eq!(parent.exists(),present);
        assert!(!path.exists());assert!(!parent.join("arena_daily_wins.sqlite3").exists());
    }
}

#[test]
fn arena235_absent_ledger_late_equal_byte_parent_replacement_reaches_final_directory_guard() {
    let fixture=Fixture::new(Some(json!({"high_times":0})));
    let original=arena_original235(&fixture);let source=fixture.source.clone();
    assert!(original.evidence()["legacyArenaWinsSha256"].is_null());
    let bytes=snapshot_source223(&source);let retained=fixture.root.path().join("arena-absent-ledger-original-parent");
    let source_read=source.clone();let retained_read=retained.clone();let before=bytes.clone();
    let fired=Arc::new(AtomicBool::new(false));let called=fired.clone();
    let last_sidecar=source_files::CONFIGS.len()+3+1+2;
    let _reset=install223(move |index,name| {
        if index==last_sidecar&&name=="arena_daily_wins.sqlite3-journal"&&!called.swap(true,Ordering::SeqCst) {
            // Every ledger/sidecar leaf check has already succeeded. No ledger
            // handle exists that could reject replacement before the final Directory.
            assert!(!source.join("arena_daily_wins.sqlite3").exists());
            replace_parent223(&source,&retained,&bytes);
        }
    });
    assert_eq!(original.current().unwrap_err(),"Original arena source/account settings changed");
    assert!(fired.load(Ordering::SeqCst));
    assert_eq!(snapshot_source223(&source_read),before);
    assert_eq!(snapshot_source223(&retained_read),before);
    assert!(!source_read.join("arena_daily_wins.sqlite3").exists());
    assert!(!retained_read.join("arena_daily_wins.sqlite3").exists());
}

#[test]
fn protected235_pair_keeps_two_complete_byte_reads_and_original_publication_error() {
    let root=tempfile::tempdir().unwrap();let folder=root.path();let path=folder.join("settings.protected");fs::write(&path,b"retained cipher bytes").unwrap();
    let directory=Directory::capture(folder).unwrap();let file=SourceFile::capture(&path,4096).unwrap().unwrap();
    let changed=path.clone();
    assert_eq!(source_files::recheck_protected_pair235(&directory,&path,Some(&file),||"physical fixture".into(),|| {fs::write(&changed,b"replaced cipher bytes").unwrap();Ok(())}).unwrap_err(),"physical fixture");
    let root=tempfile::tempdir().unwrap();let path=root.path().join("settings.protected");fs::write(&path,b"keep").unwrap();let directory=Directory::capture(root.path()).unwrap();let file=SourceFile::capture(&path,4096).unwrap().unwrap();
    let marker=path.with_file_name("settings.protected.publication-pending.json");let inserted=marker.clone();
    assert_eq!(source_files::recheck_protected_pair235(&directory,&path,Some(&file),||"physical fixture".into(),|| {fs::write(&inserted,b"keep unresolved").unwrap();Ok(())}).unwrap_err(),"Protected settings publication is unresolved; original evidence was retained");
    assert_eq!(fs::read(path).unwrap(),b"keep");assert_eq!(fs::read(marker).unwrap(),b"keep unresolved");
}
#[test]
fn protected235_pair_original_absence_and_foreign_source_paths_cannot_be_adopted() {
    let root=tempfile::tempdir().unwrap();let path=root.path().join("settings.protected");let directory=Directory::capture(root.path()).unwrap();
    source_files::recheck_protected_pair235(&directory,&path,None,||"physical fixture".into(),||Ok(())).unwrap();assert!(!path.exists());
    let appeared=path.clone();assert_eq!(source_files::recheck_protected_pair235(&directory,&path,None,||"physical fixture".into(),|| {fs::write(&appeared,b"new cipher").unwrap();Ok(())}).unwrap_err(),"physical fixture");
    let elsewhere=root.path().join("elsewhere");fs::write(&elsewhere,b"new cipher").unwrap();let foreign=SourceFile::capture(&elsewhere,4096).unwrap().unwrap();
    assert_eq!(source_files::recheck_protected_pair235(&directory,&path,Some(&foreign),||"physical fixture".into(),||panic!("foreign file cannot reach source work")).unwrap_err(),"physical fixture");
}
#[test]
fn protected235_pair_final_parent_replacement_after_both_reads_still_refuses_equal_ciphertext() {
    let fixture=Fixture::new(Some(json!({"high_times":0})));let directory=Directory::capture(&fixture.source).unwrap();
    let path=fixture.source.join("protected-cipher");fs::write(&path,b"keep original cipher").unwrap();let file=SourceFile::capture(&path,4096).unwrap().unwrap();
    let bytes=snapshot_source223(&fixture.source);let source=fixture.source.clone();let retained=fixture.root.path().join("protected-original-parent");
    let _reset=install223(move |_,name| {if name=="protected-pair-end" {replace_parent223(&source,&retained,&bytes);}});
    assert_eq!(source_files::recheck_protected_pair235(&directory,&path,Some(&file),||"physical fixture".into(),||Ok(())).unwrap_err(),"physical fixture");
}

#[test]
fn protected235_second_marker_leaf_preserves_plain_and_reparse_publication_error_and_bytes() {
    for redirected in [false,true] {
        let root=tempfile::tempdir().unwrap();let path=root.path().join("settings.protected");
        fs::write(&path,b"original protected ciphertext").unwrap();
        let directory=Directory::capture(root.path()).unwrap();let file=SourceFile::capture(&path,4096).unwrap().unwrap();
        let marker=path.with_file_name("settings.protected.publication-pending.json");
        let target=root.path().join("outside-target");fs::create_dir(&target).unwrap();
        fs::write(target.join("keep"),b"unrelated original data").unwrap();
        let retained=std::cell::RefCell::new(None::<Junction223>);
        let actual=source_files::recheck_protected_pair235(&directory,&path,Some(&file),||"physical fixture".into(),|| {
            if redirected {*retained.borrow_mut()=Some(junction223(&marker,&target));}
            else{fs::write(&marker,b"unresolved publication evidence").unwrap();}Ok(())
        }).unwrap_err();
        assert_eq!(actual,publication::check_clear(&path).unwrap_err());
        assert_eq!(actual,"Protected settings publication is unresolved; original evidence was retained");
        assert_eq!(fs::read(&path).unwrap(),b"original protected ciphertext");
        assert_eq!(fs::read(target.join("keep")).unwrap(),b"unrelated original data");
        assert_eq!(fs::read_dir(&target).unwrap().count(),1);
        if !redirected {assert_eq!(fs::read(&marker).unwrap(),b"unresolved publication evidence");}
        drop(retained.into_inner());
    }
}

#[test]
fn protected235_second_marker_does_not_mask_original_second_file_physical_refusal() {
    let root=tempfile::tempdir().unwrap();let path=root.path().join("settings.protected");
    fs::write(&path,b"original protected ciphertext").unwrap();
    let directory=Directory::capture(root.path()).unwrap();let file=SourceFile::capture(&path,4096).unwrap().unwrap();
    let marker=path.with_file_name("settings.protected.publication-pending.json");
    let actual=source_files::recheck_protected_pair235(&directory,&path,Some(&file),||"original physical refusal".into(),|| {
        fs::write(&path,b"different protected ciphertext").unwrap();
        fs::write(&marker,b"retained unresolved marker").unwrap();Ok(())
    }).unwrap_err();
    assert_eq!(actual,"original physical refusal");
    assert_eq!(fs::read(&path).unwrap(),b"different protected ciphertext");
    assert_eq!(fs::read(&marker).unwrap(),b"retained unresolved marker");
}
