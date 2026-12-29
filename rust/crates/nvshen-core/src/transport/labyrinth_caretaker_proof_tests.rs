use super::*;
#[path="exploration_caretaker_proof_fixture.rs"]mod care_fixture;

fn source_folder(saved: Value) -> tempfile::TempDir {
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("task_params.json"), serde_json::to_vec(&json!({"labyrinth":saved,"future":{"null":null,"false":false,"zero":0}})).unwrap()).unwrap();
    fs::write(source.path().join("unattended_settings.json"), serde_json::to_vec(&care_fixture::care("labyrinth", 17)).unwrap()).unwrap();
    fs::write(source.path().join("unattended.lock"), b"").unwrap(); source
}
fn saved() -> Value { json!({"advance":false,"max_rooms":0,"dry_run":true,"claim_box":false,"mora_bet":0,"future":[false,0,null]}) }
fn saved_source(folder: &Path) -> Option<Vec<u8>> {
    match fs::read(folder.join("task_params.json")) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("{error}"),
    }
}

#[inline(never)]
fn caretaker(f: Fixture, world: World, fault: Fault) -> std::pin::Pin<Box<dyn std::future::Future<Output=(Run, Value)>>> {
    Box::pin(caretaker_inner(f, world, fault))
}
async fn caretaker_inner(f: Fixture, mut world: World, fault: Fault) -> (Run, Value) {
    let _reset = crate::transport::labyrinth_native::HookReset;
    let Fixture { root, source, settings, authority, actor, mut peer, started } = f;
    let account_path = root.path().join("accounts").join("accounts.protected");
    let protected_before = fs::read(root.path().join("settings.protected")).unwrap(); let saved_before = saved_source(&source);
    let (service, execution, http) = authority.arena315_into_service().await;
    let mut bound = care_fixture::Bound::new(root.path(), &account_path, &settings, execution, "labyrinth", i64::from(world.epoch));
    service.recruit180_connected_selected_fixture(bound.selected.take().unwrap()).await.unwrap();
    let execution = bound.admission.take().unwrap(); let rid = world.rid;
    let caller = async {
        let result = service.run_admitted_tasks(vec!["labyrinth".into()], 7, rid, "ns_300".into(), execution).await;
        service.disconnect().await; result
    };
    let (batch, (), trace) = tokio::join!(Box::pin(caller), Box::pin(actor.run()), Box::pin(serve(&mut peer, &mut world, fault, started)));
    assert_eq!(http.completed().0, 0);
    let state = bound.finish().ledger.value().clone(); assert!(!bound.store.snapshot().unwrap().has_pending());
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), protected_before);
    assert_eq!(saved_source(&source), saved_before);
    (Run { batch, trace, _root: root, source, settings }, state)
}

#[tokio::test]
async fn labyrinth_local_workspace_caretaker_uses_saved_profile_without_legacy_files() {
    let mut saved=options();
    saved["advance"]=json!(false);
    saved["dry_run"]=json!(true);
    let (root,source,settings)=workspace(saved,&["recruit71"]);
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let revision=settings.snapshot().unwrap().revision;
    settings.save_care(revision.as_deref(),None,care_fixture::care("labyrinth",17)).unwrap();
    let original=protected_maze_options(&fs::read(root.path().join("settings.protected")).unwrap());
    let f=selected_fixture(root,source,settings,7,NOW,"recruit71").await;
    let (run,state)=caretaker(f,World::new(7),Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
    assert_eq!(result(&run).done,1);
    assert_eq!(state["roles"][&identity]["labyrinth_state"],"done");
    let record=records(&run.source.join("diamond_spending.sqlite3")).remove(0);
    let source=&record["before"]["source"]["sourceReceipt"];
    assert_eq!(source["options"],original);
    assert_eq!(source["caretaker"]["identity"],identity);
    assert_eq!(record["before"]["options"]["max_rooms"],17);
    assert_eq!(record["before"]["options"]["dry_run"],false);
    assert!(saved_source(&run.source).is_none());
}

#[tokio::test]
async fn labyrinth_caretaker_saved_false_zero_reaches_actual_native_write_and_confirmed_room_without_saved_edits() {
    let source = source_folder(saved()); let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    let mut care = care_fixture::care("labyrinth", 17); let mut profile = care.clone(); profile.as_object_mut().unwrap().remove("roles");
    profile["exploration"]["max_rooms"] = json!(23); care["roles"][&identity] = profile;
    fs::write(source.path().join("unattended_settings.json"), serde_json::to_vec(&care).unwrap()).unwrap();
    let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW, "recruit71").await;
    let (run, state) = caretaker(f, World::new(7), Fault::None).await;
    assert_eq!(result(&run).kind, Kind::Completed); assert_eq!(result(&run).done, 1); assert!(!run.trace.writes.is_empty());
    let rows = records(&run.source.join("diamond_spending.sqlite3")); assert!(!rows.is_empty()); assert!(rows.iter().all(|row| row["state"] == "complete"));
    for row in &rows {
        let receipt = &row["before"]["source"]["sourceReceipt"];
        assert_eq!(receipt["options"]["advance"], false); assert_eq!(receipt["options"]["max_rooms"], 0);
        assert_eq!(row["before"]["options"]["advance"], true); assert_eq!(row["before"]["options"]["max_rooms"], 23);
        assert_eq!(receipt["caretaker"]["task"], "labyrinth");
    }
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert_eq!(state["roles"][&identity]["labyrinth_state"], "done"); assert!(state["roles"][&identity]["labyrinth_day"].is_string());
}

#[tokio::test]
async fn labyrinth_caretaker_source_replay_rejects_effective_option_profile_and_foreign_role_forgery() {
    let source = source_folder(saved()); let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW, "recruit71").await;
    let (run, _) = caretaker(f, World::new(7), Fault::None).await;
    let record = records(&run.source.join("diamond_spending.sqlite3")).remove(0); let original = record["before"]["source"]["sourceReceipt"].clone();
    let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 120 };
    let replay = |value: &Value| crate::settings::labyrinth::source_record::replay_for(value, "recruit71", "gjx", &role);
    assert_eq!(replay(&original).unwrap(), record["before"]["options"]);
    assert!(crate::settings::labyrinth::source_record::replay(&original).is_err());
    let mut manual = original.clone(); manual.as_object_mut().unwrap().remove("caretaker");
    assert_eq!(crate::settings::labyrinth::source_record::replay(&manual).unwrap(), manual["options"]); assert_eq!(replay(&manual).unwrap(), manual["options"]);
    for fault in 0..4 {
        let mut forged = original.clone(); match fault {
            0 => forged["options"]["max_rooms"] = json!(17),
            1 => forged["caretaker"]["profile"] = json!({"exploration":{"enabled":true,"max_rooms":5000}}),
            2 => forged["caretaker"]["task"] = json!("interstellar"),
            _ => forged["caretaker"]["server"] = json!("ns_301"),
        }
        assert!(replay(&forged).is_err(), "forgery {fault}");
    }
    let foreign = crate::login::gateway::Role { rid: 9, ..role.clone() };
    assert!(crate::settings::labyrinth::source_record::replay_for(&original, "recruit71", "gjx", &foreign).is_err());
    let path = run.source.join("diamond_spending.sqlite3"); let mut forged = record.clone(); forged["before"]["options"]["max_rooms"] = json!(5000);
    let db = Connection::open(&path).unwrap(); assert_eq!(db.execute("UPDATE labyrinth_attempts_v1 SET record_json=? WHERE id=?", rusqlite::params![serde_json::to_string(&forged).unwrap(), record["before"]["attempt"].as_str().unwrap()]).unwrap(), 1); drop(db);
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert!(crate::economic::Journal::for_role(&path, &identity, 7, "ns_300").unwrap().labyrinth_pending().is_err());
}

#[tokio::test]
async fn labyrinth_caretaker_unknown_after_actual_write_survives_new_day_and_saved_zero() {
    let source = source_folder(saved()); let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW, "recruit71").await;
    let (first, state) = caretaker(f, World::new(7), Fault::MissingAck).await;
    assert_eq!(result(&first).kind, Kind::Pending); assert_eq!(first.trace.writes.len(), 1);
    let path = source.path().join("diamond_spending.sqlite3"); let original = records(&path); assert_eq!(original.len(), 1);
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap(); assert_eq!(state["roles"][&identity]["labyrinth_state"], "blocked");
    let f = fixture(saved(), 7, Some(source.path().to_path_buf()), NOW + 86400, "recruit71").await; let mut world = World::new(7); world.epoch += 86400;
    let (next, state) = caretaker(f, world, Fault::None).await;
    assert_eq!(result(&next).kind, Kind::Pending); assert!(next.trace.commands.is_empty()); assert!(next.trace.writes.is_empty());
    assert_eq!(records(&path), original); assert_eq!(state["roles"][&identity]["labyrinth_state"], "blocked"); assert!(state["roles"][&identity].get("labyrinth_day").is_none());
}
