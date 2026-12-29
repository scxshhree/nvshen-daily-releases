use super::*;
use serde_json::{json, Value};

fn selected() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}
fn packet(value: Value) -> Packet {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body = crate::codec::encode_fields(&codec.schema.recv["10301"], &value, 0).unwrap();
    let decoded = codec.decode(10301, &body).unwrap();
    Packet {
        command: 10301,
        sequence: 1,
        body: body.into(),
        data: Some(decoded.data),
        tail: decoded.tail.into(),
    }
}

#[test]
fn selected_daily_service_native_role_retains_real_level_and_refuses_foreign_or_low_role() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let good = json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":81});
    assert_eq!(
        native_role(&codec, &packet(good.clone()), &selected())
            .unwrap()
            .level,
        81
    );
    for (key, value) in [
        ("rid", json!(8)),
        ("srv_id", json!("ns_301")),
        ("name", json!("Other")),
        ("lev", json!(29)),
        ("srv_id", json!("invalid")),
        ("name", json!(" ")),
    ] {
        let mut changed = good.clone();
        changed[key] = value;
        assert!(
            native_role(&codec, &packet(changed), &selected()).is_err(),
            "{key}"
        );
    }
}

#[test]
fn selected_daily_service_native_role_rejects_projected_or_partial_packets() {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    for mode in ["tail", "body", "data", "zero", "command"] {
        let mut current = packet(json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
        match mode {
            "tail" => current.tail = vec![1].into(),
            "body" => current.body = vec![1].into(),
            "data" => current.data.as_mut().unwrap()["lev"] = json!(99),
            "zero" => current.sequence = 0,
            _ => current.command = 10302,
        }
        assert!(
            native_role(&codec, &current, &selected()).is_err(),
            "{mode}"
        );
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_service_zero_and_default_are_async_without_a_mutation_lease() {
    use crate::transport::equipment_daily_selected::tests::{check, Harness, Spec};
    for row in [json!({"num":0,"dry_run":false}), json!({})] {
        let h = Harness::start_unleased(row, Spec::default()).await;
        let folder = tempfile::tempdir().unwrap();
        let service = LoginService::with_lease_root(folder.path().join("leases")).unwrap();
        let operation = service.begin().unwrap();
        let expected = selected();
        let result = service
            .run_selected_equipment_daily_task(
                &operation,
                TaskContext {
                    session: &h.session,
                    expected: &expected,
                    original: h.execution(),
                    selected: h.selected(),
                    account: "fixture",
                    channel: "gjx",
                },
            )
            .await;
        service.finish(&operation);
        let run = h
            .finish(Ok(json!({"serviceReturned":result.is_ok()})))
            .await;
        check(&run);
        let summary = result.unwrap();
        assert_eq!(summary.done, 0);
        assert!(!run.ledger_exists);
        assert!(!run
            .peer
            .requests
            .iter()
            .any(|(command, _)| *command == 11080));
        assert!(crate::tasks::ENABLED.contains(&"equipmake"));
        assert!(crate::plan(&["equipmake".into()]).unwrap().runnable);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn selected_daily_service_closed_dispatch_confirms_one_and_keeps_public_gate_closed() {
    use crate::transport::equipment_daily_selected::tests::{check, Harness, Spec};
    let h = Harness::start_unleased(json!({"dry_run":false}), Spec::default()).await;
    let folder = tempfile::tempdir().unwrap();
    let service = LoginService::with_lease_root(folder.path().join("leases")).unwrap();
    let operation = service.begin().unwrap();
    let expected = selected();
    let result = service
        .run_selected_equipment_daily_task(
            &operation,
            TaskContext {
                session: &h.session,
                expected: &expected,
                original: h.execution(),
                selected: h.selected(),
                account: "fixture",
                channel: "gjx",
            },
        )
        .await;
    service.finish(&operation);
    let run = h
        .finish(Ok(json!({"serviceReturned":result.is_ok()})))
        .await;
    check(&run);
    let summary = result.unwrap();
    assert_eq!(summary.kind, Kind::Completed);
    assert_eq!(summary.done, 1);
    assert_eq!(summary.evidence[0]["confirmedItems"], 1);
    assert_eq!(run.states, vec!["confirmed"]);
    assert_eq!(
        run.peer
            .requests
            .iter()
            .filter(|(command, _)| *command == 11080)
            .count(),
        1
    );
    assert!(crate::tasks::ENABLED.contains(&"equipmake"));
}
