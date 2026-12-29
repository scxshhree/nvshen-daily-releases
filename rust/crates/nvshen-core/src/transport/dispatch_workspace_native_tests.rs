use super::*;

const TRANSFER_SETTINGS: &str = "settings-v1.protected";
const TRANSFER_ACCOUNTS: &str = "accounts-v1.json";
const JOURNAL: &str = "free-rewards-v1.sqlite3";

async fn dispatch_workspace_peer(
    peer: &mut TcpStream, now: u32, started: Instant, drop_claim_reply: bool,
) -> Vec<u16> {
    let fixture = crate::dispatch_execute::tests::Fixture::assignment(0);
    let role = native(10301, json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
    let assets = fixture.cache[1].data.as_ref().unwrap().clone();
    let roster = fixture.cache[2].data.as_ref().unwrap().clone();
    let activity = fixture.cache[3].data.as_ref().unwrap().clone();
    let mut orders = fixture.cache[4].data.as_ref().unwrap().clone();
    let claim_order = 90 + now.saturating_sub(NOW) / 86400;
    orders["order_list"].as_array_mut().unwrap().push(json!({
        "order_id":claim_order,"order_bid":10205,"status":3,"end_time":now-1,
        "assign_ids":[{"partner_id":88},{"partner_id":89},{"partner_id":90}],
    }));
    let mut commands = Vec::new();
    loop {
        let mut header = [0; 4];
        if peer.read_exact(&mut header).await.is_err() { break; }
        let mut bytes = vec![0; u32::from_be_bytes(header) as usize];
        if peer.read_exact(&mut bytes).await.is_err() { break; }
        let command = u16::from_be_bytes([bytes[0], bytes[1]]);
        if command == 1197 { continue; }
        commands.push(command);
        let reply = match command {
            1199 => native(command, json!({"time":now+started.elapsed().as_secs() as u32})),
            10300 => {
                let mut frames = frame(10301, role.clone());
                frames.extend(frame(10302, assets.clone()));
                if peer.write_all(&frames).await.is_err() { break; }
                continue;
            }
            10500 => {
                let mut frames = frame(10500, native(10500, json!({"volume":999,"item_list":[]})));
                frames.extend(frame(10504, native(10504, json!({"item_list":[]}))));
                if peer.write_all(&frames).await.is_err() { break; }
                continue;
            }
            11000 => roster.clone(),
            23805 => activity.clone(),
            23800 => orders.clone(),
            23806 => {
                orders["order_list"].as_array_mut().unwrap().retain(|row| row["status"] != 3);
                if drop_claim_reply { continue; }
                native(command, json!({"flag":1,"order_list":[{"order_id":claim_order}]}))
            }
            _ => panic!("unexpected local dispatch claim command {command}"),
        };
        if peer.write_all(&frame(command, reply)).await.is_err() { break; }
    }
    commands
}

#[inline(never)]
fn run_workspace_dispatch<'a>(
    root: &'a Path, account: &'a str, now: u32, drop_claim_reply: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (Result<crate::tasks::Batch,String>,Vec<u16>)> + 'a>> {
    run_workspace_dispatch_from(root, account, now, drop_claim_reply, "settings.protected", "accounts.protected")
}

#[inline(never)]
fn run_workspace_dispatch_from<'a>(
    root: &'a Path, account: &'a str, now: u32, drop_claim_reply: bool,
    settings_leaf: &'a str, accounts_leaf: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (Result<crate::tasks::Batch,String>,Vec<u16>)> + 'a>> {
    Box::pin(async move {
        let source = root.join("legacy");
        let unchanged = [root.join(settings_leaf), root.join(accounts_leaf),
            source.join("unattended.lock")];
        let before = unchanged.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, actor, mut peer, started) = local_play_context_from(
            root, account, now, false, settings_leaf, accounts_leaf,
        ).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let run = service.run_prepared_tasks_after_preparation(
                vec!["dispatch".into()], 7, 7, "ns_300".into(), execution,
                Some(service.operation_revision()),
            ).await;
            service.disconnect().await;
            run
        };
        let (run, (), commands) = tokio::join!(Box::pin(caller), Box::pin(actor.run()),
            Box::pin(dispatch_workspace_peer(&mut peer, now, started, drop_claim_reply)));
        assert_eq!(unchanged.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!source.join("task_params.json").exists());
        (run, commands)
    })
}

fn dispatch_workspace_claims(path: &Path) -> Vec<(String, String)> {
    let db = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut query = db.prepare("SELECT state,before_json FROM dispatch_claim_receipts_v1 ORDER BY rowid").unwrap();
    query.query_map([], |row| Ok((row.get(0)?,row.get(1)?))).unwrap().collect::<Result<_,_>>().unwrap()
}

#[tokio::test]
async fn workspace_dispatch_claim_only_writes_and_reopens_the_native_receipt() {
    let root = local_play_workspace("dispatch", json!({"claim_only":true}));
    let (run, commands) = run_workspace_dispatch(root.path(), LOCAL_PLAY_ACCOUNTS[0], NOW, false).await;
    let batch = run.unwrap();
    assert_eq!(batch.results[0].kind, Kind::Completed, "{}", batch.results[0].detail);
    assert_eq!(commands.iter().filter(|&&cmd| cmd == 23806).count(), 1);
    let rows = dispatch_workspace_claims(&root.path().join("free-rewards-v1.sqlite3"));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "confirmed");
    let claim: Value = serde_json::from_str(&rows[0].1).unwrap();
    assert_eq!(claim["admission"]["originalRow"]["settings"]["kind"], "store-captured-dispatch-local-v1");
}

#[tokio::test]
async fn workspace_dispatch_preview_and_unknown_claim_do_not_spend_or_replay() {
    let preview = local_play_workspace("dispatch", json!({"claim_only":true,"dry_run":true}));
    let (run, commands) = run_workspace_dispatch(preview.path(), LOCAL_PLAY_ACCOUNTS[0], NOW, false).await;
    let batch = run.unwrap();
    assert_eq!(batch.results[0].kind, Kind::Queried, "{}", batch.results[0].detail);
    assert!(commands.contains(&23800));
    assert!(!commands.contains(&23806));
    assert!(!preview.path().join("free-rewards-v1.sqlite3").exists());
    assert!(!preview.path().join("legacy/diamond_spending.sqlite3").exists());

    let root = local_play_workspace("dispatch", json!({"claim_only":true}));
    let path = root.path().join("free-rewards-v1.sqlite3");
    let (first, commands) = run_workspace_dispatch(root.path(), LOCAL_PLAY_ACCOUNTS[0], NOW, true).await;
    let first = first.unwrap();
    assert_ne!(first.results[0].kind, Kind::Completed);
    assert_eq!(commands.iter().filter(|&&cmd| cmd == 23806).count(), 1);
    let pending = dispatch_workspace_claims(&path);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].0, "attempted");
    let (again, commands) = run_workspace_dispatch(root.path(), LOCAL_PLAY_ACCOUNTS[1], NOW + 86400, false).await;
    assert!(again.as_ref().is_err() || again.unwrap().results[0].kind != Kind::Completed);
    assert!(!commands.contains(&23806));
    assert_eq!(dispatch_workspace_claims(&path), pending);
}

#[tokio::test]
async fn workspace_dispatch_encrypted_transfer_preserves_confirmed_and_unknown_without_alias_replay() {
    const PASSWORD: &str = "synthetic-dispatch-transfer";
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join(TRANSFER_SETTINGS));
    let accounts = AccountStore::new(root.path().join(TRANSFER_ACCOUNTS));
    save_local_play(&settings, &accounts, "dispatch", json!({"claim_only":true,"dry_run":false}));

    for (now, unknown) in [(NOW, false), (NOW + 86400, true)] {
        let (run, commands) = run_workspace_dispatch_from(
            root.path(), LOCAL_PLAY_ACCOUNTS[0], now, unknown, TRANSFER_SETTINGS, TRANSFER_ACCOUNTS,
        ).await;
        let run = run.unwrap();
        assert_eq!(run.results[0].kind, if unknown { Kind::Failed } else { Kind::Completed },
            "{}", run.results[0].detail);
        assert_eq!(commands.iter().filter(|&&command| command == 23806).count(), 1);
    }
    let original = root.path().join(JOURNAL);
    let receipts = dispatch_workspace_claims(&original);
    assert_eq!(receipts.iter().map(|(state, _)| state.as_str()).collect::<Vec<_>>(),
        ["confirmed", "attempted"]);
    let before = fs::read(&original).unwrap();
    let task_settings = settings.snapshot().unwrap().params;
    let account_rows = serde_json::to_value(accounts.snapshot().unwrap().accounts).unwrap();

    let mut sealed = Vec::new();
    let export = crate::migration::export(root.path(), PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    assert_eq!(export.accounts, 2);
    assert!(export.original_device_must_remain_stopped);
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let active = crate::migration::generation::folder(device.path()).unwrap();
    let transferred = active.join(JOURNAL);
    assert_eq!(Store::new(active.join(TRANSFER_SETTINGS)).snapshot().unwrap().params, task_settings);
    assert_eq!(
        serde_json::to_value(AccountStore::new(active.join(TRANSFER_ACCOUNTS)).snapshot().unwrap().accounts).unwrap(),
        account_rows,
    );
    assert_eq!(fs::read(&transferred).unwrap(), before);
    assert_eq!(dispatch_workspace_claims(&transferred), receipts);

    let (run, commands) = run_workspace_dispatch_from(
        &active, LOCAL_PLAY_ACCOUNTS[1], NOW + 2 * 86400, false, TRANSFER_SETTINGS, TRANSFER_ACCOUNTS,
    ).await;
    match run {
        Ok(batch) => {
            assert_eq!(batch.results[0].done, 0);
            assert_ne!(batch.results[0].kind, Kind::Completed);
        }
        Err(reason) => assert!(reason.contains("dispatch") || reason.contains("派遣"), "{reason}"),
    }
    assert!(!commands.contains(&23806));
    assert_eq!(dispatch_workspace_claims(&transferred), receipts);
    assert_eq!(fs::read(&transferred).unwrap(), before);
    assert_eq!(fs::read(&original).unwrap(), before);
}
