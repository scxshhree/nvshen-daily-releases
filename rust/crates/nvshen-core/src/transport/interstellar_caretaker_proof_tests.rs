use super::*;
#[path="exploration_caretaker_proof_fixture.rs"]mod care_fixture;

fn source_folder(saved: Value) -> tempfile::TempDir {
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("task_params.json"), serde_json::to_vec(&json!({"interstellar":saved,"future":{"null":null,"false":false,"zero":0}})).unwrap()).unwrap();
    fs::write(source.path().join("unattended_settings.json"), serde_json::to_vec(&care_fixture::care("interstellar", 17)).unwrap()).unwrap();
    fs::write(source.path().join("unattended.lock"), b"").unwrap(); source
}
fn saved() -> Value { json!({"floors":0,"max_rounds":1,"do_fight":false,"skip_fight":false,"next_floor":false,"dry_run":true,"claim_box":true,"claim_order":false,"future":[false,0,null]}) }

#[inline(never)]
fn caretaker(f: Fixture, world: World, fault: Fault) -> std::pin::Pin<Box<dyn std::future::Future<Output=(Run, Value)>>> {
    Box::pin(caretaker_inner(f, world, fault))
}
async fn caretaker_inner(f: Fixture, mut world: World, fault: Fault) -> (Run, Value) {
    let _entry = crate::tasks::recruit_entry180_fixture::InterstellarEntry::enter(); let _reset = crate::transport::interstellar_native::HookReset;
    let Fixture { root, source, accounts, settings, authority, actor, peer, native_started } = f;
    let protected_before = fs::read(root.path().join("settings.protected")).unwrap(); let saved_before = fs::read(source.join("task_params.json")).unwrap();
    let (service, execution, http) = authority.arena315_into_service().await;
    let mut bound = care_fixture::Bound::new(root.path(), &accounts, &settings, execution, "interstellar", i64::from(world.epoch));
    service.recruit180_connected_selected_fixture(bound.selected.take().unwrap()).await.unwrap();
    let execution = bound.admission.take().unwrap(); let rid = world.rid; let mut peer = peer.unwrap(); let cancel = CancellationToken::new();
    let caller = async {
        let result = service.run_admitted_tasks(vec!["interstellar".into()], 7, rid, "ns_300".into(), execution).await;
        service.disconnect().await; result
    };
    let (batch, (), trace) = tokio::join!(Box::pin(caller), Box::pin(actor.unwrap().run()), Box::pin(serve(&mut peer, &mut world, fault, native_started, &source, &cancel)));
    assert_eq!(http.completed().0, 0);
    let state = bound.finish().ledger.value().clone(); assert!(!bound.store.snapshot().unwrap().has_pending());
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), protected_before);
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(), saved_before);
    (Run { batch, trace, root, source, accounts, settings }, state)
}

#[tokio::test]
async fn interstellar_caretaker_saved_false_zero_reaches_actual_native_writes_and_confirmed_three_floor_day() {
    let source = source_folder(saved()); let original = fs::read(source.path().join("task_params.json")).unwrap();
    let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW).await; let mut world = World::new(7); world.full_game = true;
    let (run, state) = caretaker(f, world, Fault::None).await;
    assert_eq!(result(&run).kind, Kind::Completed, "{}", result(&run).detail); assert_eq!(result(&run).done, 3); assert!(!run.trace.writes.is_empty());
    let records = parsed(&run); assert!(records.len() >= 3); assert!(records.iter().all(|row| row["state"] == "complete"));
    for row in &records {
        let receipt = &row["before"]["source"]["sourceReceipt"];
        assert_eq!(receipt["options"]["floors"], 0); assert_eq!(receipt["options"]["dry_run"], true);
        assert_eq!(row["before"]["options"]["floors"], 3); assert_eq!(row["before"]["options"]["max_rounds"], 240);
        assert_eq!(receipt["caretaker"]["task"], "interstellar"); assert!(receipt["caretaker"].get("profile").is_none());
    }
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert_eq!(state["roles"][&identity]["interstellar_state"], "done"); assert!(state["roles"][&identity]["interstellar_day"].is_string());
    assert_eq!(fs::read(source.path().join("task_params.json")).unwrap(), original);
}

#[tokio::test]
async fn interstellar_caretaker_source_replay_rejects_claimed_profile_effective_options_and_foreign_role() {
    let source = source_folder(saved()); let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW).await;
    let mut world = World::new(7); world.full_game = true; let (run, _) = caretaker(f, world, Fault::None).await;
    let record = parsed(&run).remove(0); let original = record["before"]["source"]["sourceReceipt"].clone();
    let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 160 };
    let replay = |value: &Value| crate::settings::interstellar::source_record::replay_for(value, "recruit71", "gjx", &role);
    assert_eq!(replay(&original).unwrap(), record["before"]["options"]); assert!(crate::settings::interstellar::source_record::replay(&original).is_err());
    let mut manual = original.clone(); manual.as_object_mut().unwrap().remove("caretaker");
    assert_eq!(crate::settings::interstellar::source_record::replay(&manual).unwrap(), manual["options"]);
    assert_eq!(replay(&manual).unwrap(), manual["options"]);
    for fault in 0..5 {
        let mut forged = original.clone(); match fault {
            0 => forged["options"]["floors"] = json!(3),
            1 => forged["caretaker"]["profile"] = json!({"exploration":{"enabled":true}}),
            2 => forged["caretaker"]["rid"] = json!(8),
            3 => forged["caretaker"]["identity"] = json!(crate::spending::identity("recruit71", "gjx", 8, "ns_300").unwrap()),
            _ => { let mut document: Value = serde_json::from_str(forged["document"].as_str().unwrap()).unwrap(); document["care"]["exploration"]["max_rooms"] = json!(5000); forged["document"] = json!(serde_json::to_string(&document).unwrap()); }
        }
        assert!(replay(&forged).is_err(), "forgery {fault}");
    }
    let foreign = crate::login::gateway::Role { rid: 8, ..role.clone() };
    assert!(crate::settings::interstellar::source_record::replay_for(&original, "recruit71", "gjx", &foreign).is_err());
    let disabled_source = source_folder(saved()); let mut disabled_care = care_fixture::care("interstellar", 17); disabled_care["exploration"]["enabled"] = json!(false);
    fs::write(disabled_source.path().join("unattended_settings.json"), serde_json::to_vec(&disabled_care).unwrap()).unwrap();
    let destination = tempfile::tempdir().unwrap(); let settings = Store::new(destination.path().join("settings.protected"));
    let imported = settings.import_folder(None, disabled_source.path()).unwrap();
    let execution = ExecutionAdmission::load(&settings, imported.revision.as_deref(), &destination.path().join("free-rewards-v1.sqlite3")).unwrap();
    let mut disabled = execution.interstellar_original().unwrap().receipt_source().unwrap(); disabled["caretaker"] = original["caretaker"].clone();
    assert!(replay(&disabled).is_err());
    let path = run.source.join("diamond_spending.sqlite3"); let mut forged = record.clone(); forged["before"]["options"]["max_rounds"] = json!(1);
    let db = Connection::open(&path).unwrap(); assert_eq!(db.execute("UPDATE interstellar_attempts_v1 SET record_json=? WHERE id=?", rusqlite::params![serde_json::to_string(&forged).unwrap(), record["before"]["attempt"].as_str().unwrap()]).unwrap(), 1); drop(db);
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert!(crate::economic::Journal::for_role(&path, &identity, 7, "ns_300").unwrap().interstellar_pending().is_err());
}

#[tokio::test]
async fn interstellar_caretaker_changed_saved_switches_do_not_erase_unknown_record_or_replay_next_day() {
    let source = source_folder(saved()); let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW).await;
    let (first, state) = caretaker(f, World::new(7), Fault::MissingAck).await; assert_eq!(result(&first).kind, Kind::Pending);
    assert_eq!(first.trace.writes.len(), 1); let path = source.path().join("diamond_spending.sqlite3"); let original = rows(&path); assert_eq!(original.len(), 1);
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap(); assert_eq!(state["roles"][&identity]["interstellar_state"], "blocked");
    let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW + 86400).await; let mut world = World::new(7); world.epoch += 86400;
    let (next, state) = caretaker(f, world, Fault::None).await;
    assert_eq!(result(&next).kind, Kind::Pending); assert!(next.trace.commands.is_empty()); assert!(next.trace.writes.is_empty());
    assert_eq!(rows(&path), original); assert_eq!(state["roles"][&identity]["interstellar_state"], "blocked"); assert!(state["roles"][&identity].get("interstellar_day").is_none());
}
