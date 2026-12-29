use super::*;
use serde_json::json;

#[test]
fn festivalclaim_partial_source_preserves_pass_receipt_and_pyramid_capture() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let (root, store, first) = imported();
    let old = store.snapshot().unwrap();
    let params = fs::read(first.join("task_params.json")).unwrap();
    let partial = root.path().join("partial");
    fs::create_dir(&partial).unwrap();
    let gui = br#"{"checked":["festivalclaim","actclaim"]}"#;
    fs::write(partial.join("gui_state.json"), gui).unwrap();
    let saved = store.import_folder(old.revision.as_deref(), &partial).unwrap();
    let revision = saved.revision.as_deref();
    let source = store.legacy_source().unwrap().unwrap();
    let parent = Original::capture(&store, revision, Some(&source)).unwrap();
    let child = super::super::pyramid::Original::capture(&store, revision, Some(&source)).unwrap();
    parent.require_pyramid_capture(&child).unwrap();
    assert_eq!(child.options()["free_pyramid"], false);
    let receipt = parent.pass_receipt_snapshot().unwrap();
    assert!(receipt["body"]["raw_sources_base64"]["task_params.json"].is_null());
    assert!(receipt["body"]["source_hashes"]["task_params.json"].is_null());
    assert_eq!(pass_receipt_source::replay(&receipt).unwrap(), parent.evidence());

    for (name, raw) in [
        ("task_params.json", params.clone()),
        ("gui_state.json", [&gui[..], b" "].concat()),
    ] {
        let mut altered = receipt.clone();
        altered["body"]["raw_sources_base64"][name] = json!(STANDARD.encode(&raw));
        altered["body"]["source_hashes"][name] = json!(digest(&raw));
        altered["body_sha256"] = json!(digest(&serde_json::to_vec(&altered["body"]).unwrap()));
        assert!(pass_receipt_source::replay(&altered).is_err(), "{name}");
    }

    let late = source.join("task_params.json");
    assert!(!late.exists());
    fs::write(&late, &params).unwrap();
    assert!(child.current().is_err());
    assert!(super::super::pyramid::Original::capture(&store, revision, Some(&source)).is_err());
    assert_eq!(pass_receipt_source::replay(&receipt).unwrap(), parent.evidence());
    assert!(!child.journal_path().exists());
}

fn imported()->(tempfile::TempDir,Store,PathBuf){let root=tempfile::tempdir().unwrap();let source=root.path().join("source");std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"festivalclaim":{"do_festival":false,"do_holiday":true,"do_hook":false,"dry_run":false,"unknown":{"zero":0,"empty":[],"off":false}},"festival":{"max_claim":0,"hidden":false},"actclaim":{"free_pyramid":false,"self_select_choices":{},"opaque":[]},"hangji":{"idle_headroom":0}})).unwrap()).unwrap();
    let store=Store::new(root.path().join("settings.protected"));store.import_folder(None,&source).unwrap();let source=source.canonicalize().unwrap();(root,store,source)}
#[test]
fn festivalclaim_original_capture_preserves_physical_complete_child_rows(){let(_root,store,source)=imported();let saved=store.snapshot().unwrap();let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    assert_eq!(original.tasks()["festival"]["hidden"],false);assert_eq!(original.tasks()["festival"]["max_claim"],0);assert_eq!(original.tasks()["actclaim"]["opaque"],json!([]));assert_eq!(original.options()["unknown"],json!({"zero":0,"empty":[],"off":false}));
    let options=crate::festivalclaim::Options::parse(original.options(),original.tasks()).unwrap();assert!(options.writes());assert!(!options.festival);assert!(!options.hook);assert_eq!(options.idle_headroom().unwrap(),0);original.current().unwrap();}
#[test]
fn festivalclaim_save_false_preserves_unknowns_and_original_source_bytes(){let(_root,store,source)=imported();let path=source.join("task_params.json");let before=std::fs::read(&path).unwrap();let saved=store.snapshot().unwrap();
    let changed=store.save_task(saved.revision.as_deref(),"festivalclaim",json!({"do_holiday":false,"dry_run":true})).unwrap();assert_eq!(std::fs::read(&path).unwrap(),before);
    let original=Original::capture(&store,changed.revision.as_deref(),Some(&source)).unwrap();assert_eq!(original.options()["do_holiday"],false);assert_eq!(original.options()["unknown"]["zero"],0);assert_eq!(original.tasks()["hangji"]["idle_headroom"],0);
    assert!(store.save_task(changed.revision.as_deref(),"festivalclaim",json!({"do_holiday":0})).is_err());}
#[test]
fn festivalclaim_physical_same_bytes_source_replace_refuses_new_sender_but_keeps_original_result(){let(_root,store,source)=imported();let saved=store.snapshot().unwrap();let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    let path=source.join("task_params.json");let raw=std::fs::read(&path).unwrap();std::fs::remove_file(&path).unwrap();std::fs::write(&path,&raw).unwrap();assert!(original.current().is_err());original.original().unwrap();assert_eq!(std::fs::read(path).unwrap(),raw);}
#[test]
fn festivalclaim_source_switch_lock_holds_original_raw_rows_until_last_stage_result(){let(_root,store,source)=imported();let saved=store.snapshot().unwrap();let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();let lease=original.mutation_lease().unwrap();
    assert!(store.save_task(saved.revision.as_deref(),"festivalclaim",json!({"do_hook":true})).is_err());lease.current().unwrap();original.current().unwrap();drop(lease);
    assert!(store.save_task(saved.revision.as_deref(),"festivalclaim",json!({"do_hook":true})).is_ok());}

#[test]
fn festivalclaim_workspace_aggregate_retains_owner_and_replays_only_its_saved_source(){
    let root=tempfile::tempdir().unwrap();
    let store=Store::new(root.path().join("settings.protected"));
    let initial=store.create_local_workspace(None).unwrap();
    let saved=store.save_task(initial.revision.as_deref(),"festivalclaim",
        json!({"do_festival":false,"do_holiday":true,"do_hook":false,"dry_run":false})).unwrap();
    let source=store.local_workspace_path().unwrap();
    let original=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    assert!(original.is_local_workspace());
    let snapshot=original.pass_receipt_snapshot().unwrap();
    assert_eq!(snapshot["body"]["entry"],"festivalclaim");
    assert_eq!(pass_receipt_source::replay(&snapshot).unwrap(),original.evidence());
    for selection in [None,Some(json!([993059]))]{
        let mut altered=snapshot.clone();
        if let Some(selection)=selection{altered["body"]["activity_selection"]=selection;}
        else{altered["body"].as_object_mut().unwrap().remove("entry");}
        altered["body_sha256"]=json!(digest(&serde_json::to_vec(&altered["body"]).unwrap()));
        assert!(pass_receipt_source::replay(&altered).is_err());
    }
    let lock=source.join("unattended.lock");
    fs::rename(&lock,source.join("previous.lock")).unwrap();
    assert!(original.current().is_err());
    assert!(Original::capture(&store,saved.revision.as_deref(),Some(&source)).is_err());
    assert!(!lock.exists());
    assert_eq!(pass_receipt_source::replay(&snapshot).unwrap(),original.evidence());
}

#[test]
fn pyramid_composite_shared_capture_requires_exact_physical_files_and_child_options(){
    let(root,store,source)=imported();let saved=store.snapshot().unwrap();
    let parent=Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    let child=super::super::pyramid::Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
    parent.require_pyramid_capture(&child).unwrap();parent.current().unwrap();
    let other=Store::new(root.path().join("other-settings.protected"));
    let other_saved=other.import_folder(None,&source).unwrap();
    let foreign=super::super::pyramid::Original::capture(&other,other_saved.revision.as_deref(),Some(&source)).unwrap();
    assert!(parent.require_pyramid_capture(&foreign).is_err(),"equal options never substitute physical settings custody");
    let params=source.join("task_params.json");let raw=std::fs::read(&params).unwrap();
    std::fs::rename(&params,source.join("original-task-params.json")).unwrap();std::fs::write(&params,&raw).unwrap();
    // Historical equality is not freshness: the actual shared parent bracket
    // must still refuse equal bytes from a new source FileID.
    parent.require_pyramid_capture(&child).unwrap();assert!(parent.current().is_err());
    assert_eq!(std::fs::read(&params).unwrap(),raw);
}
