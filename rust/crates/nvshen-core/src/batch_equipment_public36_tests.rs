mod equipment_public36_tests {
use super::*;
use serde_json::{json, Value};

fn assert_unwritten(source: &std::path::Path, destination: &std::path::Path) {
    for name in ["diamond_spending.sqlite3","unattended.lock"] {
        assert!(!source.join(name).exists());
    }
    for name in ["free-rewards-v1.sqlite3","run-history-v1.sqlite3"] {
        assert!(!destination.join(name).exists());
    }
}

#[test]
fn public_equipment_batch_accepts_original_preview_zero_and_one_daily_without_generic_options() {
    for row in [
        json!({}),
        json!({"num":0,"base_id":99999,"dry_run":false}),
        json!({"times":0,"one_key":false,"dry_run":false}),
        json!({"base_id":40302,"num":1,"times":1,"dry_run":false,"daily_only":true,"one_key":false}),
    ] {
        let (source,destination,_store,_saved,mut plan)=imported_request(
            json!({"equipmake":row,"tower":{"times":0}}),12,Mode::Tasks,
        );
        plan.keys=vec!["resources".into(),"equipmake".into(),"tower".into()];
        let raw=std::fs::read(source.path().join("task_params.json")).unwrap();
        let protected=std::fs::read(destination.path().join("settings.protected")).unwrap();
        let selected=plan.selected_economic().unwrap();
        let original=plan.admission.server_selected_equipment_daily_options(&selected).unwrap();
        assert_eq!(original.raw(),Some(&row));
        assert!(plan.validate().is_ok());
        assert_eq!(plan.accounts.len(),12);
        assert_eq!(std::fs::read(source.path().join("task_params.json")).unwrap(),raw);
        assert_eq!(std::fs::read(destination.path().join("settings.protected")).unwrap(),protected);
        assert_unwritten(source.path(),destination.path());
    }
}

#[test]
fn public_equipment_batch_refuses_invalid_daily_modes_and_source_drift_before_any_driver() {
    for row in [
        Value::Null,json!({"num":2}),json!({"times":2}),json!({"one_key":true}),
        json!({"daily_only":false}),json!({"daily_only":null}),json!({"base_id":40103}),
    ] {
        let (source,destination,_store,_saved,mut plan)=imported_request(
            json!({"equipmake":row}),12,Mode::Tasks,
        );
        plan.keys=vec!["resources".into(),"equipmake".into()];
        rejected_before_factory(plan);
        assert_unwritten(source.path(),destination.path());
    }
    for change in ["source","revision"] {
        let (source,destination,store,saved,mut plan)=imported_request(
            json!({"equipmake":{"dry_run":false}}),12,Mode::Tasks,
        );
        plan.keys=vec!["resources".into(),"equipmake".into()];
        if change=="source" {
            std::fs::write(source.path().join("task_params.json"),b"{}").unwrap();
        } else {
            store.save_task(saved.revision.as_deref(),"equipmake",json!({"dry_run":true})).unwrap();
        }
        rejected_before_factory(plan);
        assert_unwritten(source.path(),destination.path());
    }
}

#[test]
fn public_equipment_batch_refuses_missing_original_source_duplicates_and_unmigrated_siblings() {
    for key in ["fx_equip","fx_guilddonate","fx_tower","recruit","equipmake"] {
        let (source,destination,_store,_saved,mut plan)=imported_request(
            json!({"equipmake":{"dry_run":false}}),12,Mode::Tasks,
        );
        plan.keys=vec!["resources".into(),"equipmake".into(),key.into()];
        rejected_before_factory(plan);
        assert_unwritten(source.path(),destination.path());
    }
    let folder=tempfile::tempdir().unwrap();
    {
        let (source,destination,_store,_saved,mut plan)=imported_request(
            json!({"equipmake":{"dry_run":false},"dailytask":{
                "dry_run":true,"only_ready":false,"stop_at":0
            }}),12,Mode::Tasks,
        );
        plan.keys=vec!["resources".into(),"equipmake".into(),"dailytask".into()];
        assert!(plan.validate().is_ok());
        assert_unwritten(source.path(),destination.path());
    }
    let store=crate::settings::Store::new(folder.path().join("settings.protected"));
    store.save_task(None,"equipmake",json!({"dry_run":false})).unwrap();
    let mut plan=request(folder.path(),12,Mode::Tasks);
    plan.keys=vec!["resources".into(),"equipmake".into()];
    rejected_before_factory(plan);
    assert_unwritten(folder.path(),folder.path());
}
}
