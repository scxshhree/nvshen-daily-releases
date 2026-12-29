use super::*;
fn value(identity: &str, blocked: &str) -> Value {
    let mut row = serde_json::json!({"daily_state":"","goldtouch_state":"","daily_blocked":{},
        "daily_finalization_blocked":false});
    row["daily_blocked"][blocked] = serde_json::json!("unknown");
    let mut value = serde_json::json!({"schema":1,"enabled":false,"roles":{}});
    value["roles"][identity] = row;
    value
}
#[test]
fn both_original_guild_aliases_block_the_same_claim_without_rewriting() {
    let identity = "a".repeat(64);
    for alias in ["guildbox", "guildwar"] {
        let data = value(&identity, alias);
        assert!(
            check(&data, &identity, "guildbox").is_err()
                || check(&data, &identity, "guildwar").is_err()
        );
        assert!(check(&data, &"b".repeat(64), "guildbox").is_ok());
    }
}
#[test]
fn original_reserved_daily_and_invalid_state_are_never_treated_as_empty() {
    let identity = "a".repeat(64);
    for state in ["reserved", "blocked", "future-invalid"] {
        let mut data = value(&identity, "other");
        data["roles"][identity.as_str()]["daily_state"] = serde_json::json!(state);
        assert!(check(&data, &identity, "guildwar").is_err());
    }
}
#[test]
fn original_caretaker_mutation_invalidates_live_guard_without_reset() {
    let temp = tempfile::tempdir().unwrap();
    let identity = "a".repeat(64);
    let path = temp.path().join("unattended.json");
    let data = serde_json::json!({"schema":1,"enabled":false,"roles":{}});
    std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let guard = Guard::guildwar_box(temp.path(), &identity).unwrap();
    let mut raw = std::fs::read(&path).unwrap();
    raw.push(b' ');
    std::fs::write(&path, &raw).unwrap();
    assert!(guard.check_guildwar_box(&identity).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), raw);
}
