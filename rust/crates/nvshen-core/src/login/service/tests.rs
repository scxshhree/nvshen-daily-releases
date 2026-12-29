    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    async fn license_status_is_read_only_and_uses_the_existing_policy_cache() {
        use super::super::auth::scripted;
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let mut service = LoginService::with_lease_root(root.path().join("leases")).unwrap();
        let remote = reqwest::Url::parse_with_params("https://docs.qq.com/dop-api/opendoc", [
            ("u", ""), ("id", "DT0pmaG1pUVJqcmNy"), ("normal", "1"), ("outformat", "1"),
            ("noEscape", "1"), ("commandsFormat", "1"), ("doc_chunk_version", "3"),
            ("preview_token", ""), ("doc_chunk_flag", "1"), ("callback", "cb"), ("xsrf", ""),
        ])
            .unwrap().to_string();
        let unavailable = scripted::Transport::new(vec![scripted::Response {
            url: remote.clone(), status: 503, body: String::new(),
        }]);
        service.client = AuthClient::with_scripted(unavailable.clone()).unwrap();
        let status = service.license_status().await.unwrap();
        assert_eq!(serde_json::to_value(status).unwrap(), json!({"status":"unavailable"}));
        assert_eq!(unavailable.completed(), (0, vec![remote.clone()]));

        let http = scripted::Transport::new(vec![scripted::Response {
            url: remote.clone(), status: 200,
            body: json!({"enabled":true,"allow":[[7,"ns_300"]],"deny":[]}).to_string(),
        }]);
        service.client = AuthClient::with_scripted(http.clone()).unwrap();
        *service.license.lock().await = LicenseGuard::default();
        let status = service.license_status().await.unwrap();
        assert_eq!(serde_json::to_value(status).unwrap(), json!({"status":"enabled"}));
        assert_eq!(service.license_status().await.unwrap(), LicenseStatus::Enabled);
        {
            let held = service.license.lock().await;
            assert!(service.license_status().await.is_err());
            let role = Role { rid: 7, server_id: "ns_301".into(), name: "Fixture".into(), level: 80 };
            assert_eq!(held.check("fixture-account", &role, 0), Err(crate::policy::license::Error::Denied));
        }
        assert_eq!(service.operation_revision(), 0);
        assert!(service.operation.lock().unwrap().is_none());
        assert!(service.context.lock().await.is_none());
        assert_eq!(http.completed(), (0, vec![remote]));
    }

    #[test]
    fn raw_reward_entry_refuses_every_economic_key_in_mixed_selection() {
        for key in ["donate", "equipmake", "fx_guilddonate", "fx_equip"] {
            assert!(
                require_reward_only(&["sign".into(), key.into()]).is_err(),
                "{key}"
            );
        }
        assert!(require_reward_only(&["sign".into(), "resources".into()]).is_ok());
        assert!(require_reward_only(&[]).is_ok());
    }

    #[tokio::test]
    async fn raw_reward_entry_rejects_before_operation_connection_or_store_access() {
        let folder = tempfile::tempdir().unwrap();
        let service = LoginService::with_lease_root(folder.path().join("leases")).unwrap();
        let admission = crate::tasks::Admission {
            journal_path: folder.path().join("never-created/free-rewards-v1.sqlite3"),
            legacy_source: None,
            params: Default::default(),
        };
        for key in ["donate", "equipmake", "fx_guilddonate", "fx_equip"] {
            let error = service
                .run_tasks(vec![key.into()], 0, 7, "ns_300".into(), admission.clone())
                .await
                .unwrap_err();
            assert_eq!(error, "经济任务必须使用原始已保存参数入口");
            assert!(service.operation.lock().unwrap().is_none());
            assert_eq!(service.generation.load(Ordering::SeqCst), 0);
            assert!(service.context.lock().await.is_none());
        }
        assert!(!folder.path().join("never-created").exists());
    }

    #[tokio::test]
    async fn shops_invalid_or_missing_saved_selection_refuses_before_connection_operation_or_files() {
        let folder = tempfile::tempdir().unwrap();
        let service = LoginService::with_lease_root(folder.path().join("leases")).unwrap();
        for row in [None,Some(serde_json::json!(false)),Some(serde_json::json!({"only":null})),
            Some(serde_json::json!({"only":["羽翼商店","奪寶"]})),
            Some(serde_json::json!({"only":["unknown"]}))] {
            let mut params = std::collections::BTreeMap::new();
            if let Some(row) = row { params.insert("shops".into(),row); }
            let admission = crate::tasks::Admission {
                journal_path:folder.path().join("never-created/free-rewards-v1.sqlite3"),
                legacy_source:None,params,
            };
            let error = service.run_tasks(vec!["shops".into()],0,7,"ns_300".into(),admission)
                .await.unwrap_err();
            assert!(error.contains("商店合集"),"{error}");
            assert!(service.operation.lock().unwrap().is_none());
            assert!(service.context.lock().await.is_none());
            assert_eq!(service.generation.load(Ordering::SeqCst),0);
            assert!(!folder.path().join("never-created").exists());
        }
    }

    #[test]
    fn basic_reward_dispatch_requires_the_held_legacy_guard_only_for_writes() {
        let folder = tempfile::tempdir().unwrap();
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let guard =
            crate::legacy_admission::Guard::acquire(folder.path(), &identity, "sign").unwrap();
        let mut write = crate::tasks::RewardOptions::read_only();
        write.dry = false;
        write.enabled = true;
        for key in ["sign", "dailygift", "online", "goldtouch"] {
            assert!(check_reward_dispatch(Some(&guard), &identity, key, write).is_ok());
            assert!(check_reward_dispatch(None, &identity, key, write).is_err());
            assert!(check_reward_dispatch(Some(&guard), "other-role", key, write).is_err());
            assert!(check_reward_dispatch(
                None,
                &identity,
                key,
                crate::tasks::RewardOptions::read_only()
            )
            .is_ok());
            let mut disabled = write;
            disabled.enabled = false;
            assert!(check_reward_dispatch(None, &identity, key, disabled).is_ok());
        }
        assert!(!folder.path().join("unattended.json").exists());
        assert!(!folder.path().join("receipts.sqlite3").exists());
    }

    #[test]
    fn basic_reward_dispatch_rechecks_changed_legacy_stamp_without_resetting_it() {
        for key in ["sign", "dailygift", "online", "goldtouch"] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("unattended.json");
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            let initial = serde_json::json!({
                "schema":1,"enabled":false,"roles":{(&identity):{"daily_state":"done"}}
            });
            std::fs::write(&path, serde_json::to_vec(&initial).unwrap()).unwrap();
            let guard =
                crate::legacy_admission::Guard::acquire(folder.path(), &identity, key).unwrap();
            let mut write = crate::tasks::RewardOptions::read_only();
            write.dry = false;
            write.enabled = true;
            assert!(check_reward_dispatch(Some(&guard), &identity, key, write).is_ok());
            let changed = serde_json::to_vec(&serde_json::json!({
                "schema":1,"enabled":false,"roles":{(&identity):{
                    "daily_state":"done","daily_blocked":{(key):"fixture unknown outcome"}
                }}
            }))
            .unwrap();
            std::fs::write(&path, &changed).unwrap();
            assert!(check_reward_dispatch(Some(&guard), &identity, key, write).is_err());
            assert!(
                crate::legacy_admission::Guard::acquire(folder.path(), &identity, key).is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), changed);
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }

    #[test]
    fn scoped_reward_dispatch_keeps_canonical_daily_fences_and_the_disabled_chest_boundary() {
        for blocked in [
            "dailytask",
            "actbox",
            "actchest",
            "actdaily",
            "feat",
            "fund",
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("unattended.json");
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            let original = serde_json::to_vec(&serde_json::json!({
                "schema":1,"enabled":false,"roles":{(&identity):{
                    "daily_state":"done","daily_blocked":{(blocked):"fixture original unknown"}
                }}
            }))
            .unwrap();
            std::fs::write(&path, &original).unwrap();
            let guard =
                crate::legacy_admission::Guard::acquire(folder.path(), &identity, "mail").unwrap();
            for key in [
                "mail",
                "mainquest",
                "feat",
                "7day",
                "yueka",
                "actbox",
                "actdaily",
                "actchest",
                "fund",
            ] {
                for claim_chest in [false, true] {
                    let mut options = crate::tasks::RewardOptions::read_only();
                    options.dry = false;
                    options.enabled = true;
                    options.claim_chest = claim_chest;
                    let should_block = match key {
                        "mainquest" => ["dailytask", "actdaily"].contains(&blocked),
                        "feat" => blocked == "feat",
                        "fund" => blocked == "fund",
                        "actbox" | "actchest" => {
                            ["actbox", "actchest", "actdaily"].contains(&blocked)
                        }
                        "actdaily" => {
                            ["dailytask", "actdaily"].contains(&blocked)
                                || claim_chest && ["actbox", "actchest"].contains(&blocked)
                        }
                        _ => false,
                    };
                    assert_eq!(
                        check_reward_dispatch(Some(&guard), &identity, key, options).is_err(),
                        should_block,
                        "{key}/{blocked}/claim_chest={claim_chest}"
                    );
                    assert!(check_reward_dispatch(None, &identity, key, options).is_err());
                }
            }
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[tokio::test]
    async fn shutdown_rejects_new_operations_and_waits_for_the_existing_operation_to_finish() {
        let dir = tempfile::tempdir().unwrap();
        let service =
            std::sync::Arc::new(LoginService::with_lease_root(dir.path().into()).unwrap());
        let operation = service.begin().unwrap();
        let worker = service.clone();
        let shutdown = tokio::spawn(async move { worker.shutdown().await });
        operation.cancel.cancelled().await;
        assert!(service.begin().is_err());
        assert!(!shutdown.is_finished());
        service.finish(&operation);
        shutdown.await.unwrap();
        assert!(!service.snapshot().await.connected);
        assert!(service.begin().is_err());
    }
    #[tokio::test]
    async fn cancelled_generation_cannot_overwrite_new_state() {
        let service = LoginService::new().unwrap();
        let operation = service.begin().unwrap();
        assert!(service.begin().is_err());
        service.cancel();
        assert!(service.active(&operation).is_err());
        service.finish(&operation);
        assert!(service.begin().is_ok());
    }
    #[tokio::test]
    async fn page_stop_cancels_only_its_original_operation_not_its_successor() {
        let service = LoginService::new().unwrap();
        let first = ForegroundRequestId(uuid::Uuid::new_v4());
        let next = ForegroundRequestId(uuid::Uuid::new_v4());
        assert!(!service.stop_foreground_request(first).unwrap());
        let op = first.run(async { tokio::task::yield_now().await; service.begin_page().unwrap() }).await;
        assert!(!service.stop_foreground_request(next).unwrap());
        service.active(&op).unwrap();
        assert!(service.stop_foreground_request(first).unwrap());
        assert!(op.cancel.is_cancelled());
        assert!(service.begin().is_err(), "the cancelled owner must finish first");
        service.finish(&op);
        let successor = next.run(async {service.begin_page().unwrap()}).await;
        assert!(!service.stop_foreground_request(first).unwrap());
        service.active(&successor).unwrap();
        service.finish(&successor);
        let unrelated = first.run(async {service.begin().unwrap()}).await;
        assert!(!service.stop_foreground_request(first).unwrap());
        service.active(&unrelated).unwrap();
        service.finish(&unrelated);
    }
    #[tokio::test]
    async fn activity108_stop_matches_only_the_running_catalog_or_detail_not_the_next_task_batch() {
        let dir = tempfile::tempdir().unwrap();
        let service = LoginService::with_lease_root(dir.path().join("leases")).unwrap();
        let first = ForegroundRequestId(uuid::Uuid::new_v4());
        let next = ForegroundRequestId(uuid::Uuid::new_v4());
        let held = service.context.lock().await;
        let catalog = first.run(service.query_activities(1, 7, "ns_300".into(), true));
        tokio::pin!(catalog);
        tokio::select! { biased; _ = &mut catalog => panic!("catalog bypassed context"), _ = std::future::ready(()) => {} }
        assert!(!service.stop_foreground_request(next).unwrap());
        assert!(service.stop_foreground_request(first).unwrap());
        assert_eq!(catalog.await.unwrap_err(), "已停止活动目录读取");

        let detail = next.run(service.query_activity_detail(1, 7, "ns_300".into(), 991036, true));
        tokio::pin!(detail);
        tokio::select! { biased; _ = &mut detail => panic!("detail bypassed context"), _ = std::future::ready(()) => {} }
        assert!(!service.stop_foreground_request(first).unwrap());
        assert!(service.stop_foreground_request(next).unwrap());
        assert_eq!(detail.await.unwrap_err(), "已停止活动详情读取");

        let admission = crate::tasks::Admission {
            journal_path: dir.path().join("free-rewards-v1.sqlite3"), legacy_source: None, params: Default::default(),
        };
        let batch = Box::pin(next.run(service.run_tasks(vec!["resources".into()], 1, 7, "ns_300".into(), admission)));
        tokio::pin!(batch);
        tokio::select! { biased; _ = &mut batch => panic!("batch bypassed context"), _ = std::future::ready(()) => {} }
        assert!(!service.stop_foreground_request(first).unwrap());
        assert!(!service.stop_foreground_request(next).unwrap());
        drop(held);
        assert_eq!(batch.await.unwrap_err(), "任务连接已变化，请重新读取当前角色");
    }
    #[tokio::test]
    async fn forged_role_cannot_connect_without_backend_query() {
        let service = LoginService::new().unwrap();
        assert!(service.enter(1, 7, "ns_300".into()).await.is_err());
        assert!(!service.snapshot().await.connected);
        assert!(service.run_resources(1, 7, "ns_300".into()).await.is_err());
        assert!(service
            .query_activities(1, 7, "ns_300".into(), false)
            .await
            .is_err());
        #[cfg(debug_assertions)]
        assert!(service
            .wallet_observation_for_probe(1, 7, "ns_300".into())
            .await
            .is_err());
        assert_eq!(service.snapshot().await.phase, "idle");
    }

    #[tokio::test]
    async fn disabling_recovery_cancels_only_the_automatic_operation() {
        let service = LoginService::new().unwrap();
        let automatic = service.begin_kind(true).unwrap();
        service.set_auto_reconnect(false).await;
        assert!(automatic.cancel.is_cancelled());
        service.finish(&automatic);
        let foreground = service.begin().unwrap();
        service.set_auto_reconnect(false).await;
        assert!(!foreground.cancel.is_cancelled());
        service.finish(&foreground);
        assert!(!service.snapshot().await.auto_reconnect);
    }

    #[tokio::test]
    async fn recovery_needs_an_existing_exact_role_and_does_not_query_another_account() {
        let service = LoginService::new().unwrap();
        service.recovery_tick().await;
        assert_eq!(service.generation.load(Ordering::SeqCst), 0);
        assert!(service
            .reconnect(true)
            .await
            .unwrap_err()
            .contains("没有可重连"));
        assert_eq!(service.snapshot().await.phase, "idle");
    }

    #[tokio::test]
    async fn busy_queries_keep_verified_identity_but_never_mask_a_dead_connection() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = vec![];
            stream.read_to_end(&mut bytes).await.unwrap();
        });
        let session = Session::connect(
            address,
            std::sync::Arc::new(crate::codec::Codec::new(crate::PROTOCOL).unwrap()),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        let service = LoginService::new().unwrap();
        *service.published.lock().unwrap() = Some((
            Snapshot {
                generation: 7,
                account: Some("fixture".into()),
                connected: true,
                assets: Some(serde_json::json!({"gold":5})),
                ..Snapshot::default()
            },
            Some(session.observer()),
        ));
        let _guard = service.context.lock().await;
        service.phase("loadingActivities");
        let busy = service.snapshot().await;
        assert!(busy.connected);
        assert_eq!(busy.generation, 7);
        assert_eq!(busy.phase, "loadingActivities");
        session.close().await;
        let disconnected = service.snapshot().await;
        assert!(!disconnected.connected);
        assert!(disconnected.assets.is_none());
        assert_eq!(disconnected.generation, 7);
        server.await.unwrap();
    }
