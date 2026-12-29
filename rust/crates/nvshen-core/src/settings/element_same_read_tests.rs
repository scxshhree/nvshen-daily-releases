//! Real Store/import and original physical source custody; no DTO qualification.
use super::*;
fn config_raw(name:&str)->Vec<u8>{if name=="unattended_settings.json"{serde_json::to_vec(&crate::care::defaults()).unwrap()}else{b"{}".to_vec()}}
fn fixture()->(tempfile::TempDir,Store,PathBuf,Original){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("source");fs::create_dir(&source).unwrap();
    for name in CONFIGS{fs::write(source.join(name),config_raw(name)).unwrap();}
    let protected=root.path().join("protected");fs::create_dir(&protected).unwrap();
    let store=Store::new(protected.join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let source=source.canonicalize().unwrap();
    let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();(root,store,source,original)
}
#[test]
fn element_same_read_original_complete_protected_and_five_config_bytes_remain_current(){
    let(_root,store,source,original)=fixture();let protected=fs::read(&store.path).unwrap();
    for _ in 0..3{original.current().unwrap();}
    assert_eq!(fs::read(&store.path).unwrap(),protected);for name in CONFIGS{assert_eq!(fs::read(source.join(name)).unwrap(),config_raw(name));}
}
#[test]
fn element_same_read_equal_byte_protected_replacement_between_config_checks_is_rejected(){
    let(_root,store,_source,original)=fixture();let path=store.path.clone();let raw=fs::read(&path).unwrap();let expected=raw.clone();
    let fired=Arc::new(std::sync::atomic::AtomicBool::new(false));let flag=fired.clone();
    source_files::install_midset223(Box::new(move|index,_|{if index==0&&!flag.swap(true,std::sync::atomic::Ordering::SeqCst){let retained=path.with_extension("retained-original");fs::rename(&path,&retained).unwrap();fs::write(&path,&raw).unwrap();}}));
    let result=original.current();source_files::clear_midset223();assert!(fired.load(std::sync::atomic::Ordering::SeqCst));assert!(result.is_err());
    assert_eq!(fs::read(&store.path).unwrap(),expected);original.original().unwrap();
}
#[test]
fn element_same_read_second_publication_marker_preserves_the_original_unmapped_error(){
    let(_root,store,_source,original)=fixture();let path=store.path.clone();let marker=PathBuf::from(format!("{}{}",path.display(),publication::SUFFIX));let target=marker.clone();
    let fired=Arc::new(std::sync::atomic::AtomicBool::new(false));let flag=fired.clone();
    source_files::install_midset223(Box::new(move|index,_|{if index==0&&!flag.swap(true,std::sync::atomic::Ordering::SeqCst){fs::write(&target,b"{}").unwrap();}}));
    let result=original.current();source_files::clear_midset223();assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(result.unwrap_err(),publication::check_clear(&path).unwrap_err());assert!(marker.exists());
}
#[test]
fn element_same_read_each_config_full_bytes_are_checked_even_with_original_id_size_and_mtime(){
    for name in CONFIGS{let(_root,_store,source,original)=fixture();let path=source.join(name);let previous=original.0.configs[name].as_ref().unwrap().mark().clone();
        let modified=fs::metadata(&path).unwrap().modified().unwrap();let mut changed=fs::read(&path).unwrap();assert_eq!(changed[0],b'{');changed[0]=b'[';fs::write(&path,&changed).unwrap();
        let file=OpenOptions::new().write(true).open(&path).unwrap();file.set_times(std::fs::FileTimes::new().set_modified(modified)).unwrap();drop(file);
        let current=SourceFile::capture(&path,MAX_BYTES as u64).unwrap().unwrap();
        assert_eq!(current.mark().physical_id(),previous.physical_id());assert_eq!(current.mark().bytes(),previous.bytes());assert_eq!(current.mark().modified_nanos_text(),previous.modified_nanos_text());
        assert!(original.current().is_err(),"{name}");original.original().unwrap();
    }
}
#[test]
fn element_same_read_original_absent_parent_is_not_adopted_after_it_appears(){
    let root=tempfile::tempdir().unwrap();let folder=root.path().join("absent");let store=Store::new(folder.join("settings.protected"));
    let original=Original::capture(&store,None,None).unwrap();assert!(original.0.parent.is_none());original.current().unwrap();
    fs::create_dir(&folder).unwrap();assert!(original.current().is_err());assert!(!store.path.exists());
}
#[test]
fn element_same_read_parent_replacement_with_original_hardlinked_leaf_is_rejected(){
    let(_root,store,_source,original)=fixture();let path=store.path.clone();let raw=fs::read(&path).unwrap();
    let parent=path.parent().unwrap().to_path_buf();let retained=parent.with_extension("retained-parent");
    let original_parent=original.0.parent.as_ref().unwrap().id().clone();let retained_after=retained.clone();
    let fired=Arc::new(std::sync::atomic::AtomicBool::new(false));let flag=fired.clone();
    let denied=Arc::new(std::sync::atomic::AtomicBool::new(false));let denied_during=denied.clone();
    source_files::install_midset223(Box::new(move|index,_|{if index==0&&!flag.swap(true,std::sync::atomic::Ordering::SeqCst){
        match fs::rename(&parent,&retained){
            Ok(())=>{fs::create_dir(&parent).unwrap();fs::hard_link(retained.join("settings.protected"),parent.join("settings.protected")).unwrap();},
            Err(error)=>{assert!(matches!(error.raw_os_error(),Some(5|32)),"unexpected directory replacement failure: {error}");
                assert!(parent.is_dir());assert!(!retained.exists());denied_during.store(true,std::sync::atomic::Ordering::SeqCst);},
        }
    }}));
    let result=original.current();source_files::clear_midset223();assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
    let current=SourceFile::capture(&store.path,MAX_BYTES as u64).unwrap().unwrap();let before=original.0.protected.as_ref().unwrap();
    assert_eq!(current.mark().physical_id(),before.mark().physical_id());assert_eq!(fs::read(&store.path).unwrap(),raw);
    assert_eq!(current.mark().bytes(),before.mark().bytes());assert_eq!(current.mark().modified_nanos_text(),before.mark().modified_nanos_text());
    let current_parent=Directory::capture(store.path.parent().unwrap()).unwrap();
    if denied.load(std::sync::atomic::Ordering::SeqCst){
        assert_eq!(current_parent.id(),&original_parent);assert!(!retained_after.exists());assert!(result.is_ok());original.current().unwrap();
    }else{assert_ne!(current_parent.id(),&original_parent);assert!(retained_after.is_dir());assert!(result.is_err());}
    original.original().unwrap();
}
