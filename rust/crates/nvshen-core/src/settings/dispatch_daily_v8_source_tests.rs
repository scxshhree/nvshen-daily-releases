use super::*;
use crate::daily_complete::profile::Profile;

fn derived(input:&Fixture)->Profile{
    let current=input.store.snapshot().unwrap();
    let params=decode(read(&input.store.path).unwrap().as_deref().map(Vec::as_slice)).unwrap().params;
    let care=crate::care::for_identity(&current.care,binding().identity()).unwrap();
    Profile::caretaker(&serde_json::to_value(params).unwrap(),&care,&[],Some(&["dispatch".into(),"hangji".into()]),false).unwrap()
}
#[test]
fn complete_daily_dispatch_source_capture_and_receipt_replay_keep_all_old_entries_separate(){
    let input=fixture(json!({"max_orders":2,"refresh_max":3,"dry_run":true,"opaque":[false,0,[]]}));
    let original=input.original().unwrap();let profile=derived(&input);
    let plan=original.complete_daily_plan_v8(binding(),&profile).unwrap();
    let snapshot=original.receipt_snapshot().unwrap();
    let replay=crate::dispatch_plan::receipt_replay::replay_saved(&snapshot,&plan.evidence()).unwrap();
    assert_eq!(replay,plan);assert_eq!(replay.entry(),Entry::CompleteDailyV8);
    assert_eq!(replay.remaining().assignments(),100);assert_eq!(replay.remaining().refreshes(),1000);
    assert!(!replay.options().dry);assert_eq!(replay.original_row(),profile.original().get("dispatch"));
    let manual=original.plan(binding(),Entry::Manual,None).unwrap();
    assert!(manual.options().dry);assert!(manual.evidence().get("completeDailyProfile").is_none());
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot,&manual.evidence()).unwrap(),manual);
    let maintenance=original.maintenance_plan(binding()).unwrap();
    assert_eq!(maintenance.entry(),Entry::Maintenance);
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot,&maintenance.evidence()).unwrap(),maintenance);
    let progress=json!({"finish":0,"progress":[{"value":1,"target":3}]});
    let daily=original.plan(binding(),Entry::Daily,Some(&progress)).unwrap();
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot,&daily.evidence()).unwrap(),daily);
    input.no_side_effects();
}
#[test]
fn complete_daily_dispatch_receipt_refuses_changed_profile_mode_source_and_historical_reservation(){
    let input=fixture(json!({"max_orders":1}));let original=input.original().unwrap();
    let plan=original.complete_daily_plan_v8(binding(),&derived(&input)).unwrap();
    let snapshot=original.receipt_snapshot().unwrap();
    for fault in ["missing-profile","options","old-daily-counter","entry","caretaker","source"]{
        let mut settings=snapshot.clone();let mut evidence=plan.evidence();
        match fault{
            "missing-profile"=>{evidence.as_object_mut().unwrap().remove("completeDailyProfile");},
            "options"=>evidence["completeDailyProfile"]["params"]["dispatch"]["options"]["max_orders"]=json!(2),
            "old-daily-counter"=>evidence["daily"]=json!({"finish":0,"progress":[{"value":0,"target":3}]}),
            "entry"=>evidence["entry"]=json!("Maintenance"),
            "caretaker"=>evidence["caretakerReservation"]=json!({"forged":true}),
            "source"=>settings["originalRow"]["max_orders"]=json!(0),
            _=>unreachable!(),
        }
        assert!(crate::dispatch_plan::receipt_replay::replay_saved(&settings,&evidence).is_err(),"{fault}");
    }
    input.no_side_effects();
}
#[test]
fn complete_daily_dispatch_current_source_change_stops_new_capture_and_retained_capture(){
    let input=fixture(json!({"max_orders":0,"refresh_max":0}));let original=input.original().unwrap();
    let profile=derived(&input);let frozen=original.complete_daily_plan_v8(binding(),&profile).unwrap();
    let snapshot=original.receipt_snapshot().unwrap();
    append_space(&input.source.path().join("task_params.json"));
    assert!(original.complete_daily_plan_v8(binding(),&profile).is_err());
    assert!(original.retained_complete_daily_plan_v8(binding(),&profile).is_err());
    // Stored semantic history is verified from its own complete captured bytes.
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot,&frozen.evidence()).unwrap(),frozen);
    input.no_side_effects();
}

#[test]
fn manual_daily_dispatch_replays_choice_without_borrowing_caretaker_reservation() {
    let input = fixture(json!({"max_orders":2,"refresh_max":3,"dry_run":true,
        "pick_mode":"ignored-in-maintenance","opaque":[false,0,null]}));
    let original = input.original().unwrap();
    let snapshot = original.receipt_snapshot().unwrap();
    let mut prior = None;
    for refresh in [false, true] {
        let plan = original.manual_daily_plan(binding(), refresh).unwrap();
        assert_eq!(plan.entry(), Entry::ManualDaily);
        assert_eq!(plan.mode(), crate::dispatch_plan::Mode::Maintenance);
        assert_eq!(plan.remaining().assignments(), 100);
        assert_eq!(plan.remaining().refreshes(), 1000);
        assert_eq!(plan.options().unlimited, true);
        assert_eq!(plan.paid_refresh_allowed(), refresh);
        assert_eq!(plan.effective_minimum(), 2);
        assert!(!plan.options().dry);
        assert!(plan.phases().claim && plan.phases().assign && plan.phases().maintenance_idle);
        assert!(!plan.phases().prepare_idle);
        assert_eq!(plan.evidence()["manualDailyRefreshDiamonds"], refresh);
        assert!(plan.evidence().get("caretakerReservation").is_none());
        assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot, &plan.evidence()).unwrap(), plan);
        if let Some(prior) = prior.replace(plan.remaining()) {
            assert!(!plan.owns_remaining(&prior));
        }
        for (key, value) in [
            ("manualDailyRefreshDiamonds", json!(!refresh)),
            ("daily", json!({"finish":2})),
            ("entry", json!("Maintenance")),
        ] {
            let mut altered = plan.evidence();
            altered[key] = value;
            assert!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot, &altered).is_err());
        }
    }
    input.no_side_effects();
}

#[test]
fn manual_daily_dispatch_zero_stays_zero_and_stale_settings_do_not_admit_work() {
    let input = fixture(json!({"max_orders":0,"refresh_max":0,"claim_first":false}));
    let original = input.original().unwrap();
    let plan = original.manual_daily_plan(binding(), true).unwrap();
    assert_eq!(plan.remaining().assignments(), 0);
    assert_eq!(plan.remaining().refreshes(), 0);
    assert!(!plan.phases().claim && !plan.phases().assign && !plan.phases().refresh);
    assert!(plan.phases().maintenance_idle);
    let snapshot = original.receipt_snapshot().unwrap();
    append_space(&input.source.path().join("task_params.json"));
    assert!(original.manual_daily_plan(binding(), true).is_err());
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot, &plan.evidence()).unwrap(), plan);
    input.no_side_effects();
}
