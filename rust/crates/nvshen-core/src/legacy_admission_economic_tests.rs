use super::*;
use serde_json::json;

const ID: &str = "economic-fixture";

fn clear() -> Value {
    json!({"schema":1,"enabled":false,"roles":{(ID):{
        "daily_state":"done","daily_day":"2020-01-01"
    }}})
}

#[test]
fn economic_keys_share_only_the_two_known_canonical_fences() {
    for key in ["donate", "fx_guilddonate"] {
        assert_eq!(EconomicTask::legacy_key(key), Some(EconomicTask::Donation));
    }
    for key in ["equipmake", "fx_equip"] {
        assert_eq!(
            EconomicTask::legacy_key(key),
            Some(EconomicTask::EquipmentDaily)
        );
    }
    for key in ["sign", "actdaily", "guildbox", "11080", "unknown"] {
        assert_eq!(EconomicTask::legacy_key(key), None);
    }
    assert_eq!(EconomicTask::Donation.key(), "donate");
    assert_eq!(EconomicTask::EquipmentDaily.key(), "equipmake");
}

#[test]
fn economic_daily_reserved_and_blocked_remain_fences_on_every_date() {
    for state in ["reserved", "blocked"] {
        for day in ["2020-01-01", "2099-01-01"] {
            let mut value = clear();
            value["roles"][ID]["daily_state"] = json!(state);
            value["roles"][ID]["daily_day"] = json!(day);
            for task in [EconomicTask::Donation, EconomicTask::EquipmentDaily] {
                assert!(check_economic_projection(&value, ID, task).is_err());
            }
        }
    }
}

#[test]
fn each_economic_alias_blocks_its_canonical_task_without_blocking_the_other() {
    for (task, other) in [
        (EconomicTask::Donation, EconomicTask::EquipmentDaily),
        (EconomicTask::EquipmentDaily, EconomicTask::Donation),
    ] {
        for alias in task.fence_keys() {
            let mut value = clear();
            value["roles"][ID]["daily_blocked"] = json!({(*alias):"unknown"});
            assert!(check_economic_projection(&value, ID, task).is_err());
            assert!(check_economic_projection(&value, ID, other).is_ok());
        }
    }
}

#[test]
fn malformed_common_state_and_finalization_never_clear_economic_admission() {
    for bad in [
        json!({}),
        json!({"schema":1,"enabled":false,"roles":{(ID):null}}),
        json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_state":"unknown"}}}),
        json!({"schema":1,"enabled":false,"roles":{(ID):{"goldtouch_state":true}}}),
        json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_blocked":[]}}}),
        json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_blocked":{"other":1}}}}),
        json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_finalization_blocked":true}}}),
        json!({"schema":1,"enabled":false,"roles":{(ID):{"daily_finalization_blocked":"false"}}}),
    ] {
        for task in [EconomicTask::Donation, EconomicTask::EquipmentDaily] {
            assert!(check_economic_projection(&bad, ID, task).is_err());
        }
    }
    let mut good = clear();
    good["roles"][ID]["daily_finalization_blocked"] = json!(false);
    assert!(check_economic_projection(&good, ID, EconomicTask::Donation).is_ok());
}

#[test]
fn economic_projection_ignores_foreign_roles_but_keeps_selected_fences() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("unattended.json");
    let raw = br#"{"schema":1,"enabled":false,"roles":{"economic-fixture":{"daily_state":"done","daily_blocked":{"fx_equip":"unknown"},"history":[{"secret":"fixture-only"}]},"foreign":{"daily_state":"blocked"}}}"#;
    std::fs::write(&path, raw).unwrap();
    let projection = read(&path, ID).unwrap().unwrap();
    assert!(projection["roles"].get("foreign").is_none());
    assert!(projection["roles"][ID].get("history").is_none());
    assert!(Guard::acquire_economic(folder.path(), ID, EconomicTask::Donation).is_ok());
    assert!(Guard::acquire_economic(folder.path(), ID, EconomicTask::EquipmentDaily).is_err());
    assert_eq!(std::fs::read(path).unwrap(), raw);
}

#[test]
fn economic_readers_use_the_original_shared_lock_and_preserve_both_old_files() {
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("unattended.json");
    let lock = folder.path().join("unattended.lock");
    let raw = serde_json::to_vec(&clear()).unwrap();
    std::fs::write(&state, &raw).unwrap();
    std::fs::write(&lock, b"original-lock-bytes").unwrap();
    let first = Guard::acquire_economic(folder.path(), ID, EconomicTask::Donation).unwrap();
    let second = Guard::acquire(folder.path(), "other-role", "sign").unwrap();
    let writer = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock)
        .unwrap();
    assert!(writer.try_lock_exclusive().is_err());
    drop(first);
    assert!(writer.try_lock_exclusive().is_err());
    drop(second);
    writer.try_lock_exclusive().unwrap();
    FileExt::unlock(&writer).unwrap();
    assert_eq!(std::fs::read(lock).unwrap(), b"original-lock-bytes");
    assert_eq!(std::fs::read(state).unwrap(), raw);
}

#[test]
fn an_existing_exclusive_caretaker_lock_refuses_both_economic_tasks() {
    let folder = tempfile::tempdir().unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(folder.path().join("unattended.lock"))
        .unwrap();
    lock.try_lock_exclusive().unwrap();
    for task in [EconomicTask::Donation, EconomicTask::EquipmentDaily] {
        assert!(Guard::acquire_economic(folder.path(), ID, task).is_err());
    }
    FileExt::unlock(&lock).unwrap();
    assert!(Guard::acquire_economic(folder.path(), ID, EconomicTask::Donation).is_ok());
}

#[test]
fn an_economic_guard_rechecks_identity_and_changed_original_stamp() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("unattended.json");
    std::fs::write(&path, serde_json::to_vec(&clear()).unwrap()).unwrap();
    let guard = Guard::acquire_economic(folder.path(), ID, EconomicTask::Donation).unwrap();
    assert!(guard
        .check_economic("another-role", EconomicTask::Donation)
        .is_err());
    std::fs::write(&path, b"{changed-and-incomplete").unwrap();
    assert!(guard.check_economic(ID, EconomicTask::Donation).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"{changed-and-incomplete");
}

#[test]
fn duplicate_truncated_and_malformed_legacy_records_are_retained_on_refusal() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("unattended.json");
    for raw in [
        r#"{"schema":1,"enabled":false,"roles":{"economic-fixture":{},"economic-fixture":{}}}"#,
        r#"{"schema":1,"enabled":false,"roles":{"economic-fixture":{"daily_state":"done","daily_state":"blocked"}}}"#,
        r#"{"schema":1,"enabled":false,"roles":{"economic-fixture":{"history":[1,2"#,
        r#"{broken"#,
    ] {
        std::fs::write(&path, raw).unwrap();
        for task in [EconomicTask::Donation, EconomicTask::EquipmentDaily] {
            assert!(Guard::acquire_economic(folder.path(), ID, task).is_err());
        }
        assert_eq!(std::fs::read(&path).unwrap(), raw.as_bytes());
    }
}

#[test]
fn a_missing_state_stays_missing_and_a_later_state_is_not_silently_adopted() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("unattended.json");
    let guard = Guard::acquire_economic(folder.path(), ID, EconomicTask::Donation).unwrap();
    assert!(!path.exists());
    std::fs::write(&path, serde_json::to_vec(&clear()).unwrap()).unwrap();
    assert!(guard.check_economic(ID, EconomicTask::Donation).is_err());
}

#[test]
fn old_reward_alias_checks_and_public_admission_whitelist_are_not_broadened() {
    let folder = tempfile::tempdir().unwrap();
    for key in ["donate", "equipmake", "fx_guilddonate", "fx_equip"] {
        assert!(!crate::receipts::TASKS.contains(&key));
        assert!(Guard::acquire(folder.path(), ID, key).is_err());
    }
    let mut value = clear();
    value["roles"][ID]["daily_blocked"] = json!({"actdaily":"unknown"});
    assert!(check(&value, ID, "mainquest").is_err());
    assert!(check(&value, ID, "actbox").is_err());
    assert!(check_economic_projection(&value, ID, EconomicTask::Donation).is_ok());
}
