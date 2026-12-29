//! Additional composite Pass coverage using the original real saved/Actor peer.
use super::*;
use crate::economic::battlepass::review_v8;
use crate::pass_receipt_model as stored;
use base64::{engine::general_purpose::STANDARD, Engine as _};

struct HookCleanup;
impl Drop for HookCleanup {
    fn drop(&mut self) {
        crate::transport::battlepass_executor::tests::clear_composite_origin_handoff_test_hook();
        review_v8::clear_composite_origin_test_hook();
        review_v8::clear_composite_origin_sql_wait();
    }
}

fn sql_rows(source: &Path) -> Vec<Vec<rusqlite::types::Value>> {
    let db = Connection::open_with_flags(source.join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut query = db.prepare("SELECT * FROM battlepass_runs ORDER BY rowid").unwrap();
    let rows = query.query_map([], |row| (0..13).map(|i| row.get(i))
        .collect::<rusqlite::Result<Vec<rusqlite::types::Value>>>()).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    rows
}

fn receipt(source: &Path) -> (stored::StoredTarget, stored::Progress) {
    let db = Connection::open_with_flags(source.join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (target, progress): (String, String) = db.query_row(
        "SELECT target_json,progress_json FROM battlepass_runs ORDER BY rowid DESC LIMIT 1", [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    let target: stored::StoredTarget = stored::decode(&target).unwrap();
    let progress: stored::Progress = stored::decode(&progress).unwrap();
    target.validate().unwrap(); progress.validate(&target).unwrap();
    (target, progress)
}

fn completed(run: &Run) {
    let result = &run.batch.as_ref().unwrap().results[0];
    assert_eq!(result.done, 1, "{result:?}");
    assert!(matches!(result.kind, Kind::Completed | Kind::Ready), "{result:?}");
    assert_eq!(run.trace.writes.iter().filter(|(c, _)| *c == 29333).count(), 1);
    assert!(!run.trace.commands.iter().any(|c| [29332, 29620, 29621, 29622, 25219, 25231].contains(c)));
    let (_, progress) = receipt(&run.source);
    assert_eq!(progress.state(), "confirmed");
    assert!(!progress.pending()); assert!(progress.native_close.is_some());
}

fn rehash(value: &mut Value) {
    value["body_sha256"] = json!(stored::hash(stored::encode(&value["body"]).unwrap().as_bytes()));
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_closed_zero_camp_keeps_real_no_action_and_preview_reads_without_receipts() {
    for dry in [false, true] {
        let mut world = World::new("battlepass", 7, NOW);
        world.events[0]["camp_id"] = json!(0);
        world.pages.insert(29331, native(29331, json!({"end_time":0,"group_id":0,
            "activity":0,"junior_status":0,"senior_status":0,"reward_list":[]})));
        let run = public(fixture(params("battlepass", dry), 7, NOW, None).await, world, Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done, 0);
        assert!(run.trace.commands.contains(&29331)); assert!(run.trace.writes.is_empty());
        let path = run.source.join("diamond_spending.sqlite3");
        if path.exists() {
            let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let table: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='battlepass_runs')", [], |r| r.get(0)).unwrap();
            if table { assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM battlepass_runs", [], |r| r.get(0)).unwrap(), 0); }
        }
    }
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_real_receipt_replays_exact_source_and_refuses_all_route_field_tampering() {
    let run = public(fixture(params("battlepass", false), 7, NOW, None).await,
        World::new("battlepass", 7, NOW), Fault::None).await;
    completed(&run);
    let before = sql_rows(&run.source);
    let (target, _) = receipt(&run.source);
    let raw = serde_json::to_value(&target).unwrap();
    let original = &raw["origin"]["original"]["settings"];
    assert_eq!(original["kind"], stored::composite::KIND);
    assert_eq!(original["body"]["ordinal"], 0);
    assert_eq!(original["body"]["phases"][0]["selected_at"], Value::Null);
    assert_eq!(STANDARD.decode(original["body"]["source"]["body"]["raw_sources_base64"]["task_params.json"].as_str().unwrap()).unwrap(),
        fs::read(run.source.join("task_params.json")).unwrap());
    for fault in ["kind", "schema", "source-raw", "source-revision", "source-path", "params",
        "stage", "ordinal", "phase", "camp", "options", "role", "day", "identity", "nonce", "epoch",
        "cost", "canonical-mix", "daily-mix", "untagged-old"]
    {
        let mut changed = raw.clone();
        let settings = &mut changed["origin"]["original"]["settings"];
        match fault {
            "kind" => settings["kind"] = json!("unknown-composite-pass"),
            "schema" => settings["schema"] = json!(2),
            "source-raw" => {
                let encoded = &mut settings["body"]["source"]["body"]["raw_sources_base64"]["task_params.json"];
                let mut bytes = STANDARD.decode(encoded.as_str().unwrap()).unwrap(); bytes[0] = 32;
                *encoded = json!(STANDARD.encode(bytes)); rehash(&mut settings["body"]["source"]);
            }
            "source-revision" => {
                let encoded = &mut settings["body"]["source"]["body"]["original_json"];
                let mut value: Value = serde_json::from_str(encoded.as_str().unwrap()).unwrap();
                value["settingsRevision"] = json!("f".repeat(64)); *encoded = json!(serde_json::to_string(&value).unwrap());
                rehash(&mut settings["body"]["source"]);
            }
            "source-path" => {
                let encoded = &mut settings["body"]["source"]["body"]["original_json"];
                let mut value: Value = serde_json::from_str(encoded.as_str().unwrap()).unwrap();
                value["source"] = json!(run.root.path().join("another-source")); *encoded = json!(serde_json::to_string(&value).unwrap());
                rehash(&mut settings["body"]["source"]);
            }
            "params" => {
                let encoded = &mut settings["body"]["source"]["body"]["document_json"];
                let original = encoded.as_str().unwrap();
                let changed = original.replacen("\"free_pyramid\":true", "\"free_pyramid\":false", 1);
                assert_ne!(original, changed); *encoded = json!(changed);
                rehash(&mut settings["body"]["source"]);
            }
            "stage" => settings["body"]["stage"]["route"] = json!({"route":"pyramid"}),
            "ordinal" => settings["body"]["ordinal"] = json!(1),
            "phase" => settings["body"]["phases"][0]["phase"] = json!(1),
            "camp" => {
                let camp = settings["body"]["stage"]["event"]["camp"].as_u64().unwrap() + 1;
                settings["body"]["stage"]["event"]["camp"] = json!(camp);
                settings["body"]["stage"]["event"]["raw"]["camp_id"] = json!(camp);
                let catalog = &mut settings["body"]["phases"][1]["catalog"];
                catalog["data"]["holiday_list"][0]["camp_id"] = json!(camp);
                catalog["body"] = json!(crate::codec::encode_fields(
                    &Codec::bundled().unwrap().schema.recv["16601"], &catalog["data"], 0).unwrap());
            }
            "options" => settings["body"]["options"]["unlock_profitable"] = json!(true),
            "role" => settings["body"]["role"]["rid"] = json!(99),
            "day" => settings["body"]["stage_day"] = json!(target.day + 1),
            "identity" => settings["body"]["identity"] = json!("f".repeat(64)),
            "nonce" => settings["body"]["nonce_sha256"] = json!("f".repeat(64)),
            "epoch" => settings["body"]["catalog_epoch"] = json!(settings["body"]["catalog_epoch"].as_u64().unwrap() + 1),
            "canonical-mix" => settings["row"] = json!({"claim":true}),
            "daily-mix" => settings["executionProfile"] = json!({"schema":1,"task":"battlepass","mode":"DAILY_V8"}),
            "untagged-old" => *settings = json!({"entry":"festivalclaim","stage":settings["body"]["stage"],"derivedFromOriginalActclaim":true,"grantsWire":false}),
            "cost" => (),
            _ => unreachable!(),
        }
        if fault != "untagged-old" { rehash(settings); }
        if fault == "cost" { changed["recipe"]["cost"] = json!(30); }
        let parsed = serde_json::from_value::<stored::StoredTarget>(changed);
        assert!(parsed.map_or(true, |value| value.validate().is_err()), "{fault}");
        assert_eq!(sql_rows(&run.source), before, "{fault}");
    }
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_prior_enabled_zero_stage_keeps_actual_phase_inputs_and_ordinal() {
    let mut saved = params("battlepass", false);
    saved["festivalclaim"]["do_festival"] = json!(true);
    saved["festival"]["allow_closed"] = json!(true);
    let run = public(fixture(saved, 7, NOW, None).await, World::new("battlepass", 7, NOW), Fault::None).await;
    completed(&run);
    let (target, _) = receipt(&run.source);
    let body = &target.origin["original"]["settings"]["body"];
    assert!(body["phases"][0]["selected_at"].is_number());
    assert_eq!(body["phases"][0]["catalog"]["command"], 16601);
    assert_eq!(body["phases"][1]["catalog"]["command"], 16601);
    assert_eq!(body["ordinal"], 0);
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_actual_ack_state_credit_gross_and_role_failures_keep_unknown() {
    for fault in [Fault::MissingAck, Fault::DuplicateAck, Fault::NoState, Fault::NoCredit, Fault::GoldDip, Fault::ForeignRole] {
        let run = public(fixture(params("battlepass", false), 7, NOW, None).await,
            World::new("battlepass", 7, NOW), fault).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done, 0, "{fault:?}");
        assert_eq!(run.trace.writes.iter().filter(|(c, _)| *c == 29333).count(), 1, "{fault:?}");
        let (_, progress) = receipt(&run.source);
        assert!(progress.pending(), "{fault:?}");
        assert_ne!(progress.state(), "confirmed", "{fault:?}");
        assert_eq!(sql_rows(&run.source).len(), 1);
    }
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_real_unknown_blocks_restart_alias_new_day_and_source_switch_without_replay() {
    let unknown = public(fixture(params("battlepass", false), 7, NOW, None).await,
        World::new("battlepass", 7, NOW), Fault::MissingAck).await;
    assert_eq!(unknown.trace.writes.iter().filter(|(c, _)| *c == 29333).count(), 1);
    let original = sql_rows(&unknown.source);
    assert!(receipt(&unknown.source).1.pending());
    for now in [NOW, NOW + 86400] {
        let alias = fixture_as(params("battlepass", false), 7, now,
            Some((unknown.source.clone(), unknown.free.clone())), "pass-origin-alias").await;
        let run = public(alias, World::new("battlepass", 7, now), Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done, 0);
        assert!(run.trace.writes.is_empty());
        assert_eq!(sql_rows(&unknown.source), original);
    }
    let other_source = tempfile::tempdir().unwrap();
    fs::write(other_source.path().join("task_params.json"), serde_json::to_vec(&params("battlepass", false)).unwrap()).unwrap();
    let revision = unknown.settings.snapshot().unwrap().revision;
    let protected = fs::read(unknown.root.path().join("settings.protected")).unwrap();
    assert!(unknown.settings.import_folder(revision.as_deref(), other_source.path()).is_err());
    // The actual updater uses this same Store-bound replacement guard.
    assert!(unknown.settings.guildboss_replacement_guard().is_err());
    assert_eq!(fs::read(unknown.root.path().join("settings.protected")).unwrap(), protected);
    assert_eq!(sql_rows(&unknown.source), original);
    let other = public(fixture(params("battlepass", false), 9, NOW,
        Some((unknown.source.clone(), unknown.free.clone()))).await, World::new("battlepass", 9, NOW), Fault::None).await;
    completed(&other);
    assert_eq!(sql_rows(&unknown.source)[0], original[0]);
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_real_final_socket_source_replacement_and_cancel_keep_zero_bytes_unknown() {
    for cancel_call in [false, true] {
        let _cleanup = HookCleanup;
        let fixture = fixture(params("battlepass", false), 7, NOW, None).await;
        let path = fixture.source.join("task_params.json");
        crate::transport::battlepass_executor::tests::review_v8_after_handoff(Box::new(move |cancel| {
            let cancel = cancel.clone();
            review_v8::arm("socket", Box::new(move || { if cancel_call { cancel.cancel(); } else { equal_replace(&path); } }));
        }));
        let run = public(fixture, World::new("battlepass", 7, NOW), Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done, 0);
        assert!(run.trace.writes.is_empty());
        assert_eq!(sql_rows(&run.source).len(), 1);
        assert!(receipt(&run.source).1.pending());
    }
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_real_sql_wait_preserves_same_row_control_and_rejects_changed_stage() {
    for changed_stage in [false, true] {
        let _cleanup = HookCleanup;
        let fixture = fixture(params("battlepass", false), 7, NOW, None).await;
        let path = fixture.source.join("diamond_spending.sqlite3");
        let (busy_send, busy_receive) = std::sync::mpsc::channel();
        let (done, wait) = std::sync::mpsc::channel();
        let committed = std::sync::Arc::new(std::sync::Mutex::new(None));
        let released = committed.clone(); let after = committed.clone();
        let original = std::sync::Arc::new(std::sync::Mutex::new(None::<Vec<rusqlite::types::Value>>));
        let selected = original.clone(); let locked_original = original.clone();
        let busy_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let busy_seen = busy_count.clone();
        let locked_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let locked_seen = locked_count.clone();
        crate::transport::battlepass_executor::tests::review_v8_after_handoff(Box::new(move |_| {
            review_v8::arm_composite_origin_sql_wait(Box::new(move |production| {
                assert!(production.is_autocommit());
                // The actual original connection is already open; all earlier
                // drain/recheck work is over. Hold only when BEGIN is next.
                let id: String = production.query_row("SELECT id FROM battlepass_runs", [], |r| r.get(0)).unwrap();
                let mut statement = production.prepare("SELECT rowid,* FROM battlepass_runs WHERE id=?").unwrap();
                let count = statement.column_count();
                let row = statement.query_row([&id], |r| (0..count).map(|i| r.get(i))
                    .collect::<rusqlite::Result<Vec<rusqlite::types::Value>>>()).unwrap();
                assert!(selected.lock().unwrap().replace(row).is_none());drop(statement);
                let db = Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
                std::thread::spawn(move || {
                    // No fixed sleep: this lock is released only after SQLite's
                    // busy callback on that real production connection fires.
                    busy_receive.recv_timeout(Duration::from_secs(5)).unwrap();
                    let mut changed = None;
                    if changed_stage {
                        let raw: String = db.query_row("SELECT target_json FROM battlepass_runs WHERE id=?", [&id], |r| r.get(0)).unwrap();
                        let mut value: Value = serde_json::from_str(&raw).unwrap();
                        value["origin"]["original"]["settings"]["body"]["ordinal"] = json!(1);
                        rehash(&mut value["origin"]["original"]["settings"]);
                        let raw = stored::encode(&value).unwrap();
                        assert_eq!(db.execute("UPDATE battlepass_runs SET target_json=? WHERE id=?", rusqlite::params![raw,id]).unwrap(), 1);
                        changed = Some(raw);
                    }
                    db.execute_batch("COMMIT").unwrap();
                    *released.lock().unwrap() = Some(changed.clone());
                    done.send(changed).unwrap();
                });
            }), Box::new(move || {
                assert_eq!(busy_seen.fetch_add(1,std::sync::atomic::Ordering::SeqCst),0);
                busy_send.send(()).unwrap();
                let end=std::time::Instant::now()+Duration::from_secs(5);
                while committed.lock().unwrap().is_none(){assert!(std::time::Instant::now()<end);std::thread::yield_now();}
            }), Box::new(move |production| {
                assert_eq!(locked_seen.fetch_add(1,std::sync::atomic::Ordering::SeqCst),0);
                assert!(!production.is_autocommit());
                let mut statement=production.prepare("SELECT rowid,* FROM battlepass_runs").unwrap();
                let count=statement.column_count();let row=statement.query_row([],|r|(0..count).map(|i|r.get(i))
                    .collect::<rusqlite::Result<Vec<rusqlite::types::Value>>>()).unwrap();
                let mut expected=locked_original.lock().unwrap().as_ref().unwrap().clone();
                if let Some(raw)=after.lock().unwrap().as_ref().unwrap(){expected[8]=rusqlite::types::Value::Text(raw.clone());}
                assert_eq!(row,expected,"same original rowid/id/identity/role/target/progress after actual busy");
            }));
        }));
        let run = public(fixture, World::new("battlepass", 7, NOW), Fault::None).await;
        let changed = wait.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(busy_count.load(std::sync::atomic::Ordering::SeqCst),1);
        assert_eq!(locked_count.load(std::sync::atomic::Ordering::SeqCst),1);
        if let Some(changed) = changed {
            assert_eq!(run.batch.as_ref().unwrap().results[0].done, 0);
            assert!(run.trace.writes.is_empty());
            let db = Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let (raw, state): (String, String) = db.query_row("SELECT target_json,state FROM battlepass_runs", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert_eq!(raw, changed); assert_eq!(state, "attempted");
        } else { completed(&run); }
    }
}

#[tokio::test]
async fn festivalclaim_pass_origin_v1_closed_resource_terminal_keeps_confirmed_prefix_after_source_replacement() {
    let _cleanup = HookCleanup;
    let fixture = fixture(params("battlepass", false), 7, NOW, None).await;
    let path = fixture.source.join("task_params.json");
    crate::transport::battlepass_executor::tests::review_v8_after_handoff(Box::new(move |_| {
        review_v8::arm("released", Box::new(move || equal_replace(&path)));
    }));
    let run = public(fixture, World::new("battlepass", 7, NOW), Fault::None).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done, 1);
    assert_eq!(run.trace.writes.iter().filter(|(c, _)| *c == 29333).count(), 1);
    let (_, progress) = receipt(&run.source);
    assert_eq!(progress.state(), "confirmed"); assert!(!progress.pending());
    assert!(progress.native_close.is_some());
}

#[tokio::test]
async fn festivalclaim_pass_origin_r2_saved_dpapi_bytes_reject_rehashed_workspace_and_hook_document_changes() {
    let run=public(fixture(params("battlepass",false),7,NOW,None).await,World::new("battlepass",7,NOW),Fault::None).await;
    completed(&run);let original_rows=sql_rows(&run.source);let(target,_)=receipt(&run.source);
    let original=serde_json::to_value(&target).unwrap();
    for hook_change in [false,true] {
        let mut changed=original.clone();let settings=&mut changed["origin"]["original"]["settings"];
        let source=&mut settings["body"]["source"];let document=source["body"]["document_json"].as_str().unwrap().to_owned();
        let parsed:Value=serde_json::from_str(&document).unwrap();
        let modified=if hook_change {
            assert_eq!(parsed["params"]["festivalclaim"]["do_hook"],false);
            let begin=document.find("\"params\":").unwrap();let end=document.find("\"care\":").unwrap();
            assert!(begin<end);let part=&document[begin..end];let replacement=part.replacen("\"do_hook\":false","\"do_hook\":true",1);assert_ne!(part,replacement);
            format!("{}{}{}",&document[..begin],replacement,&document[end..])
        } else {
            let old=format!("\"dense\":{}",parsed["workspace"]["dense"].as_bool().unwrap());
            let new=format!("\"dense\":{}",!parsed["workspace"]["dense"].as_bool().unwrap());
            assert_eq!(document.matches(old.as_str()).count(),1);document.replacen(old.as_str(),new.as_str(),1)
        };
        let modified_value:Value=serde_json::from_str(&modified).unwrap();
        assert_eq!(modified_value["archive"],parsed["archive"]);
        source["body"]["document_json"]=json!(modified);
        if hook_change {
            let mut evidence:Value=serde_json::from_str(source["body"]["original_json"].as_str().unwrap()).unwrap();
            evidence["festivalclaim"]["do_hook"]=json!(true);
            evidence["completeTaskRows"]["festivalclaim"]["do_hook"]=json!(true);
            source["body"]["original_json"]=json!(serde_json::to_string(&evidence).unwrap());
        }
        assert_eq!(source["body"]["raw_protected_base64"],original["origin"]["original"]["settings"]["body"]["source"]["body"]["raw_protected_base64"]);
        rehash(source);rehash(settings);
        let changed:stored::StoredTarget=serde_json::from_value(changed).unwrap();assert!(changed.validate().is_err(),"rehashing cannot bind an invented Document to original DPAPI bytes");
        assert_eq!(sql_rows(&run.source),original_rows);
    }
    target.validate().unwrap();
}

#[tokio::test]
async fn festivalclaim_pass_origin_r2_disabled_phase_cannot_claim_selection_while_enabled_zero_stage_remains_valid() {
    let run=public(fixture(params("battlepass",false),7,NOW,None).await,World::new("battlepass",7,NOW),Fault::None).await;
    completed(&run);let(target,_)=receipt(&run.source);let before=sql_rows(&run.source);let mut changed=serde_json::to_value(&target).unwrap();
    let settings=&mut changed["origin"]["original"]["settings"];assert_eq!(settings["body"]["phases"][0]["selected_at"],Value::Null);
    assert_eq!(settings["body"]["phases"][0]["catalog"],Value::Null);assert_eq!(settings["body"]["phases"][0]["overview"],Value::Null);
    settings["body"]["phases"][0]["selected_at"]=settings["body"]["phases"][1]["selected_at"].clone();rehash(settings);
    let changed:stored::StoredTarget=serde_json::from_value(changed).unwrap();assert!(changed.validate().is_err());assert_eq!(sql_rows(&run.source),before);
    let mut enabled=params("battlepass",false);enabled["festivalclaim"]["do_festival"]=json!(true);enabled["festival"]["allow_closed"]=json!(true);
    let control=public(fixture(enabled,7,NOW,None).await,World::new("battlepass",7,NOW),Fault::None).await;completed(&control);
    let(control,_)=receipt(&control.source);assert!(control.origin["original"]["settings"]["body"]["phases"][0]["selected_at"].is_number());
    control.validate().unwrap();
}

#[tokio::test]
async fn festivalclaim_pass_origin_r2_confirmed_and_absent_pass_table_allow_original_source_switch_and_update_guards() {
    for has_pass in [false,true] {
        let run=if has_pass {public(fixture(params("battlepass",false),7,NOW,None).await,World::new("battlepass",7,NOW),Fault::None).await}
            else {super::revision2::ordinary(fixture(params("none",false),7,NOW,None).await,"sign",World::new("generic",7,NOW),Fault::None).await};
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
        let path=run.source.join("diamond_spending.sqlite3");
        // DM's ordinary sender does not need an economic leaf. An empty
        // temporary SQLite file supplies the explicit no-Pass-table control;
        // no row, receipt, permit, producer or completion is constructed.
        if !path.exists(){drop(Connection::open(&path).unwrap());}
        let before=fs::read(&path).unwrap();
        {let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            assert_eq!(db.query_row::<bool,_,_>("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='battlepass_runs')",[],|r|r.get(0)).unwrap(),has_pass);
            crate::economic::battlepass::check_replacement_clear(&db).unwrap();}
        if has_pass {assert!(!receipt(&run.source).1.pending());}
        {let guard=crate::economic::usegift::SourceSwitchGuard::capture(&run.source).unwrap();guard.check().unwrap();guard.check().unwrap();}
        {let guard=crate::economic::guildboss::replacement_guard(&path).unwrap();guard.current().unwrap();guard.current().unwrap();}
        {let guard=run.settings.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();}
        assert_eq!(fs::read(&path).unwrap(),before,"read-only checks retain old confirmed records and empty ledgers");
        let next=tempfile::tempdir().unwrap();fs::write(next.path().join("task_params.json"),serde_json::to_vec(&params("battlepass",false)).unwrap()).unwrap();
        let revision=run.settings.snapshot().unwrap().revision;run.settings.import_folder(revision.as_deref(),next.path()).unwrap();
        assert_eq!(fs::read(path).unwrap(),before);
    }
}

#[tokio::test]
async fn festivalclaim_pass_origin_r2_full_pass_reader_rejects_corrupt_other_role_history_without_rewriting_prefix() {
    let run=public(fixture(params("battlepass",false),9,NOW,None).await,World::new("battlepass",9,NOW),Fault::None).await;
    completed(&run);let path=run.source.join("diamond_spending.sqlite3");let old=sql_rows(&run.source);
    {let db=Connection::open(&path).unwrap();assert_eq!(db.execute("UPDATE battlepass_runs SET progress_json=progress_json||' '",[]).unwrap(),1);}
    let corrupted=fs::read(&path).unwrap();
    {let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert!(crate::economic::battlepass::check_replacement_clear(&db).is_err());}
    assert!(crate::economic::usegift::SourceSwitchGuard::capture(&run.source).is_err());
    assert!(crate::economic::guildboss::replacement_guard(&path).is_err());assert!(run.settings.guildboss_replacement_guard().is_err());
    let next=tempfile::tempdir().unwrap();fs::write(next.path().join("task_params.json"),b"{}").unwrap();let revision=run.settings.snapshot().unwrap().revision;
    assert!(run.settings.import_folder(revision.as_deref(),next.path()).is_err());assert_eq!(fs::read(path).unwrap(),corrupted);
    let retained=sql_rows(&run.source);assert_eq!(retained[0][0..10],old[0][0..10]);assert_eq!(retained[0][11..13],old[0][11..13]);
}
