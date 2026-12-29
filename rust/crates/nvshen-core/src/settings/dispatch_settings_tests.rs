use super::*;
use crate::dispatch_plan::{Entry, RoleBinding};

struct Fixture {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: Store,
    revision: String,
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

fn imported(params: Option<Value>, caretaker: Option<Value>) -> Fixture {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    if let Some(params) = params {
        write_json(&source.path().join("task_params.json"), &params);
    }
    if let Some(caretaker) = caretaker {
        write_json(
            &source.path().join("unattended_settings.json"),
            &caretaker,
        );
    }
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    Fixture {
        source,
        destination,
        store,
        revision: saved.revision.unwrap(),
    }
}

fn fixture(row: Value) -> Fixture {
    imported(Some(json!({"dispatch":row})), Some(care::defaults()))
}

#[test]
fn dispatch_partial_import_retains_order_parameters_and_existing_receipt_replay() {
    let row = json!({"max_orders":0,"auto_refresh":false,"stop_on_coin":true,
        "task_ids":[10205],"opaque":{"keep":[false,0,null]}});
    let mut caretaker = care::defaults();
    caretaker["dispatch"]["max_orders"] = json!(2);
    let input = imported(Some(json!({"dispatch":row})), Some(caretaker));
    let initial = input.original().unwrap();
    let old_plan = manual(&initial).unwrap();
    let old_receipt = initial.receipt_snapshot().unwrap();

    let second = tempfile::tempdir().unwrap();
    write_json(&second.path().join("gui_state.json"), &json!({"checked":["dispatch"]}));
    let saved = input.store.import_folder(Some(&input.revision), second.path()).unwrap();
    let source = second.path().canonicalize().unwrap();
    let revision = saved.revision.as_deref();
    let current = Original::capture_at_load(&input.store, revision, Some(&source)).unwrap();
    let plan = manual(&current).unwrap();
    assert_eq!(plan.options().maximum, 0);
    assert_eq!(plan.original_row(), Some(&row));
    assert!(!plan.paid_refresh_allowed());
    assert_eq!(current.maintenance_plan(binding()).unwrap().care().maximum, 2);
    let execution = crate::economic_callers::ExecutionAdmission::load(
        &input.store, revision, &input.destination.path().join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let role = crate::login::gateway::Role {
        rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80,
    };
    execution.preflight_dispatch_read("fixture", "gjx", &role, Entry::Manual)
        .unwrap().public_preflight().unwrap();
    let receipt = current.receipt_snapshot().unwrap();
    assert_eq!(receipt["kind"], PARTIAL_CAPTURE);
    assert_eq!(receipt["rawSources"], json!({"task_params.json":null,"unattended_settings.json":null}));
    assert_eq!(receipt["wholeArchive"]["task_params.json"]["dispatch"], row);
    for (receipt, plan) in [(&old_receipt, &old_plan), (&receipt, &plan)] {
        assert_eq!(&crate::dispatch_plan::receipt_replay::replay_saved(receipt, &plan.evidence()).unwrap(), plan);
    }
    let mut mislabeled = receipt;
    mislabeled["kind"] = json!(LEGACY_CAPTURE);
    assert!(crate::dispatch_plan::receipt_replay::replay_saved(&mislabeled, &plan.evidence()).is_err());

    let edited = input.store.save_task(revision, "dispatch", json!({"quality_min":4})).unwrap();
    assert!(current.recheck().is_err());
    let revision = edited.revision.as_deref();
    let current = Original::capture_at_load(&input.store, revision, Some(&source)).unwrap();
    let plan = manual(&current).unwrap();
    assert_eq!(plan.options().minimum, 4);
    assert_eq!(plan.original_row(), Some(&row));
    let edited_receipt = current.receipt_snapshot().unwrap();
    assert_eq!(edited_receipt["kind"], PARTIAL_SAVED_CAPTURE);
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&edited_receipt, &plan.evidence()).unwrap(), plan);

    let mut caretaker = care::defaults();
    caretaker["dispatch"]["max_orders"] = json!(1);
    let edited_care = input.store.save_care(revision, None, caretaker).unwrap();
    let gui_only = tempfile::tempdir().unwrap();
    write_json(&gui_only.path().join("gui_state.json"), &json!({"checked":["dispatch"],"concurrency":3}));
    let saved = input.store.import_folder(edited_care.revision.as_deref(), gui_only.path()).unwrap();
    let source = gui_only.path().canonicalize().unwrap();
    let revision = saved.revision.as_deref();
    let current = Original::capture_at_load(&input.store, revision, Some(&source)).unwrap();
    assert_eq!(manual(&current).unwrap().options().minimum, 4);
    assert_eq!(current.maintenance_plan(binding()).unwrap().care().maximum, 1);

    assert!(SOURCE_NAMES.iter().all(|name| !source.join(name).exists()));
    fs::copy(input.source_path().join("task_params.json"), source.join("task_params.json")).unwrap();
    assert!(current.recheck().is_err());
    assert!(Original::capture_at_load(&input.store, revision, Some(&source)).is_err());
    assert!(!source.join("unattended.lock").exists());
    assert!(!source.join("diamond_spending.sqlite3").exists());
    input.no_side_effects();
}

#[test]
fn dispatch_partial_import_prefers_current_recipe_and_rejects_equal_file_replacement() {
    let mut caretaker = care::defaults();
    caretaker["dispatch"]["max_orders"] = json!(2);
    let input = imported(Some(json!({"dispatch":{"max_orders":1}})), Some(caretaker));
    let second = tempfile::tempdir().unwrap();
    let params = json!({"dispatch":{"max_orders":0,"stop_on_coin":true}});
    write_json(&second.path().join("task_params.json"), &params);
    let saved = input.store.import_folder(Some(&input.revision), second.path()).unwrap();
    let source = second.path().canonicalize().unwrap();
    let revision = saved.revision.as_deref();
    let current = Original::capture_at_load(&input.store, revision, Some(&source)).unwrap();
    assert_eq!(manual(&current).unwrap().options().maximum, 0);
    let plan = current.maintenance_plan(binding()).unwrap();
    assert_eq!(plan.care().maximum, 100);
    assert!(!plan.paid_refresh_allowed());
    assert!(input.store.dispatch_editor_fields(revision).is_ok());
    let receipt = current.receipt_snapshot().unwrap();
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&receipt, &plan.evidence()).unwrap(), plan);

    let path = source.join("task_params.json");
    fs::rename(&path, source.join("retained-original.json")).unwrap();
    write_json(&path, &params);
    assert!(current.recheck().is_err());
    assert!(Original::capture_at_load(&input.store, revision, Some(&source)).is_err());
    assert!(!source.join("unattended_settings.json").exists());
    input.no_side_effects();
}

#[test]
fn dispatch_care_only_import_keeps_saved_edits_and_free_refresh_without_paid_receipts() {
    use crate::dispatch_execute::{tests::Fixture as NativeRead, ActionKind, Draft, Next};
    use crate::economic_callers::ExecutionAdmission;

    let input = fixture(json!({"max_orders":1,"auto_refresh":true,"stop_on_coin":false}));
    let edited = input.store.save_task(Some(&input.revision), "dispatch", json!({"quality_min":4})).unwrap();
    let original_care_path = input.source_path().join("unattended_settings.json");
    let original_care = fs::read(&original_care_path).unwrap();
    let second = tempfile::tempdir().unwrap();
    let mut incoming = care::defaults();
    incoming.as_object_mut().unwrap().remove("monitor");
    assert_eq!(care::validate(&incoming).unwrap(), edited.care);
    let incoming_path = second.path().join("unattended_settings.json");
    write_json(&incoming_path, &incoming);
    let partial = input.store.import_folder(edited.revision.as_deref(), second.path()).unwrap();
    assert_eq!(partial.care, edited.care);
    let journal = input.destination.path().join("free-rewards-v1.sqlite3");
    let normal = NativeRead::refresh(2);
    let free = NativeRead::refresh(0);
    let role = normal.context.role();
    let execution = ExecutionAdmission::load(&input.store, partial.revision.as_deref(), &journal).unwrap();
    let saved = execution.saved_dispatch_manual("account", "gjx", role).unwrap();
    assert_eq!(saved.plan().options().minimum, 4);
    let source = second.path().canonicalize().unwrap();
    let settings = Original::capture_at_load(&input.store, partial.revision.as_deref(), Some(&source)).unwrap();
    let plan = manual(&settings).unwrap();
    let evidence = settings.receipt_snapshot().unwrap();
    assert_eq!(evidence["kind"], PARTIAL_SAVED_CAPTURE);
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&evidence, &plan.evidence()).unwrap(), plan);
    let draft = |saved: &crate::economic_callers::dispatch_plan::SavedDispatchPlan,
                 native: &NativeRead, tickets: u32| {
        let plan = saved.plan();
        match Draft::next(plan, &plan.remaining(), &native.context, &native.rules, tickets).unwrap() {
            Next::Action(action) => action,
            _ => panic!("Expected the unchanged saved recipe's refresh draft"),
        }
    };
    for (native, tickets, kind) in [
        (&free, 0, ActionKind::FreeRefresh),
        (&normal, 1, ActionKind::TicketRefresh),
    ] {
        let action = draft(&saved, native, tickets);
        assert_eq!(action.kind(), kind);
        saved.receipt_selection(&action).unwrap();
    }
    let paid = draft(&saved, &normal, 0);
    assert_eq!(paid.kind(), ActionKind::DiamondRefresh30);
    assert!(saved.receipt_selection(&paid).is_err());
    assert!(!second.path().join("diamond_spending.sqlite3").exists());
    assert!(!journal.exists());

    let returned = input.store.import_folder(partial.revision.as_deref(), &input.source_path()).unwrap();
    let execution = ExecutionAdmission::load(&input.store, returned.revision.as_deref(), &journal).unwrap();
    let saved = execution.saved_dispatch_manual("account", "gjx", role).unwrap();
    saved.receipt_selection(&draft(&saved, &normal, 0)).unwrap();
    assert_eq!(fs::read(original_care_path).unwrap(), original_care);
    assert_eq!(fs::read(incoming_path).unwrap(), serde_json::to_vec(&incoming).unwrap());
    input.no_side_effects();
}

impl Fixture {
    fn source_path(&self) -> PathBuf {
        self.source.path().canonicalize().unwrap()
    }

    fn original(&self) -> Result<Original> {
        Original::capture_at_load(
            &self.store,
            Some(&self.revision),
            Some(&self.source_path()),
        )
    }

    fn replace(&mut self, change: impl FnOnce(&mut Document)) {
        let saved = self
            .store
            .update(Some(&self.revision), |document| {
                change(document);
                Ok(())
            })
            .unwrap();
        self.revision = saved.revision.unwrap();
    }

    fn no_side_effects(&self) {
        for name in [
            "unattended.lock",
            "diamond_spending.sqlite3",
            "free-rewards-v1.sqlite3",
        ] {
            assert!(!self.source.path().join(name).exists(), "{name}");
        }
        for name in [
            "free-rewards-v1.sqlite3",
            "run-history-v1.sqlite3",
        ] {
            assert!(!self.destination.path().join(name).exists(), "{name}");
        }
    }
}

fn binding() -> RoleBinding {
    RoleBinding::new("fixture", "gjx", 7, "ns_300").unwrap()
}

fn manual(original: &Original) -> Result<Plan> {
    original.plan(binding(), Entry::Manual, None)
}

#[test]
fn workspace_dispatch_replays_saved_options_and_bound_actchain_headroom() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.save_task(None, "dispatch", json!({
        "max_orders": 2, "quality_min": 4, "auto_refresh": false,
    })).unwrap();
    let saved = store.create_local_workspace(saved.revision.as_deref()).unwrap();
    let source = store.local_workspace_path().unwrap();
    let protected = fs::read(&store.path).unwrap();
    let original = Original::capture_at_load(&store, saved.revision.as_deref(), Some(&source)).unwrap();
    let plan = original.plan(binding(), Entry::Daily, Some(&json!({
        "finish": 0, "progress": [{"value": 1, "target": 2}],
    }))).unwrap().with_actchain_headroom(5000).unwrap();
    assert_eq!(plan.options().minimum, 4);
    assert_eq!(plan.options().idle_headroom, 5000);
    assert_eq!(plan.remaining().assignments(), 1);
    assert!(!plan.paid_refresh_allowed());
    let snapshot = original.receipt_snapshot().unwrap();
    assert_eq!(snapshot["kind"], LOCAL_CAPTURE);
    assert_eq!(snapshot["wholeArchive"], json!({}));
    assert_eq!(snapshot["rawSources"], json!({"task_params.json":null,"unattended_settings.json":null}));
    assert!(snapshot["originalRow"].is_null());
    assert_eq!(snapshot["protectedRowIsImporterDefault"], false);
    assert_eq!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot, &plan.evidence()).unwrap(), plan);
    let mut forged = plan.evidence();
    forged["actchainHangjiHeadroom"] = json!(5001);
    forged["options"]["idle_headroom"] = json!(5001);
    assert!(crate::dispatch_plan::receipt_replay::replay_saved(&snapshot, &forged).is_err());
    assert_eq!(fs::read(&store.path).unwrap(), protected);
    assert!(SOURCE_NAMES.iter().all(|name| !source.join(name).exists()));
}

#[test]
fn workspace_dispatch_missing_or_replaced_owner_is_not_recreated_or_rebound() {
    use crate::legacy_admission::dispatch_claim::DispatchSourceGuard;
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.create_local_workspace(None).unwrap();
    let source = store.local_workspace_path().unwrap();
    let lock = source.join("unattended.lock");
    let original = Original::capture_at_load(&store, saved.revision.as_deref(), Some(&source)).unwrap();
    let binding = binding();
    let guard = DispatchSourceGuard::acquire(&source, binding.identity(), "dispatch",
        original.workspace_origin()).unwrap();
    guard.check_task(binding.identity(), "dispatch").unwrap();
    drop(guard);
    fs::rename(&lock, source.join("old-owner.lock")).unwrap();
    assert!(DispatchSourceGuard::acquire(&source, binding.identity(), "dispatch",
        original.workspace_origin()).is_err());
    assert!(!lock.exists());
    fs::write(&lock, b"").unwrap();
    assert!(original.recheck().is_err());
    assert!(DispatchSourceGuard::acquire(&source, binding.identity(), "dispatch",
        original.workspace_origin()).is_err());
    assert_eq!(fs::read(lock).unwrap(), b"");
}

#[test]
fn dispatch117_picker_projection_and_changed_only_gui_save_feed_real_manual_order_selection(){
    use crate::{dispatch_plan::{rules::{Rules,RefreshHint},selection::{self,OwnedRoster,Decision}},free_rewards::dispatch_claim_native::State};
    let mut input=fixture(json!({"pick_mode":"auto","want_ids":[],"task_ids":[10205,999999],"block_ids":[888888],
        "stop_on_coin":false,"future":{"flag":false,"count":0}}));
    let old_revision=input.revision.clone();
    let original=fs::read(input.source.path().join("task_params.json")).unwrap();
    let displayed=input.store.dispatch_editor_fields(Some(&old_revision)).unwrap();
    assert_eq!(displayed["pick_mode"],"auto");assert_eq!(displayed["want_ids"],"");
    assert_eq!(displayed["task_ids"],"10205,999999");assert_eq!(displayed["block_ids"],"888888");
    assert_eq!(displayed["quality_min"],2);assert!(displayed.get("future").is_none());
    let rules=Rules::from_pinned(include_bytes!("../../../../bot/dispatch_cfg.json")).unwrap();
    let roster=OwnedRoster::from_current_owned(&json!({"partners":[
        {"partner_id":11,"bid":10101,"star":10,"power":100},
        {"partner_id":22,"bid":20101,"star":10,"power":200},
        {"partner_id":33,"bid":30101,"star":10,"power":300}
    ]}),&rules).unwrap();
    let state=State::parse(json!({"order_list":[
        {"order_id":1,"order_bid":10310,"status":1,"end_time":2000000000,"assign_ids":[]},
        {"order_id":2,"order_bid":10205,"status":1,"end_time":2000000000,"assign_ids":[]}],
        "free_times":2,"coin_times":3})).unwrap();
    let choose=|plan:&Plan| match selection::next(plan,&plan.remaining(),&state,&roster,&rules,20_000,0,&Default::default()).unwrap(){
        Decision::Assignment(pick)=>pick.order_bid(),other=>panic!("expected one assignment, got {other:?}")
    };
    assert_eq!(choose(&manual(&input.original().unwrap()).unwrap()),10205);
    let saved=input.store.save_task(Some(&old_revision),"dispatch",
        json!({"pick_mode":"white","want_ids":"10310,999999","auto_refresh":true,"stop_on_coin":true,"refresh_first":false})).unwrap();
    input.revision=saved.revision.unwrap();input.store=Store::new(input.store.path.clone());
    assert!(input.store.dispatch_editor_fields(Some(&old_revision)).is_err());
    let held=input.original().unwrap();
    let plan=manual(&held).unwrap();
    assert_eq!(choose(&plan),10310);
    assert_eq!(plan.options().minimum,2);assert!(plan.options().blocked.contains(&888888));
    assert!(plan.options().want.contains(&999999));assert!(plan.phases().refresh && !plan.paid_refresh_allowed());
    assert_eq!(rules.refresh_hint(0,0,0,0).unwrap(),Some(RefreshHint::Free));
    assert_eq!(rules.refresh_hint(0,2,0,1).unwrap(),Some(RefreshHint::Ticket));
    assert_eq!(rules.refresh_hint(0,2,0,0).unwrap(),Some(RefreshHint::Diamonds(30)));
    let current=held.protected_row.as_ref().unwrap();
    assert_eq!(current["task_ids"],json!([10205,999999]));assert_eq!(current["block_ids"],json!([888888]));
    assert_eq!(current["future"],json!({"flag":false,"count":0}));
    assert_eq!(fs::read(input.source.path().join("task_params.json")).unwrap(),original);
    input.no_side_effects();
}
#[test]
fn dispatch117_refuses_invalid_saved_selection_and_never_rewrites_it_or_grants_paid_refresh(){
    for row in [json!({"want_ids":[3,false]}),json!({"block_ids":"10310,bad"}),
        json!({"task_ids":" , "}),json!({"task_ids":0})] {
        let input=fixture(row);
        let original=fs::read(&input.store.path).unwrap();
        assert!(input.store.dispatch_editor_fields(Some(&input.revision)).is_err());
        assert_eq!(fs::read(&input.store.path).unwrap(),original);
        input.no_side_effects();
    }
    let input=fixture(json!({"want_ids":"0010205， 10310","quality_min":0,"stop_on_coin":true}));
    let original=fs::read(&input.store.path).unwrap();
    let draft=input.store.dispatch_editor_fields(Some(&input.revision)).unwrap();
    assert_eq!(draft["want_ids"],"0010205， 10310");assert_eq!(draft["quality_min"],0);
    for patch in [json!({"task_ids":"10310"}),json!({"want_ids":"+"}),json!({"block_ids":"-2"})] {
        assert!(input.store.save_task(Some(&input.revision),"dispatch",patch).is_err());
    }
    assert_eq!(fs::read(&input.store.path).unwrap(),original);
    input.no_side_effects();
}

fn append_space(path: &Path) {
    let mut raw = fs::read(path).unwrap();
    raw.push(b' ');
    fs::write(path, raw).unwrap();
}

#[test]
fn stonedun40_dispatch_original_and_clone_recheck_current_bytes_without_redecoding() {
    let input = fixture(json!({"max_orders":1,"opaque":{"nested":[false,0,null]}}));
    super::super::stonedun_legacy_owner::reset_decoded_documents();
    let original = input.original().unwrap();
    assert_eq!(super::super::stonedun_legacy_owner::decoded_documents(), 1);
    let cloned = original.clone();
    let evidence = original.evidence();
    let protected = fs::read(&input.store.path).unwrap();
    super::super::stonedun_legacy_owner::reset_decoded_documents();
    for _ in 0..8 {
        original.recheck().unwrap();
        cloned.recheck().unwrap();
    }
    assert_eq!(super::super::stonedun_legacy_owner::decoded_documents(), 0);
    assert_eq!(original.evidence(), evidence);
    assert_eq!(cloned.evidence(), evidence);
    assert_eq!(fs::read(&input.store.path).unwrap(), protected);
    input.no_side_effects();
}

#[test]
fn stonedun40_dispatch_no_decode_recheck_still_refuses_every_current_file_change() {
    for mode in ["revision", "protected-space", "protected-corrupt", "protected-missing",
                 "source-space", "source-missing", "source-appeared"] {
        let mut input = if mode == "source-appeared" {
            imported(Some(json!({"dispatch":{"max_orders":1}})), None)
        } else {
            fixture(json!({"max_orders":1}))
        };
        let original = input.original().unwrap();
        let cloned = original.clone();
        let evidence = original.evidence();
        match mode {
            "revision" => input.replace(|document| document.workspace.dense = !document.workspace.dense),
            "protected-space" => append_space(&input.store.path),
            "protected-corrupt" => fs::write(&input.store.path, b"invalid-protected").unwrap(),
            "protected-missing" => fs::remove_file(&input.store.path).unwrap(),
            "source-space" => append_space(&input.source.path().join("task_params.json")),
            "source-missing" => fs::remove_file(input.source.path().join("unattended_settings.json")).unwrap(),
            "source-appeared" => write_json(&input.source.path().join("unattended_settings.json"), &care::defaults()),
            _ => unreachable!(),
        }
        let protected = fs::read(&input.store.path).ok();
        let sources = SOURCE_NAMES.map(|name| fs::read(input.source.path().join(name)).ok());
        super::super::stonedun_legacy_owner::reset_decoded_documents();
        assert!(original.recheck().is_err(), "{mode}");
        assert!(cloned.recheck().is_err(), "{mode}");
        assert!(manual(&original).is_err(), "{mode}");
        assert_eq!(super::super::stonedun_legacy_owner::decoded_documents(), 0, "{mode}");
        assert_eq!(original.evidence(), evidence, "{mode}");
        assert_eq!(cloned.evidence(), evidence, "{mode}");
        assert_eq!(fs::read(&input.store.path).ok(), protected, "{mode}");
        assert_eq!(SOURCE_NAMES.map(|name| fs::read(input.source.path().join(name)).ok()), sources, "{mode}");
        input.no_side_effects();
    }
}

#[test]
fn store_capture_keeps_full_hidden_row_archive_and_caretaker() {
    let mut input = fixture(json!({
        "max_orders":0,"claim_first":false,"only_diamond":false,
        "refresh_max":0,"unlimited":false,"idle_headroom":0,
        "task_ids":[10205,999999],"opaque":{"flag":false,"limit":0,"nested":[null,7]}
    }));
    input.replace(|document| {
        document.archive.insert(
            "unrelated-original.json".into(),
            json!({"opaque":[false,0,null]}),
        );
    });
    let original = input.original().unwrap();
    let plan = manual(&original).unwrap();
    assert_eq!(plan.options().maximum, 0);
    assert_eq!(plan.options().refresh_maximum, 0);
    assert_eq!(plan.options().idle_headroom, 0);
    assert!(!plan.options().claim_first);
    assert!(!plan.options().only_diamond);
    assert!(!plan.options().unlimited);
    assert_eq!(plan.original_row().unwrap()["opaque"]["nested"], json!([null,7]));
    assert!(plan.options().legacy.contains(&999999));
    assert_eq!(original.archive["unrelated-original.json"]["opaque"], json!([false,0,null]));
    assert_eq!(original.evidence()["careDocument"], care::defaults());
    assert_eq!(plan.evidence()["archive"], original.archive_hash);
    assert_eq!(original.revision(), input.revision);
    assert!(!plan.phases().assign && !plan.phases().claim);
    input.no_side_effects();
}

#[test]
fn source_whitespace_drift_after_initial_load_is_not_rebaselined() {
    for name in SOURCE_NAMES {
        let input = fixture(json!({"max_orders":1}));
        let original = input.original().unwrap();
        let cloned = original.clone();
        let before = original.evidence();
        let protected = fs::read(&input.store.path).unwrap();
        append_space(&input.source.path().join(name));
        assert!(original.recheck().is_err(), "{name}");
        assert!(manual(&original).is_err(), "{name}");
        assert!(manual(&cloned).is_err(), "{name}");
        assert_eq!(original.evidence(), before);
        assert_eq!(cloned.evidence(), before);
        assert_eq!(fs::read(&input.store.path).unwrap(), protected);
        input.no_side_effects();
    }
}

#[test]
fn missing_source_file_and_absent_source_record_are_different() {
    let input = imported(
        Some(json!({"dispatch":{"max_orders":0,"stop_on_coin":true}})),
        None,
    );
    let original = input.original().unwrap();
    assert!(original.original_care.is_none());
    assert!(original.files["unattended_settings.json"].is_none());
    assert_eq!(manual(&original).unwrap().care().maximum, 100);
    write_json(
        &input.source.path().join("unattended_settings.json"),
        &care::defaults(),
    );
    assert!(original.recheck().is_err());
    input.no_side_effects();

    let input = fixture(json!({}));
    let original = input.original().unwrap();
    fs::remove_file(input.source.path().join("task_params.json")).unwrap();
    assert!(original.recheck().is_err());
    assert!(input.original().is_err());
    input.no_side_effects();

    let input = fixture(json!({}));
    let original = input.original().unwrap();
    for name in SOURCE_NAMES {
        fs::remove_file(input.source.path().join(name)).unwrap();
    }
    assert!(original.recheck().is_err());
    assert!(input.original().is_err());
    input.no_side_effects();
}

#[test]
fn absent_optional_row_uses_defaults_but_explicit_null_is_rejected() {
    let mut input = imported(Some(json!({"sign":{"dry_run":true}})), Some(care::defaults()));
    input.replace(|document| {
        document.params.remove("dispatch");
    });
    let original = input.original().unwrap();
    assert!(original.row.is_none());
    assert!(manual(&original).unwrap().original_row().is_none());
    assert_eq!(manual(&original).unwrap().options().maximum, 3);
    input.no_side_effects();
    for invalid in [Value::Null, json!(false), json!(0), json!("")] {
        let input = fixture(invalid);
        assert!(input.original().is_err());
        input.no_side_effects();
    }
}

#[test]
fn absent_task_params_keeps_synthesized_dispatch_separate_from_original_absence() {
    let mut input = imported(None, Some(care::defaults()));
    let synthesized = input.original().unwrap();
    assert!(synthesized.row.is_none());
    assert!(synthesized.imported_default);
    assert_eq!(synthesized.protected_row, default_document().params.get("dispatch").cloned());
    assert!(manual(&synthesized).unwrap().original_row().is_none());
    input.replace(|document| {
        document.params.remove("dispatch");
    });
    let original = input.original().unwrap();
    assert!(original.files["task_params.json"].is_none());
    assert!(manual(&original).unwrap().original_row().is_none());
    write_json(&input.source.path().join("task_params.json"), &json!({}));
    assert!(original.recheck().is_err());
    input.no_side_effects();
}

#[test]
fn matching_new_revision_still_cannot_replace_original_row_or_archive() {
    let mut input = fixture(json!({"max_orders":1,"opaque":false}));
    input.replace(|document| {
        document.params.get_mut("dispatch").unwrap()["opaque"] = json!(0);
    });
    assert!(input.original().is_err());
    input.no_side_effects();

    let mut input = imported(Some(json!({"dispatch":{}})), None);
    input.replace(|document| {
        document
            .archive
            .insert("unattended_settings.json".into(), Value::Null);
    });
    assert!(input.original().is_err());
    input.no_side_effects();

    let mut input = fixture(json!({}));
    input.replace(|document| {
        document.archive.get_mut("task_params.json").unwrap()["unrelated"] = json!(0);
    });
    assert!(input.original().is_err());
    input.no_side_effects();
}

#[test]
fn stale_protected_revision_and_byte_only_protected_drift_are_rejected() {
    let mut input = fixture(json!({"max_orders":1}));
    let original = input.original().unwrap();
    let old_revision = input.revision.clone();
    input.replace(|document| {
        document.workspace.dense = !document.workspace.dense;
    });
    assert!(Original::capture_at_load(
        &input.store,
        Some(&old_revision),
        Some(&input.source_path()),
    )
    .is_err());
    assert!(original.recheck().is_err());
    let current = input.original().unwrap();
    append_space(&input.store.path);
    assert!(current.recheck().is_err());
    input.no_side_effects();
}

#[test]
fn source_json_bom_is_retained_and_byte_rechecks_include_it() {
    let input = fixture(json!({"max_orders":0}));
    let path = input.source.path().join("task_params.json");
    let plain = fs::read(&path).unwrap();
    let mut bom = vec![0xef, 0xbb, 0xbf];
    bom.extend_from_slice(&plain);
    fs::write(&path, &bom).unwrap();
    // Reload the import before initial capture, so this exact BOM is the original.
    let saved = input
        .store
        .import_folder(Some(&input.revision), input.source.path())
        .unwrap();
    let original = Original::capture_at_load(
        &input.store,
        saved.revision.as_deref(),
        Some(&input.source_path()),
    )
    .unwrap();
    assert_eq!(
        original.files["task_params.json"].as_ref().unwrap().raw.as_slice(),
        bom.as_slice(),
    );
    assert!(manual(&original).is_ok());
    fs::write(path, plain).unwrap();
    assert!(original.recheck().is_err());
    input.no_side_effects();
}

#[test]
fn invalid_original_json_array_and_noncanonical_or_missing_directory_are_rejected() {
    for invalid in [b"{".as_slice(), b"null", b"[]", b"false"] {
        let input = fixture(json!({}));
        fs::write(input.source.path().join("task_params.json"), invalid).unwrap();
        assert!(input.original().is_err());
        input.no_side_effects();
    }
    let input = fixture(json!({}));
    let source = input.source_path();
    assert!(Original::capture_at_load(
        &input.store,
        Some(&input.revision),
        Some(&source.join("..")),
    )
    .is_err());
    let missing = input.source.path().join("absent");
    assert!(Original::capture_at_load(
        &input.store,
        Some(&input.revision),
        Some(&missing),
    )
    .is_err());
    input.no_side_effects();

    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(check_source(&file.path().canonicalize().unwrap()).is_err());
    let input = fixture(json!({}));
    let original = input.original().unwrap();
    fs::rename(
        input.source.path(),
        input.destination.path().join("moved-original"),
    )
    .unwrap();
    assert!(original.recheck().is_err());
}

#[test]
fn whole_role_profile_does_not_merge_global_paid_permissions() {
    let mut settings = care::defaults();
    let mut selected = settings.clone();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    selected["dispatch"]["unlimited"] = json!(false);
    selected["dispatch"]["cycle_gold"] = json!(0);
    selected["spending"]["reserve"] = json!(0);
    selected["spending"]["categories"]["dispatch"] = json!(0);
    selected["gem"]["target_name"] = json!("role-only");
    settings["roles"][binding().identity()] = selected.clone();
    let input = imported(Some(json!({"dispatch":{}})), Some(settings.clone()));
    let original = input.original().unwrap();
    let plan = manual(&original).unwrap();
    assert_eq!(plan.resolved_profile(), &selected);
    assert!(!plan.care().diamond_refresh && !plan.care().unlimited);
    assert_eq!(plan.care().cycle_gold, 0);
    assert_eq!(plan.spending().reserve, 0);
    assert_eq!(plan.spending().categories["dispatch"], 0);
    assert_eq!(plan.resolved_profile()["gem"]["target_name"], "role-only");
    assert_eq!(original.original_care.as_ref(), Some(&settings));
    assert_eq!(original.care_document, care::validate(&settings).unwrap());
    input.no_side_effects();
}

#[test]
fn exact_identity_includes_account_channel_rid_and_server() {
    let mut settings = care::defaults();
    let mut selected = settings.clone();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    settings["roles"][binding().identity()] = selected;
    let input = imported(Some(json!({"dispatch":{}})), Some(settings));
    let original = input.original().unwrap();
    assert!(!manual(&original).unwrap().care().diamond_refresh);
    for (account, channel, rid, server) in [
        ("other", "gjx", 7, "ns_300"),
        ("fixture", "h365", 7, "ns_300"),
        ("fixture", "gjx", 8, "ns_300"),
        ("fixture", "gjx", 7, "ns_301"),
    ] {
        let role = RoleBinding::new(account, channel, rid, server).unwrap();
        assert_eq!(
            role.identity(),
            crate::spending::identity(account, channel, rid, server).unwrap(),
        );
        assert!(original.plan(role, Entry::Manual, None).unwrap().care().diamond_refresh);
    }
    input.no_side_effects();
}

#[test]
fn import_resolution_preserves_absent_legacy_fields_without_gui_projection() {
    let mut old = care::defaults();
    old["dispatch"].as_object_mut().unwrap().remove("idle_enabled");
    old["dispatch"].as_object_mut().unwrap().remove("unlimited");
    old["spending"]["categories"].as_object_mut().unwrap().remove("stargod");
    old["spending"]["categories"].as_object_mut().unwrap().remove("quickbattle");
    let input = imported(Some(json!({"dispatch":{"max_orders":0}})), Some(old.clone()));
    let original = input.original().unwrap();
    assert_eq!(original.original_care, Some(old));
    assert_eq!(original.care_document, care::validate(original.original_care.as_ref().unwrap()).unwrap());
    let plan = manual(&original).unwrap();
    assert!(plan.care().unlimited);
    assert!(plan.care().idle_enabled);
    assert_eq!(plan.options().maximum, 0);
    input.no_side_effects();
}

#[test]
fn protected_care_cannot_be_replaced_by_matching_partial_dispatch_values() {
    let mut input = fixture(json!({}));
    input.replace(|document| {
        document.care["gem"]["target_name"] = json!("changed-outside-dispatch");
    });
    assert!(input.original().is_err());
    input.no_side_effects();
}

#[test]
fn maintenance_requires_its_saved_whole_options_and_exact_entry() {
    let settings = care::defaults();
    let row = json!({
        "maintenance":true,"options":settings["dispatch"],"gold_budget":0,
        "diamond_refresh":false,"opaque":{"preserve":[false,0]}
    });
    let input = imported(Some(json!({"dispatch":row.clone()})), Some(settings));
    let original = input.original().unwrap();
    assert!(manual(&original).is_err());
    let plan = original.plan(binding(), Entry::Maintenance, None).unwrap();
    assert_eq!(plan.original_row(), Some(&row));
    assert_eq!(plan.remaining().gold(), Some(0));
    assert!(!plan.paid_refresh_allowed());
    assert_eq!(plan.entry(), Entry::Maintenance);
    input.no_side_effects();
}

#[test]
fn maintenance_for_one_role_cannot_take_other_roles_saved_options() {
    let mut settings = care::defaults();
    let mut selected = settings.clone();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    selected["dispatch"]["max_orders"] = json!(0);
    let global = settings["dispatch"].clone();
    settings["roles"][binding().identity()] = selected;
    let input = imported(
        Some(json!({"dispatch":{"maintenance":true,"options":global}})),
        Some(settings),
    );
    let original = input.original().unwrap();
    assert!(original.plan(binding(), Entry::Maintenance, None).is_err());
    input.no_side_effects();
}

#[test]
fn daily_snapshot_and_manual_ceiling_remain_separate_under_same_origin() {
    let input = fixture(json!({"max_orders":100,"auto_refresh":false,"refresh_max":0}));
    let original = input.original().unwrap();
    let daily = json!({"finish":0,"progress":[{"value":2,"target":3}]});
    let manual = manual(&original).unwrap();
    let daily = original.plan(binding(), Entry::Daily, Some(&daily)).unwrap();
    assert_eq!(manual.options().maximum, 100);
    assert_eq!(manual.remaining().assignments(), 100);
    assert_eq!(daily.options().maximum, 100);
    assert_eq!(daily.remaining().assignments(), 1);
    assert_ne!(manual.entry(), daily.entry());
    assert!(original.plan(binding(), Entry::Maintenance, None).is_err());
    input.no_side_effects();
}

#[test]
fn ordinary_manual_maintenance_uses_whole_selected_role_with_zero_budget() {
    let mut settings = care::defaults();
    let mut selected = settings.clone();
    selected.as_object_mut().unwrap().remove("roles");
    selected["dispatch"]["diamond_refresh"] = json!(false);
    selected["dispatch"]["unlimited"] = json!(false);
    selected["dispatch"]["cycle_gold"] = json!(0);
    selected["dispatch"]["day_gold"] = json!(0);
    selected["dispatch"]["max_orders"] = json!(0);
    selected["dispatch"]["max_refresh"] = json!(0);
    selected["dispatch"]["idle_headroom"] = json!(0);
    selected["dispatch"]["idle_enabled"] = json!(true);
    selected["spending"]["reserve"] = json!(0);
    selected["spending"]["categories"]["dispatch"] = json!(0);
    selected["gem"]["target_name"] = json!("selected-only");
    settings["roles"][binding().identity()] = selected.clone();
    let row = json!({
        "max_orders":100,"stop_on_coin":false,"unlimited":true,
        "quality_min":5,"prefer":"power_desc","opaque":{"keep":[false,0,null]}
    });
    let input = imported(Some(json!({"dispatch":row.clone()})), Some(settings));
    let source = fs::read(input.source.path().join("task_params.json")).unwrap();
    let protected = fs::read(&input.store.path).unwrap();
    let original = input.original().unwrap();
    let before = original.evidence();
    let plan = original.maintenance_plan(binding()).unwrap();
    assert_eq!(plan.resolved_profile(), &selected);
    assert_eq!(plan.original_row(), Some(&row));
    assert_eq!(plan.remaining().assignments(), 0);
    assert_eq!(plan.remaining().refreshes(), 0);
    assert_eq!(plan.remaining().gold(), Some(0));
    assert!(!plan.paid_refresh_allowed());
    assert!(plan.phases().maintenance_idle);
    assert_eq!(plan.care().idle_headroom, 0);
    assert_eq!(plan.spending().reserve, 0);
    assert_eq!(plan.spending().categories["dispatch"], 0);
    assert_eq!(manual(&original).unwrap().options().maximum, 100);
    assert_eq!(original.evidence(), before);
    assert_eq!(fs::read(input.source.path().join("task_params.json")).unwrap(), source);
    assert_eq!(fs::read(&input.store.path).unwrap(), protected);
    input.no_side_effects();
}

#[test]
fn unrelated_original_task_document_keeps_its_missing_dispatch_marker() {
    for params in [json!({}), json!({"sign":{"dry_run":true,"opaque":[false,0]}})] {
        let input = imported(Some(params.clone()), Some(care::defaults()));
        let original = input.original().unwrap();
        assert!(original.row.is_none());
        assert!(original.imported_default);
        assert_eq!(original.files["task_params.json"].as_ref().unwrap().value, params);
        let manual = manual(&original).unwrap();
        let maintenance = original.maintenance_plan(binding()).unwrap();
        assert!(manual.original_row().is_none());
        assert!(maintenance.original_row().is_none());
        assert_eq!(manual.options().minimum, 0);
        assert_eq!(manual.options().maximum, 3);
        assert_eq!(maintenance.remaining().assignments(), 100);
        assert_eq!(original.evidence()["protectedRowIsImporterDefault"], true);
        append_space(&input.source.path().join("task_params.json"));
        assert!(original.recheck().is_err());
        assert!(original.maintenance_plan(binding()).is_err());
        input.no_side_effects();
    }
}

#[test]
fn absent_original_row_only_accepts_the_exact_real_importer_default() {
    for row in [
        Value::Null,
        json!({}),
        json!({"max_orders":100,"stop_on_coin":false}),
        {
            let mut row = default_document().params["dispatch"].clone();
            row["opaque"] = json!(false);
            row
        },
    ] {
        let mut input = imported(Some(json!({"sign":{}})), Some(care::defaults()));
        input.replace(|document| {
            document.params.insert("dispatch".into(), row.clone());
        });
        assert!(input.original().is_err(), "{row}");
        input.no_side_effects();
    }
}

#[test]
fn absent_row_does_not_hide_stale_source_archive_or_whole_care() {
    for failure in ["params-archive", "care-archive", "care-outside-dispatch", "source-content"] {
        let mut input = imported(Some(json!({"sign":{}})), Some(care::defaults()));
        match failure {
            "params-archive" => input.replace(|document| {
                document.archive.get_mut("task_params.json").unwrap()["new"] = json!(0);
            }),
            "care-archive" => input.replace(|document| {
                document.archive.remove("unattended_settings.json");
            }),
            "care-outside-dispatch" => input.replace(|document| {
                document.care["gem"]["target_name"] = json!("changed");
            }),
            "source-content" => write_json(
                &input.source.path().join("task_params.json"),
                &json!({"sign":{},"dispatch":null}),
            ),
            _ => unreachable!(),
        }
        assert!(input.original().is_err(), "{failure}");
        input.no_side_effects();
    }
}

#[test]
fn derived_maintenance_keeps_exact_original_provenance_after_wait() {
    for name in SOURCE_NAMES {
        let input = fixture(json!({"max_orders":0,"opaque":{"keep":false}}));
        let original = input.original().unwrap();
        let plan = original.maintenance_plan(binding()).unwrap();
        let before = original.evidence();
        let before_plan = plan.evidence();
        append_space(&input.source.path().join(name));
        assert!(original.maintenance_plan(binding()).is_err(), "{name}");
        assert!(original.clone().maintenance_plan(binding()).is_err(), "{name}");
        assert_eq!(original.evidence(), before);
        assert_eq!(plan.evidence(), before_plan);
        input.no_side_effects();
    }
}

#[test]
fn malformed_manual_rows_do_not_gain_a_route_by_selecting_maintenance() {
    for row in [
        Value::Null,
        json!(false),
        json!({"max_orders":true}),
        json!({"claim_first":null}),
        json!({"auto_speedup":true}),
        json!({"maintenance":false}),
    ] {
        let input = fixture(row);
        match input.original() {
            Ok(original) => {
                assert!(manual(&original).is_err());
                assert!(original.plan(binding(), Entry::Maintenance, None).is_err());
                assert!(original.maintenance_plan(binding()).is_err());
            }
            Err(_) => {}
        }
        input.no_side_effects();
    }
}

#[test]
fn gui20_dispatch_editor_limits_preserve_import_save_and_reopen() {
    let mut input = fixture(json!({"max_orders":100,"refresh_max":1000,"opaque":false}));
    let source = fs::read(input.source.path().join("task_params.json")).unwrap();
    let imported = input.store.snapshot().unwrap();
    assert!(imported.issues.is_empty(), "{:?}", imported.issues);
    assert_eq!(imported.params["dispatch"]["max_orders"], 100);
    assert_eq!(imported.params["dispatch"]["refresh_max"], 1000);
    let plan = manual(&input.original().unwrap()).unwrap();
    assert_eq!(plan.options().maximum, 100);
    assert_eq!(plan.options().refresh_maximum, 1000);
    let saved = input.store.save_task(Some(&input.revision), "dispatch",
        json!({"max_orders":0,"refresh_max":0})).unwrap();
    input.revision = saved.revision.unwrap();
    let saved = input.store.save_task(Some(&input.revision), "dispatch",
        json!({"max_orders":100,"refresh_max":1000})).unwrap();
    input.revision = saved.revision.unwrap();
    let reopened = Store::new(input.store.path.clone()).snapshot().unwrap();
    assert!(reopened.issues.is_empty(), "{:?}", reopened.issues);
    assert_eq!(reopened.params["dispatch"]["max_orders"], 100);
    assert_eq!(reopened.params["dispatch"]["refresh_max"], 1000);
    let before = fs::read(&input.store.path).unwrap();
    for patch in [
        json!({"max_orders":101}), json!({"max_orders":-1}),
        json!({"refresh_max":1001}), json!({"refresh_max":-1}),
    ] {
        assert!(input.store.save_task(Some(&input.revision), "dispatch", patch).is_err());
        assert_eq!(fs::read(&input.store.path).unwrap(), before);
    }
    assert_eq!(fs::read(input.source.path().join("task_params.json")).unwrap(), source);
    input.no_side_effects();
}

#[test]
fn gui20_saved_dispatch_parameters_reload_without_rewriting_legacy_source() {
    let mut input=fixture(json!({"max_orders":3,"claim_first":true,
        "auto_refresh":false,"opaque":{"keep":[false,0]}}));
    let legacy=fs::read(input.source.path().join("task_params.json")).unwrap();
    let before=input.original().unwrap();
    let saved=input.store.save_task(Some(&input.revision),"dispatch",
        json!({"max_orders":0,"claim_first":false,"auto_refresh":true,
            "unlimited":false})).unwrap();
    input.revision=saved.revision.unwrap();
    assert!(before.recheck().is_err(),"an active operation cannot adopt newly saved settings");
    let current=input.original().expect("GUI-saved dispatch parameters must be usable");
    let plan=manual(&current).unwrap();
    assert_eq!(plan.options().maximum,0);
    assert!(!plan.options().claim_first && !plan.options().unlimited);
    assert!(plan.options().auto_refresh);
    assert_eq!(plan.original_row().unwrap()["opaque"]["keep"],json!([false,0]));
    assert_eq!(fs::read(input.source.path().join("task_params.json")).unwrap(),legacy);
    let stored=current.receipt_snapshot().unwrap();
    let replay=crate::dispatch_plan::receipt_replay::replay_saved(&stored,&plan.evidence()).unwrap();
    assert_eq!(replay.evidence(),plan.evidence());
    input.no_side_effects();
}

#[test]
fn gui20_saved_caretaker_profile_and_clear_profile_are_used_on_next_invocation() {
    let mut input=fixture(json!({"max_orders":3,"opaque":false}));
    let legacy=fs::read(input.source.path().join("unattended_settings.json")).unwrap();
    let before=input.original().unwrap();
    let mut profile=care::defaults();
    profile["dispatch"]["max_orders"]=json!(0);
    profile["dispatch"]["diamond_refresh"]=json!(false);
    profile["dispatch"]["unlimited"]=json!(false);
    let saved=input.store.save_care(Some(&input.revision),Some(binding().identity()),profile).unwrap();
    input.revision=saved.revision.unwrap();
    assert!(before.recheck().is_err());
    let current=input.original().expect("saved role profile must be usable");
    let plan=current.maintenance_plan(binding()).unwrap();
    assert_eq!(plan.remaining().assignments(),0);
    assert!(!plan.care().diamond_refresh && !plan.care().unlimited);
    let evidence=current.receipt_snapshot().unwrap();
    crate::dispatch_plan::receipt_replay::replay_saved(&evidence,&plan.evidence()).unwrap();
    let saved=input.store.clear_profile(Some(&input.revision),binding().identity()).unwrap();
    input.revision=saved.revision.unwrap();
    let next=input.original().unwrap().maintenance_plan(binding()).unwrap();
    assert_eq!(next.remaining().assignments(),100);
    assert_eq!(fs::read(input.source.path().join("unattended_settings.json")).unwrap(),legacy);
    input.no_side_effects();
}

#[test]
fn gui20_saved_preset_dispatch_overlay_preserves_hidden_fields_and_source_fences() {
    let mut input=fixture(json!({"max_orders":3,"claim_first":true,"opaque":[false,0]}));
    let baseline=input.original().unwrap();
    let saved=input.store.save_task(Some(&input.revision),"dispatch",
        json!({"max_orders":1,"claim_first":false})).unwrap();
    let saved=input.store.save_preset(saved.revision.as_deref(),"GUI20".into()).unwrap();
    let key=saved.presets.iter().find(|(_,preset)|preset.name=="GUI20").unwrap().0.clone();
    let saved=input.store.save_task(saved.revision.as_deref(),"dispatch",
        json!({"max_orders":0})).unwrap();
    let saved=input.store.apply_preset(saved.revision.as_deref(),&key).unwrap();
    input.revision=saved.revision.unwrap();
    assert!(baseline.recheck().is_err());
    let current=input.original().expect("saved presets must remain executable");
    let plan=manual(&current).unwrap();
    assert_eq!(plan.options().maximum,1);
    assert!(!plan.options().claim_first);
    assert_eq!(plan.original_row().unwrap()["opaque"],json!([false,0]));
    append_space(&input.source.path().join("task_params.json"));
    assert!(current.recheck().is_err());
    write_json(&input.source.path().join("task_params.json"),
        &json!({"dispatch":{"max_orders":99,"opaque":[false,0]}}));
    assert!(input.original().is_err());
    input.no_side_effects();
}

#[test]
fn gui20_overlay_corruption_hidden_edits_and_care_drift_remain_rejected() {
    for fault in ["row","marker","archive","care","hidden","version"] {
        let mut input=fixture(json!({"max_orders":3,"opaque":{"keep":false}}));
        let saved=input.store.save_task(Some(&input.revision),"dispatch",
            json!({"max_orders":1})).unwrap();
        input.revision=saved.revision.unwrap();
        let current=input.original().unwrap();
        let stored=current.receipt_snapshot().unwrap();
        let plan=manual(&current).unwrap();
        let mut changed=stored.clone();
        match fault {
            "row"=>changed["protectedRow"]["max_orders"]=json!(99),
            "marker"=>changed["savedOverrides"]["row"]["max_orders"]=json!(99),
            "archive"=>changed["savedOverrides"]["archiveSha256"]=json!("a".repeat(64)),
            "care"=>changed["careDocument"]["dispatch"]["unlimited"]=json!(false),
            "hidden"=>{
                changed["protectedRow"]["opaque"]["keep"]=json!(true);
                changed["savedOverrides"]["row"]["opaque"]["keep"]=json!(true);
            },
            "version"=>changed["kind"]=json!("store-captured-dispatch-settings"),
            _=>unreachable!(),
        }
        assert!(crate::dispatch_plan::receipt_replay::replay_saved(&changed,&plan.evidence()).is_err(),"{fault}");
        input.replace(|document| {
            document.params.get_mut("dispatch").unwrap()["opaque"]["keep"]=json!(true);
        });
        assert!(input.original().is_err(),"{fault}");
        assert!(current.recheck().is_err());
        input.no_side_effects();
    }
}

#[path="dispatch_daily_v8_source_tests.rs"]
mod complete_daily_v8;
