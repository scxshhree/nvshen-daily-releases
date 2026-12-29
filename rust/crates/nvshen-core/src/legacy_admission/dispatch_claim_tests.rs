use super::*;
use serde_json::json;

#[cfg(windows)]
#[test]
fn guildbox_checks_dispatch_maintenance_and_both_original_unknown_aliases() {
    for fence in [
        json!({"maintenance_state":"reserved"}),
        json!({"maintenance_state":"blocked"}),
        json!({"maintenance_state":true}),
        json!({"daily_blocked":{"dispatch":"unknown"}}),
        json!({"daily_blocked":{"guildbox":"unknown"}}),
        json!({"daily_state":"reserved"}),
        json!({"daily_finalization_blocked":true}),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let admission = crate::settings::dispatch_claim::fixture_admission(
            folder.path(),
            json!({"claim_war":false,"claim_voyage":true}),
            Entry::GuildBoxPart,
        )
        .unwrap();
        std::fs::write(
            admission.folder().join("unattended.json"),
            serde_json::to_vec(&json!({
                "schema":1,"enabled":false,"roles":{"fixture":fence}
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(DispatchLegacy::acquire(&admission, "fixture").is_err());
    }
}
#[cfg(windows)]
#[test]
fn original_unknowns_survive_restart_day_and_caretaker_bytes_are_not_rewritten() {
    let folder = tempfile::tempdir().unwrap();
    let admission = crate::settings::dispatch_claim::fixture_admission(
        folder.path(),
        json!({"claim_only":true}),
        Entry::DispatchOnly,
    )
    .unwrap();
    let path = admission.folder().join("unattended.json");
    let raw = br#"{"schema":1,"enabled":false,"roles":{"fixture":{"daily_state":"done","maintenance_state":"blocked","maintenance_day":"2020-01-01"}}}"#;
    std::fs::write(&path, raw).unwrap();
    for _ in 0..2 {
        assert!(DispatchLegacy::acquire(&admission, "fixture").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
    }
}
#[cfg(windows)]
#[test]
fn changed_legacy_stamp_refuses_without_clearing_or_creating_a_statistics_database() {
    let folder = tempfile::tempdir().unwrap();
    let admission = crate::settings::dispatch_claim::fixture_admission(
        folder.path(),
        json!({"claim_only":true}),
        Entry::DispatchOnly,
    )
    .unwrap();
    let guard = DispatchLegacy::acquire(&admission, "fixture").unwrap();
    std::fs::write(
        admission.folder().join("unattended.json"),
        br#"{"schema":1,"enabled":false,"roles":{}}"#,
    )
    .unwrap();
    assert!(guard.check().is_err());
    assert!(!admission.folder().join("diamond_spending.sqlite3").exists());
}
