use super::*;

fn identity() -> String {
    "a".repeat(64)
}

struct Fixture {
    temp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("unattended.lock"), b"").unwrap();
        fs::write(
            temp.path().join("unattended.json"),
            serde_json::to_vec(&json!({
                "schema":1,"enabled":false,"roles":{(identity()):{
                    "daily_state":"done","daily_blocked":{},"daily_finalization_blocked":false
                }}
            }))
            .unwrap(),
        )
        .unwrap();
        Self { temp }
    }
    fn folder(&self) -> &Path {
        self.temp.path()
    }
    fn path(&self, rid: u32) -> PathBuf {
        self.folder()
            .join("pass_unlock_receipts")
            .join(format!("{}.json", receipt_key(rid, "ns_300").unwrap()))
    }
    fn write(&self, value: &Value) -> PathBuf {
        let path = self.path(7);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
        path
    }
    fn guard(&self, mode: Mode, entry: Entry) -> Result<PassGuard> {
        PassGuard::acquire(self.folder(), &identity(), 7, "ns_300", mode, entry)
    }
    fn journal(&self, name: &str, value: &Value) -> PathBuf {
        let folder = self
            .folder()
            .join("pass_unlock_receipts")
            .join("evidence")
            .join(receipt_key(7, "ns_300").unwrap());
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
        path
    }
}

fn receipt() -> Value {
    json!({"version":1,"role":[7,"ns_300"],"pending":null,"completed":{}})
}

fn token(query: u16, stage: &str, reward: u32) -> Value {
    json!({
        "query":query,"group":if query == 29331 {44} else {0},
        "end_time":1000,"day":0,"stage":stage,"reward_id":reward
    })
}

fn completed(query: u16, tracks: Option<Value>) -> Value {
    let mut value = token(query, "claim", 2);
    if let Some(tracks) = tracks {
        value["tracks"] = tracks;
    }
    value
}

fn state(query: u16, remaining: u32, junior: u8, senior: u8, flags: [(u8, u8); 2]) -> Value {
    let mut value = json!({
        "end_time":remaining,"activity":180,"junior_status":junior,"senior_status":senior,
        "reward_list":[
            {"reward_id":1,"status1":flags[0].0,"status2":flags[0].1},
            {"reward_id":2,"status1":flags[1].0,"status2":flags[1].1}
        ]
    });
    if query == 29331 {
        value["group_id"] = json!(44);
    }
    value
}

fn resources(gold: u32, items: Value) -> Value {
    json!({
        "items":items,"holiday":{},
        "money":{"lev":100,"activity":120,"coin":1000,"gold":gold,"red_gold":0}
    })
}

fn complete_journal(query: u16, activate: bool) -> Value {
    let before = state(
        query,
        900,
        if activate { 0 } else { 1 },
        0,
        [(0, 0), (0, 0)],
    );
    let mut events = Vec::new();
    let mut at = 100_u64;
    if activate {
        events.push(json!({"kind":"reserved","serverTime":at,"token":token(query,"activate",0)}));
        at += 1;
        events.push(json!({"kind":"activation-ack","serverTime":at,"reply":{"flag":1,"msg":""}}));
        at += 1;
        events.push(json!({
            "kind":"activation-verified","serverTime":at,
            "state":state(query, (1000-at) as u32, 1, 0, [(0,0),(0,0)]),
            "resources":resources(if query==29331 {900} else {850},json!({}))
        }));
        at += 1;
    }
    for id in 1..=2 {
        events.push(json!({"kind":"reserved","serverTime":at,"token":token(query,"claim",id)}));
        at += 1;
        events.push(json!({
            "kind":"claim-ack","serverTime":at,"token":token(query,"claim",id),
            "reply":{"flag":1,"msg":""}
        }));
        at += 1;
        events.push(json!({
            "kind":"claim-verified","serverTime":at,"token":token(query,"claim",id),
            "state":state(query,(1000-at) as u32,1,0,[(1,0),(if id==2 {1} else {0},0)])
        }));
        at += 1;
    }
    let items = if query == 29331 {
        json!({"3":100,"10001":100})
    } else {
        json!({"72005":15,"216001":5})
    };
    let final_items = if query == 29331 {
        json!({"10001":100})
    } else {
        items.clone()
    };
    let final_gold = match (query, activate) {
        (29331, true) => 1000,
        (29331, false) => 1100,
        (_, true) => 850,
        _ => 1000,
    };
    events.push(json!({
        "kind":"delivery-verified","serverTime":at,"resources":resources(final_gold,final_items),
        "confirmedClaims":2,"verifiedResourceDelivery":true
    }));
    at += 1;
    events.push(json!({
        "kind":"completed","serverTime":at,"confirmedClaims":2,"verifiedResourceDelivery":true
    }));
    json!({
        "version":1,"role":[7,"ns_300"],"before":before,
        "beforeResources":resources(1000,json!({})),
        "plan":{
            "query":query,"unlock":if activate {Some(if query==29331 {29332} else {29621})} else {None},
            "group":if query==29331 {44} else {0},"cost":if !activate {0} else if query==29331 {100} else {150},
            "rewardIds":[1,2],"items":items,"diamondReturn":if query==29331 {100} else {0},
            "policy":if !activate {"already-unlocked-earned-junior"} else if query==29331 {
                "immediate-diamond-return"
            } else {"user-authorized-meme-resources"}
        },
        "events":events
    })
}

fn completion<'a>(query: u16, tracks: &'a Tracks, ids: &'a [u32]) -> CompletionInput<'a> {
    CompletionInput {
        query,
        group: if query == 29331 { 44 } else { 0 },
        absolute_deadline: 1000,
        junior_owned: true,
        current_claimed: tracks,
        planned_reward_ids: ids,
        activate_junior: false,
    }
}

#[test]
fn role_only_python_name_matches_default_spaces_ascii_and_surrogate_pairs() {
    for (server, expected) in [
        ("ns_300", r#"[7, "ns_300"]"#),
        ("a\"b\\c", r#"[7, "a\"b\\c"]"#),
        ("n\n\t", r#"[7, "n\n\t"]"#),
        ("ns_\u{4e2d}\u{1f642}", r#"[7, "ns_\u4e2d\ud83d\ude42"]"#),
        ("\u{7f}\u{2028}", r#"[7, "\u007f\u2028"]"#),
    ] {
        assert_eq!(python_role_json(7, server).unwrap(), expected);
        assert_eq!(
            receipt_key(7, server).unwrap(),
            format!("{:x}", Sha256::digest(expected.as_bytes()))
        );
    }
    assert!(receipt_key(0, "ns_300").is_err());
    assert!(receipt_key(7, "").is_err());
}

#[test]
fn either_original_pending_family_refuses_every_execution_entry_before_fixture_io() {
    for query in [29331, 29620] {
        for entry in [Entry::Canonical, Entry::NativeHoliday] {
            let fixture = Fixture::new();
            let mut value = receipt();
            value["pending"] = token(query, "claim", 2);
            let path = fixture.write(&value);
            let raw = fs::read(&path).unwrap();
            let mut fixture_queries = 0;
            for _ in 0..2 {
                if let Ok(guard) = fixture.guard(Mode::Execute, entry) {
                    guard.check().unwrap();
                    fixture_queries += 1;
                }
            }
            assert_eq!(fixture_queries, 0);
            assert_eq!(fs::read(&path).unwrap(), raw);
            assert!(!path.with_extension("lock").exists());
        }
    }
}

#[test]
fn genuine_preview_retains_pending_and_existing_sentinel_without_creating_locks() {
    let fixture = Fixture::new();
    let mut value = receipt();
    value["pending"] = token(29331, "activate", 0);
    let path = fixture.write(&value);
    let lock = path.with_extension("lock");
    fs::write(&lock, b"old-crash-sentinel").unwrap();
    let before = fs::read(&path).unwrap();
    let caretaker = fs::read(fixture.folder().join("unattended.json")).unwrap();
    let guard = fixture.guard(Mode::Preview, Entry::NativeHoliday).unwrap();
    assert_eq!(guard.mode(), Mode::Preview);
    guard.check().unwrap();
    assert_eq!(guard.evidence()["pending"]["query"], 29331);
    assert_eq!(guard.evidence()["nativeAuthority"], false);
    drop(guard);
    assert_eq!(fs::read(&lock).unwrap(), b"old-crash-sentinel");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        fs::read(fixture.folder().join("unattended.json")).unwrap(),
        caretaker
    );
    let clean = Fixture::new();
    let guard = clean.guard(Mode::Preview, Entry::Canonical).unwrap();
    assert!(!clean.folder().join("pass_unlock_receipts").exists());
    drop(guard);
    assert!(!clean.folder().join("pass_unlock_receipts").exists());
}

#[test]
fn preview_does_not_create_a_missing_original_caretaker_lock() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.folder().join("unattended.lock")).unwrap();
    assert!(fixture.guard(Mode::Preview, Entry::Canonical).is_err());
    assert!(!fixture.folder().join("unattended.lock").exists());
    assert!(!fixture.folder().join("pass_unlock_receipts").exists());
}

#[test]
fn any_existing_empty_or_stale_sentinel_refuses_execution_without_replacing_it() {
    for contents in [b"".as_slice(), b"old-crashed-owner".as_slice()] {
        let fixture = Fixture::new();
        let path = fixture.write(&receipt()).with_extension("lock");
        fs::write(&path, contents).unwrap();
        for _ in 0..2 {
            assert!(fixture.guard(Mode::Execute, Entry::Canonical).is_err());
            assert_eq!(fs::read(&path).unwrap(), contents);
        }
    }
}

#[test]
fn distinct_roles_hold_shared_caretaker_but_same_role_cannot_escape_by_account_digest() {
    let fixture = Fixture::new();
    let first = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
    let other_identity = "b".repeat(64);
    assert!(PassGuard::acquire(
        fixture.folder(),
        &other_identity,
        7,
        "ns_300",
        Mode::Execute,
        Entry::NativeHoliday
    )
    .is_err());
    let second = PassGuard::acquire(
        fixture.folder(),
        &other_identity,
        8,
        "ns_300",
        Mode::Execute,
        Entry::Canonical,
    )
    .unwrap();
    let writer = OpenOptions::new()
        .read(true)
        .write(true)
        .open(fixture.folder().join("unattended.lock"))
        .unwrap();
    assert!(FileExt::try_lock_exclusive(&writer).is_err());
    first.check().unwrap();
    second.check().unwrap();
    drop(first);
    assert!(FileExt::try_lock_exclusive(&writer).is_err());
    drop(second);
    FileExt::try_lock_exclusive(&writer).unwrap();
    FileExt::unlock(&writer).unwrap();
    #[cfg(windows)]
    assert!(!fixture.path(7).with_extension("lock").exists());
    #[cfg(not(windows))]
    assert!(fixture.path(7).with_extension("lock").exists());
}

#[test]
fn canonical_and_native_entry_caretaker_fences_are_not_dummy_reward_admission() {
    for (alias, entry) in [
        ("battlepass", Entry::Canonical),
        ("battlepass", Entry::NativeHoliday),
        ("actclaim", Entry::NativeHoliday),
        ("festival", Entry::NativeHoliday),
    ] {
        let fixture = Fixture::new();
        let path = fixture.folder().join("unattended.json");
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["roles"][identity().as_str()]["daily_blocked"][alias] = json!("unknown");
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let raw = fs::read(&path).unwrap();
        assert!(fixture.guard(Mode::Execute, entry).is_err(), "{alias}");
        let preview = fixture.guard(Mode::Preview, entry).unwrap();
        preview.check().unwrap();
        assert_eq!(fs::read(&path).unwrap(), raw);
    }
    for (field, value) in [
        ("daily_state", json!("reserved")),
        ("daily_state", json!("blocked")),
        ("daily_state", json!("future")),
        ("daily_finalization_blocked", json!(true)),
    ] {
        let fixture = Fixture::new();
        let path = fixture.folder().join("unattended.json");
        let mut state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        state["roles"][identity().as_str()][field] = value;
        fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
        assert!(fixture.guard(Mode::Execute, Entry::Canonical).is_err());
    }
}

#[test]
fn malformed_unknown_duplicate_nonfinite_and_oversized_receipts_never_become_empty() {
    for fault in [
        "version",
        "role",
        "missingPending",
        "pendingStage",
        "pendingReward",
        "group",
        "duplicateTracks",
        "badTracks",
        "nullTracks",
        "unknown",
        "duplicateJson",
        "nonfinite",
        "oversized",
    ] {
        let fixture = Fixture::new();
        let mut value = receipt();
        value["completed"]["29620"] = completed(29620, Some(json!({"junior":[1,2],"senior":[]})));
        match fault {
            "version" => value["version"] = json!(true),
            "role" => value["role"] = json!([8, "ns_300"]),
            "missingPending" => {
                value.as_object_mut().unwrap().remove("pending");
            }
            "pendingStage" => value["pending"] = token(29620, "future", 0),
            "pendingReward" => value["pending"] = token(29620, "activate", 2),
            "group" => value["completed"]["29620"]["group"] = json!(44),
            "duplicateTracks" => value["completed"]["29620"]["tracks"]["junior"] = json!([1, 1, 2]),
            "badTracks" => value["completed"]["29620"]["tracks"]["senior"] = json!([true]),
            "nullTracks" => value["completed"]["29620"]["tracks"] = Value::Null,
            "unknown" => value["completed"]["29620"]["unknown"] = json!(0),
            _ => {}
        }
        let path = fixture.write(&value);
        match fault {
            "duplicateJson" => fs::write(&path,
                br#"{"version":1,"role":[7,"ns_300"],"pending":null,"pending":null,"completed":{}}"#).unwrap(),
            "nonfinite" => fs::write(&path,
                br#"{"version":1,"role":[7,"ns_300"],"pending":null,"completed":{"29620":NaN}}"#).unwrap(),
            "oversized" => fs::write(&path,vec![b' ';MAX_RECEIPT as usize + 1]).unwrap(),
            _ => {}
        }
        let raw = fs::read(&path).unwrap();
        assert!(
            fixture.guard(Mode::Execute, Entry::Canonical).is_err(),
            "{fault}"
        );
        assert!(
            fixture.guard(Mode::Preview, Entry::Canonical).is_err(),
            "{fault}"
        );
        assert_eq!(fs::read(&path).unwrap(), raw);
        assert!(!path.with_extension("lock").exists());
    }
}

#[test]
fn explicit_dual_tracks_protect_both_rollbacks_and_allow_a_new_senior_lower_tier() {
    let fixture = Fixture::new();
    let mut value = receipt();
    value["completed"]["29620"] = completed(29620, Some(json!({"junior":[1,2],"senior":[]})));
    fixture.write(&value);
    let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
    let tracks = Tracks::new(vec![1, 2], vec![]).unwrap();
    assert_eq!(
        guard
            .check_completion(completion(29620, &tracks, &[1, 2]))
            .unwrap(),
        CompletionObservation::TracksCompatible {
            recovered_from_journal: false
        }
    );
    let rolled_back = Tracks::new(vec![2], vec![]).unwrap();
    assert!(guard
        .check_completion(completion(29620, &rolled_back, &[1]))
        .is_err());
    let mut activation = completion(29620, &tracks, &[1, 2]);
    activation.junior_owned = false;
    activation.activate_junior = true;
    assert!(guard.check_completion(activation).is_err());
    drop(guard);
    let other = Fixture::new();
    let mut value = receipt();
    value["completed"]["29620"] = completed(29620, Some(json!({"junior":[],"senior":[1,2]})));
    other.write(&value);
    let guard = other.guard(Mode::Execute, Entry::Canonical).unwrap();
    let tracks = Tracks::new(vec![], vec![1, 2]).unwrap();
    let mut first_junior = completion(29620, &tracks, &[1, 2]);
    first_junior.junior_owned = false;
    first_junior.activate_junior = true;
    assert!(guard.check_completion(first_junior).is_ok());
    let rollback = Tracks::new(vec![], vec![2]).unwrap();
    assert!(guard
        .check_completion(completion(29620, &rollback, &[1]))
        .is_err());
}

#[test]
fn old_completion_requires_exactly_one_complete_original_delivery_journal_for_lower_tiers() {
    for query in [29331, 29620] {
        for activated in [false, true] {
            let fixture = Fixture::new();
            let mut value = receipt();
            value["completed"][query.to_string()] = completed(query, None);
            fixture.write(&value);
            fixture.journal(
                "11111111111111111111111111111111.json",
                &complete_journal(query, activated),
            );
            let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
            let tracks = Tracks::new(vec![1, 2], vec![]).unwrap();
            assert_eq!(
                guard
                    .check_completion(completion(query, &tracks, &[1, 2]))
                    .unwrap(),
                CompletionObservation::TracksCompatible {
                    recovered_from_journal: true
                }
            );
        }
    }
    for fault in [
        "absent",
        "ambiguous",
        "missingCompleted",
        "wrongRole",
        "wrongPlan",
        "wrongDeadline",
        "partialClaim",
        "terminalCount",
    ] {
        let fixture = Fixture::new();
        let mut value = receipt();
        value["completed"]["29620"] = completed(29620, None);
        fixture.write(&value);
        let mut journal = complete_journal(29620, false);
        match fault {
            "missingCompleted" => {
                journal["events"].as_array_mut().unwrap().pop();
            }
            "wrongRole" => journal["role"] = json!([8, "ns_300"]),
            "wrongPlan" => journal["plan"]["rewardIds"] = json!([2]),
            "wrongDeadline" => journal["events"][5]["state"]["end_time"] = json!(1),
            "partialClaim" => journal["events"][5]["state"]["reward_list"][1]["status1"] = json!(0),
            "terminalCount" => journal["events"][7]["confirmedClaims"] = json!(1),
            _ => {}
        }
        if fault != "absent" {
            fixture.journal("11111111111111111111111111111111.json", &journal);
        }
        if fault == "ambiguous" {
            fixture.journal("22222222222222222222222222222222.json", &journal);
        }
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        let tracks = Tracks::new(vec![1, 2], vec![]).unwrap();
        assert!(
            guard
                .check_completion(completion(29620, &tracks, &[1, 2]))
                .is_err(),
            "{fault}"
        );
        assert_eq!(
            guard
                .check_completion(completion(29620, &tracks, &[3]))
                .unwrap(),
            CompletionObservation::HigherTiersOnly
        );
    }
}

#[test]
fn delayed_debit_inventory_uses_original_ack_event_bounds_not_a_fabricated_state_timestamp() {
    for fault in [
        "none",
        "outsideActivationBound",
        "wrongClaimCountdown",
        "tooFastWithinDeadlineTolerance",
    ] {
        let fixture = Fixture::new();
        let mut value = receipt();
        value["completed"]["29331"] = completed(29331, None);
        fixture.write(&value);
        let mut journal = complete_journal(29331, true);
        // The unlocked state is observed at102; activation-verified is logged
        // after five seconds of debit bags, at107. Later claims really occur later.
        journal["events"][2]["serverTime"] = json!(107);
        for event in journal["events"].as_array_mut().unwrap().iter_mut().skip(3) {
            event["serverTime"] = json!(event["serverTime"].as_u64().unwrap() + 5);
            if event["kind"] == "claim-verified" {
                event["state"]["end_time"] =
                    json!(event["state"]["end_time"].as_u64().unwrap() - 5);
            }
        }
        match fault {
            "outsideActivationBound" => journal["events"][2]["state"]["end_time"] = json!(889),
            "wrongClaimCountdown" => journal["events"][5]["state"]["end_time"] = json!(875),
            "tooFastWithinDeadlineTolerance" => {
                journal["events"][5]["state"]["end_time"] = json!(893);
                journal["events"][8]["state"]["end_time"] = json!(884);
            }
            _ => {}
        }
        fixture.journal("11111111111111111111111111111111.json", &journal);
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        let tracks = Tracks::new(vec![1, 2], vec![]).unwrap();
        let observed = guard.check_completion(completion(29331, &tracks, &[1, 2]));
        if fault == "none" {
            assert_eq!(
                observed.unwrap(),
                CompletionObservation::TracksCompatible {
                    recovered_from_journal: true
                }
            );
        } else {
            assert!(observed.is_err(), "{fault}");
        }
    }
}

#[test]
fn completed_period_group_and_later_period_are_compared_without_clearing_original_bytes() {
    let fixture = Fixture::new();
    let mut value = receipt();
    value["completed"]["29331"] = completed(29331, Some(json!({"junior":[1,2],"senior":[]})));
    let path = fixture.write(&value);
    let raw = fs::read(&path).unwrap();
    let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
    let tracks = Tracks::new(vec![1, 2], vec![]).unwrap();
    let mut wrong = completion(29331, &tracks, &[3]);
    wrong.group = 45;
    assert!(guard.check_completion(wrong).is_err());
    let mut earlier = completion(29331, &tracks, &[3]);
    earlier.absolute_deadline = 996;
    assert!(guard.check_completion(earlier).is_err());
    let mut later = completion(29331, &tracks, &[1]);
    later.group = 45;
    later.absolute_deadline = 1004;
    assert_eq!(
        guard.check_completion(later).unwrap(),
        CompletionObservation::LaterPeriod
    );
    assert_eq!(fs::read(&path).unwrap(), raw);
}

#[test]
fn receipt_replacement_creation_deletion_and_same_stamp_bytes_invalidate_the_guard() {
    for fault in ["replace", "created", "delete", "sameStamp"] {
        let fixture = Fixture::new();
        let path = if fault == "created" {
            fixture.path(7)
        } else {
            fixture.write(&receipt())
        };
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        match fault {
            "replace" => {
                fs::rename(&path, path.with_extension("old")).unwrap();
                fs::write(&path, serde_json::to_vec(&receipt()).unwrap()).unwrap();
            }
            "created" => fs::write(&path, serde_json::to_vec(&receipt()).unwrap()).unwrap(),
            "delete" => fs::remove_file(&path).unwrap(),
            _ => {
                let stamp = fs::metadata(&path).unwrap().modified().unwrap();
                let mut value = receipt();
                value["role"][0] = json!(8);
                fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
                File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_times(std::fs::FileTimes::new().set_modified(stamp))
                    .unwrap();
            }
        }
        assert!(guard.check().is_err(), "{fault}");
    }
}

#[test]
fn caretaker_bytes_and_shared_lock_path_custody_are_checked_not_only_mtime() {
    for fault in ["sameStamp", "lockReplace"] {
        let fixture = Fixture::new();
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        if fault == "sameStamp" {
            let path = fixture.folder().join("unattended.json");
            let stamp = fs::metadata(&path).unwrap().modified().unwrap();
            let mut raw = fs::read(&path).unwrap();
            let index = raw.iter().position(|byte| *byte == b'a').unwrap();
            raw[index] = b'b';
            fs::write(&path, &raw).unwrap();
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(stamp))
                .unwrap();
        } else {
            let path = fixture.folder().join("unattended.lock");
            match fs::rename(&path, fixture.folder().join("unattended.old")) {
                Ok(()) => fs::write(&path, b"foreign").unwrap(),
                Err(_) => {
                    guard.check().unwrap();
                    continue;
                }
            }
        }
        assert!(guard.check().is_err(), "{fault}");
    }
}

#[test]
fn owned_sentinel_replacement_or_write_is_denied_or_preserved_without_foreign_cleanup() {
    let fixture = Fixture::new();
    let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
    let path = fixture.path(7).with_extension("lock");
    match fs::rename(&path, path.with_extension("foreign-old")) {
        Ok(()) => {
            fs::write(&path, b"foreign-new-owner").unwrap();
            assert!(guard.check().is_err());
            drop(guard);
            assert_eq!(fs::read(&path).unwrap(), b"foreign-new-owner");
        }
        Err(_) => {
            assert!(fs::write(&path, b"foreign-write").is_err());
            guard.check().unwrap();
            drop(guard);
        }
    }
}

#[test]
fn explicit_unresolved_native_retention_leaves_the_owned_sentinel_as_a_restart_fence() {
    let fixture = Fixture::new();
    let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
    let path = fixture.path(7).with_extension("lock");
    let original = fs::read(&path).unwrap();
    guard.retain_sentinel();
    guard.check().unwrap();
    drop(guard);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(fixture.guard(Mode::Execute, Entry::NativeHoliday).is_err());
    let preview = fixture.guard(Mode::Preview, Entry::Canonical).unwrap();
    preview.check().unwrap();
}

#[test]
fn original_journal_bytes_and_candidate_set_remain_immutable_through_operation() {
    for fault in ["bytes", "newCandidate"] {
        let fixture = Fixture::new();
        let mut value = receipt();
        value["completed"]["29620"] = completed(29620, None);
        fixture.write(&value);
        let journal = complete_journal(29620, false);
        let path = fixture.journal("11111111111111111111111111111111.json", &journal);
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        if fault == "bytes" {
            let mut raw = fs::read(&path).unwrap();
            raw.push(b' ');
            fs::write(&path, raw).unwrap();
        } else {
            fixture.journal("22222222222222222222222222222222.json", &journal);
        }
        assert!(guard.check().is_err());
    }
}

#[test]
fn duplicate_or_nonfinite_original_evidence_refuses_instead_of_recovering_tracks() {
    for raw in [
        br#"{"version":1,"version":1}"#.as_slice(),
        br#"{"events":[{"serverTime":1,"serverTime":2}]}"#.as_slice(),
        br#"{"events":[{"serverTime":1e999}]}"#.as_slice(),
    ] {
        let fixture = Fixture::new();
        let mut value = receipt();
        value["completed"]["29620"] = completed(29620, None);
        fixture.write(&value);
        let path = fixture.journal("11111111111111111111111111111111.json", &json!({}));
        fs::write(&path, raw).unwrap();
        assert!(fixture.guard(Mode::Execute, Entry::Canonical).is_err());
        assert_eq!(fs::read(&path).unwrap(), raw);
        assert!(!fixture.path(7).with_extension("lock").exists());
    }
}

#[test]
fn parent_paths_never_redirect_receipt_or_remove_a_foreign_sentinel() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::new();
        let foreign = tempfile::tempdir().unwrap();
        symlink(
            foreign.path(),
            fixture.folder().join("pass_unlock_receipts"),
        )
        .unwrap();
        assert!(fixture.guard(Mode::Execute, Entry::Canonical).is_err());
        assert!(fs::read_dir(foreign.path()).unwrap().next().is_none());
        let fixture = Fixture::new();
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        let directory = fixture.folder().join("pass_unlock_receipts");
        fs::rename(&directory, fixture.folder().join("pass-original")).unwrap();
        symlink(foreign.path(), &directory).unwrap();
        let path = foreign
            .path()
            .join(format!("{}.lock", receipt_key(7, "ns_300").unwrap()));
        fs::write(&path, b"foreign").unwrap();
        assert!(guard.check().is_err());
        drop(guard);
        assert_eq!(fs::read(&path).unwrap(), b"foreign");
    }
    #[cfg(windows)]
    {
        let fixture = Fixture::new();
        let guard = fixture.guard(Mode::Execute, Entry::Canonical).unwrap();
        let directory = fixture.folder().join("pass_unlock_receipts");
        match fs::rename(&directory, fixture.folder().join("pass-original")) {
            Ok(()) => {
                fs::create_dir(&directory).unwrap();
                let path = fixture.path(7).with_extension("lock");
                fs::write(&path, b"foreign").unwrap();
                assert!(guard.check().is_err());
                drop(guard);
                assert_eq!(fs::read(&path).unwrap(), b"foreign");
            }
            Err(_) => guard.check().unwrap(),
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let fixture = Fixture::new();
        assert!(fixture.guard(Mode::Execute, Entry::Canonical).is_err());
    }
}
