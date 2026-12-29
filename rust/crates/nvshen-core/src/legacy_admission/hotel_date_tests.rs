use super::*;
fn data(identity: &str) -> Value {
    let mut value = serde_json::json!({"schema":1,"enabled":false,"roles":{}});
    value["roles"][identity] =
        serde_json::json!({"daily_state":"","daily_blocked":{},"daily_finalization_blocked":false});
    value
}
#[test]
fn original_date_daily_blocked_and_reserved_unknowns_are_not_emptied() {
    let identity = "a".repeat(64);
    for fault in ["blocked", "reserved", "invalid", "final"] {
        let mut value = data(&identity);
        match fault {
            "blocked" => {
                value["roles"][identity.as_str()]["daily_blocked"]["date"] =
                    serde_json::json!("unknown")
            }
            "reserved" => {
                value["roles"][identity.as_str()]["daily_state"] = serde_json::json!("reserved")
            }
            "invalid" => {
                value["roles"][identity.as_str()]["daily_state"] = serde_json::json!("future")
            }
            _ => {
                value["roles"][identity.as_str()]["daily_finalization_blocked"] =
                    serde_json::json!(true)
            }
        }
        assert!(check(&value, &identity, "date").is_err());
        assert!(check(&value, &"b".repeat(64), "date").is_ok());
    }
}
#[test]
fn original_date_live_guard_detects_later_caretaker_mutation_in_place() {
    let temp = tempfile::tempdir().unwrap();
    let identity = "a".repeat(64);
    let path = temp.path().join("unattended.json");
    std::fs::write(&path, serde_json::to_vec(&data(&identity)).unwrap()).unwrap();
    let guard = Guard::hotel_date(temp.path(), &identity).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b' ');
    std::fs::write(&path, &bytes).unwrap();
    assert!(guard.check_hotel_date(&identity).is_err());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}
