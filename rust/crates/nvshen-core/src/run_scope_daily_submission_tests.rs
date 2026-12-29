use super::*;
use crate::{
    assets::SessionNonce,
    codec::Codec,
    login::gateway::Role,
    run_scope::{NativeClock, RunScope},
    settings::Store,
    tasks::ExecutionAdmission,
    transport::Packet,
};
use serde_json::{json, Value};
use tokio::time::Instant;

const NOW: i64 = 1793621877;

#[test]
fn typed_admission_is_checked_again_by_the_final_guard_not_only_its_first_preparation() {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("task_params.json"),
        br#"{"dailytask":{}}"#,
    )
    .unwrap();
    std::fs::write(source.path().join("unattended.lock"), b"").unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let role = Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 1,
    };
    let admission = original
        .daily_submission_admission("fixture", "gjx", &role)
        .unwrap();
    let constraints = Constraints::role_day();
    constraints
        .require_daily_submission(admission.clone(), &role)
        .unwrap();
    assert!(constraints
        .require_daily_submission(admission, &role)
        .is_err());
    let nonce = SessionNonce::generate();
    let scope = RunScope::synthetic(&role, NOW, nonce).unwrap();
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut data: Value = codec.schema.recv["10301"]
        .iter()
        .map(|field| {
            (
                field.name.clone(),
                match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                },
            )
        })
        .collect();
    data["rid"] = json!(7);
    data["srv_id"] = json!("ns_300");
    data["name"] = json!("Fixture");
    let body = crate::codec::encode_fields(&codec.schema.recv["10301"], &data, 0).unwrap();
    let packet = Packet {
        sequence: 1,
        command: 10301,
        body: body.into(),
        data: Some(data),
        tail: vec![].into(),
    };
    let clock = NativeClock {
        sequence: 2,
        time: Some(NOW),
        at: Instant::now(),
    };
    let guard = scope
        .check(&codec, nonce, Some(&packet), Some(&clock), 0, &constraints)
        .unwrap();
    assert!(guard
        .recheck(
            &codec,
            SessionNonce::generate(),
            Some(&packet),
            Some(&clock),
            0
        )
        .is_err());
    let next_day = NativeClock {
        sequence: 3,
        time: Some(NOW + 86400),
        at: Instant::now(),
    };
    assert!(guard
        .recheck(&codec, nonce, Some(&packet), Some(&next_day), 0)
        .is_err());
    store
        .save_task(saved.revision.as_deref(), "dailytask", json!({"stop_at":0}))
        .unwrap();
    assert!(guard
        .recheck(&codec, nonce, Some(&packet), Some(&clock), 0)
        .is_err());
}
