use super::*;

#[test]
fn arena_directory235_encoded_names_equal_every_original_utf16_ancestor_and_never_retain_metadata(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("Unicode-源😀").join("deep");
    fs::create_dir_all(&path).unwrap();
    for spelling in [&path,&path.canonicalize().unwrap()]{
        let names=Names235::capture(spelling).unwrap();
        let expected=spelling.ancestors().map(|part|part.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(names.ancestors.iter().map(|row|row.to_vec()).collect::<Vec<_>>(),expected);
        for _ in 0..2{
            let mut observed=Vec::new();
            assert!(matches!(names.inspect(|name|{observed.push(name.to_vec());0x10}),Inspection235::Clear));
            assert_eq!(observed,expected,"each endpoint must reread every original ancestor in order");
        }
        names.check(spelling).unwrap();directory_path_check235(spelling).unwrap();path_check(spelling).unwrap();
    }
}
#[test]
fn arena_directory235_encoded_inspection_retains_first_invalid_or_reparse_refusal_and_stops_at_that_ancestor(){
    let names=Names235::capture(Path::new(r"C:\one\two\three")).unwrap();
    for stop in 0..names.ancestors.len(){
        for fault in [INVALID_FILE_ATTRIBUTES,FILE_ATTRIBUTE_REPARSE_POINT]{
            let mut observed=Vec::new();
            let result=names.inspect(|name|{let index=observed.len();observed.push(name.to_vec());if index==stop{fault}else{0x10}});
            assert_eq!(observed,names.ancestors[..=stop].iter().map(|row|row.to_vec()).collect::<Vec<_>>());
            assert!(matches!((fault,result),(INVALID_FILE_ATTRIBUTES,Inspection235::Fallback)|(FILE_ATTRIBUTE_REPARSE_POINT,Inspection235::Redirect)));
        }
    }
}
#[test]
fn arena_directory235_encoded_special_namespace_nul_and_foreign_path_keep_original_fallback(){
    for spelling in [r"relative\source",r"C:drive-relative",r"\\server\share\source",r"\\?\UNC\server\share\source",r"\\.\GLOBALROOT\Device\source",r"\\?\Volume{00000000-0000-0000-0000-000000000000}\source",r"C:\source\..\other"]{
        assert!(Names235::capture(Path::new(spelling)).is_none(),"{spelling}");
    }
    let long=PathBuf::from(format!("C:\\{}","x".repeat(260)));assert!(Names235::capture(&long).is_none());
    let root=tempfile::tempdir().unwrap();let names=Names235::capture(root.path()).unwrap();
    let nul=root.path().join("nul\0leaf");assert!(Names235::capture(&nul).is_none());
    assert_eq!(directory_path_check235(&nul),path_check(&nul));
    let other=root.path().join("missing-foreign");
    assert_eq!(names.check(&other),directory_path_check235(&other));assert!(!other.exists());
}
#[test]
fn arena_directory235_encoded_directory_clone_still_rejects_equal_bytes_new_fileid_and_changed_leaf_type(){
    for leaf_is_file in [false,true]{
        let root=tempfile::tempdir().unwrap();let path=root.path().join("original");let retained=root.path().join("retained");
        fs::create_dir(&path).unwrap();fs::write(path.join("keep"),b"same bytes").unwrap();
        let directory=Directory::capture(&path).unwrap();let clone=directory.clone();
        assert!(Arc::ptr_eq(directory.encoded235.as_ref().unwrap(),clone.encoded235.as_ref().unwrap()));
        directory.recheck().unwrap();clone.recheck().unwrap();
        fs::rename(&path,&retained).unwrap();
        if leaf_is_file{fs::write(&path,b"same bytes").unwrap();}
        else{fs::create_dir(&path).unwrap();fs::write(path.join("keep"),b"same bytes").unwrap();}
        assert!(directory.recheck().is_err());assert!(clone.recheck().is_err());
        assert_eq!(fs::read(retained.join("keep")).unwrap(),b"same bytes");
        if !leaf_is_file{assert_ne!(Directory::capture(&path).unwrap().id(),directory.id());}
    }
}
