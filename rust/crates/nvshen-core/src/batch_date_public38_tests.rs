mod date_public38_tests {
use super::*;
use serde_json::{json, Value};

#[test]
fn public_date38_batch_accepts_original_dry_zero_and_ordered_rows_for_all_twelve_accounts() {
    for row in [
        json!({"times":0,"dry_run":false,"skip":false}),
        json!({"tiers":[],"dry_run":false}),
        json!({"tiers":[{"plot":103,"times":2,"enabled":false}]}),
        json!({"partner":0,"dry_run":true,"skip":false,"tiers":[
            {"id":"first","plot":104,"times":1,"dia":200},
            {"id":"second","plot":103,"times":2,"dia":200},
        ]}),
    ] {
        let (source,destination,_store,_saved,mut request) =
            imported_request(json!({"date":row}),12,Mode::Tasks);
        request.keys=vec!["resources".into(),"date".into()];
        let before=std::fs::read(source.path().join("task_params.json")).unwrap();
        let protected=std::fs::read(destination.path().join("settings.protected")).unwrap();
        assert!(request.validate().is_ok());
        assert_eq!(request.accounts.len(),12);
        assert_eq!(std::fs::read(source.path().join("task_params.json")).unwrap(),before);
        assert_eq!(std::fs::read(destination.path().join("settings.protected")).unwrap(),protected);
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
        assert!(!destination.path().join("run-history-v1.sqlite3").exists());
    }
}

#[test]
fn public_date38_batch_refuses_invalid_rows_and_later_account_unknown_before_any_driver() {
    for row in [Value::Null,json!({"times":true}),json!({"times":11}),json!({"dry_run":1}),
        json!({"tiers":[{"plot":999,"times":1}]}),json!({"partner":42})] {
        let (_source,destination,_store,_saved,mut request) =
            imported_request(json!({"date":row}),12,Mode::Tasks);
        request.keys=vec!["resources".into(),"date".into()];
        rejected_before_factory(request);
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
        assert!(!destination.path().join("run-history-v1.sqlite3").exists());
    }
    let (source,destination,_store,_saved,mut request) =
        imported_request(json!({"date":{"times":1,"dry_run":false}}),12,Mode::Tasks);
    request.keys=vec!["resources".into(),"date".into()];
    let (_,last)=request.accounts.last().unwrap();
    let role=last.binding.as_ref().unwrap();
    let identity=crate::spending::identity(&last.account,last.channel.id(),role.rid,&role.server_id).unwrap();
    let bytes=serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(&identity):{
        "daily_state":"done","daily_blocked":{"date":"last account remains unresolved"},
    }}})).unwrap();
    std::fs::write(source.path().join("unattended.json"),&bytes).unwrap();
    rejected_before_factory(request);
    assert_eq!(std::fs::read(source.path().join("unattended.json")).unwrap(),bytes);
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
}

#[test]
fn public_date38_batch_keeps_duplicate_unsupported_missing_source_and_stale_revision_boundaries() {
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["date","crossarena","guildrace","guildwar","recruit"] {
        let (_source,destination,_store,_saved,mut request) =
            imported_request(json!({"date":{"times":1,"dry_run":false}}),12,Mode::Tasks);
        request.keys=vec!["resources".into(),"date".into(),key.into()];
        rejected_before_factory(request);
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    }
    let folder=tempfile::tempdir().unwrap();
    let store=crate::settings::Store::new(folder.path().join("settings.protected"));
    store.save_task(None,"date",json!({"times":1,"dry_run":false})).unwrap();
    let mut request=request(folder.path(),12,Mode::Tasks);
    request.keys=vec!["date".into()];
    rejected_before_factory(request);
    for drift in ["source","revision"] {
        let (source,destination,store,saved,mut request) =
            imported_request(json!({"date":{"times":1,"dry_run":false}}),12,Mode::Tasks);
        request.keys=vec!["date".into()];
        if drift=="source" {
            std::fs::write(source.path().join("task_params.json"),b"{}").unwrap();
        } else {
            store.save_task(saved.revision.as_deref(),"date",json!({"times":0})).unwrap();
        }
        rejected_before_factory(request);
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    }
}
}
