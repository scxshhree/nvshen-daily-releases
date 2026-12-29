use super::*;

#[tokio::test]
async fn detached_journal_cannot_bypass_original_canonical_unknown() {
    for attempted in [false, true] {
        let h = Harness::new(Fault::Stable, json!({}), 1).await;
        let mut pending = h
            .journal
            .reserve(
                &h.identity,
                FreeAction::DailyTask(90000),
                "daily",
                NOW,
                &json!({"kind":"original-daily-alias-unknown"}),
            )
            .unwrap();
        if attempted {
            pending.prepare_send(NOW).unwrap();
        }
        drop(pending);
        let original_path = h.destination.path().join("free-rewards-v1.sqlite3");
        let original_bytes = std::fs::read(&original_path).unwrap();
        let original_states = states(&original_path);
        let detached_path = h
            .destination
            .path()
            .join("detached")
            .join("free-rewards-v1.sqlite3");
        let detached = Journal::new(&detached_path);
        let admission = h.admission();
        let result = Engine::new(h.session(), &detached, &h.identity, &h.cancel)
            .unwrap()
            .daily_submission(&admission, &role())
            .await;
        drop(admission);
        let (writes, destination) = h.finish().await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 0);
        assert!(result.detail.contains("original free-reward Journal"));
        assert!(writes.is_empty());
        assert!(!detached_path.exists());
        assert!(!detached_path.parent().unwrap().exists());
        let path = destination.path().join("free-rewards-v1.sqlite3");
        assert_eq!(std::fs::read(&path).unwrap(), original_bytes);
        assert_eq!(states(&path), original_states);
    }
}

#[tokio::test]
async fn reopened_original_path_keeps_the_same_canonical_pending_fence() {
    let h = Harness::new(Fault::Stable, json!({}), 1).await;
    let pending = h
        .journal
        .reserve(
            &h.identity,
            FreeAction::DailyTask(90000),
            "daily",
            NOW,
            &json!({"kind":"same-path-daily-alias-unknown"}),
        )
        .unwrap();
    drop(pending);
    let path = h.destination.path().join("free-rewards-v1.sqlite3");
    let reopened = Journal::new(&path);
    let admission = h.admission();
    let pairing = reopened.require_original_daily_submission_journal(admission.journal_path());
    let result = Engine::new(h.session(), &reopened, &h.identity, &h.cancel)
        .unwrap()
        .daily_submission(&admission, &role())
        .await;
    drop(admission);
    let (writes, destination) = h.finish().await;
    assert!(pairing.is_ok());
    assert_eq!(result.kind, Kind::Failed);
    assert_eq!(result.done, 0);
    assert!(!result
        .detail
        .contains("requires its original free-reward Journal"));
    assert!(writes.is_empty());
    assert_eq!(
        states(&destination.path().join("free-rewards-v1.sqlite3")),
        vec![("mainquest".into(), "reserved".into())]
    );
}
