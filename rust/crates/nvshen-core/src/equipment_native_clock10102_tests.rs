use super::*;

#[derive(Clone, Copy, Debug)]
enum ClockCase {
    Valid,
    Rollback,
    Rejected,
    Malformed,
    RawTail,
}

fn clock_packet(fixture: &Fixture, case: ClockCase) -> Packet {
    let timestamp = match case {
        ClockCase::Rollback => NOW - 1,
        _ => NOW + 1,
    };
    let valid = packet(
        &fixture.codec,
        fixture.sequence + 1,
        10102,
        json!({"code":u8::from(!matches!(case, ClockCase::Rejected)),"timestamp":timestamp}),
    );
    let body = match case {
        ClockCase::Malformed => vec![1],
        ClockCase::RawTail => {
            let mut body = valid.body.to_vec();
            body.push(0x7f);
            body
        }
        _ => return valid,
    };
    let (data, tail) = match fixture.codec.decode(10102, &body) {
        Ok(decoded) => (Some(decoded.data), decoded.tail),
        Err(_) => (None, Vec::new()),
    };
    Packet {
        sequence: fixture.sequence + 1,
        command: 10102,
        body: body.into(),
        data,
        tail: tail.into(),
    }
}

fn frozen_fixture() -> Fixture {
    let mut fixture = Fixture::fresh();
    fixture.bag(vec![item(1, 40101, 3)], None);
    fixture.preview(40102, 0, 1, 1056);
    fixture.tracker.finish(Disposition::Observed).unwrap();
    fixture
}

fn assert_no_authority(snapshot: &NativeSnapshot) {
    let evidence = snapshot.evidence(None);
    assert_eq!(evidence["confirmedItems"], 0);
    assert_eq!(evidence["inventoryCompleteness"], "QuietWindowOnly");
    for key in [
        "allocationAuthority",
        "mutationAuthorized",
        "settlementAuthorized",
        "anotherAttemptAuthorized",
    ] {
        assert_eq!(evidence[key], false);
    }
}

#[test]
fn equipment_native_clock10102_invalidates_frozen_and_retained_current_snapshots() {
    let mut unrelated = frozen_fixture();
    let retained = unrelated.snapshot().unwrap();
    assert_no_authority(&retained);
    unrelated.push(12741, json!({"msg":"unrelated-control"}));
    assert!(retained.is_current());
    assert_eq!(unrelated.tracker.check(), Ok(()));
    assert_eq!(
        unrelated.snapshot().unwrap().evidence(None)["clock1199"]["command"],
        1199
    );

    let mut frozen_results = Vec::new();
    for case in [
        ClockCase::Valid,
        ClockCase::Rollback,
        ClockCase::Rejected,
        ClockCase::Malformed,
        ClockCase::RawTail,
    ] {
        let mut fixture = frozen_fixture();
        let retained = fixture.snapshot().unwrap();
        assert_no_authority(&retained);
        let before_cursor = fixture.sequence;
        let incoming = clock_packet(&fixture, case);
        let incoming_data = incoming.data.clone();
        let incoming_tail = incoming.tail.len();
        fixture.push_packet(incoming);
        let current = retained.is_current();
        let error = fixture.tracker.check().err();
        let fresh_accepted = fixture.snapshot().is_ok();
        eprintln!(
            "[equipment-clock10102-native] case={case:?} command=10102 before_cursor={before_cursor} after_cursor={} decoded={incoming_data:?} tail_bytes={incoming_tail} stale_current={current} fresh_accepted={fresh_accepted} error={error:?} consuming_authority=false",
            fixture.sequence,
        );
        assert_eq!(fixture.sequence, before_cursor + 1);
        if matches!(case, ClockCase::Valid) {
            assert_eq!(
                incoming_data,
                Some(json!({"code":1,"msg":"","timestamp":NOW+1,"world_lev":0}))
            );
            assert_eq!(incoming_tail, 0);
        }
        frozen_results.push((case, current, fresh_accepted, error));
    }

    let mut current_fixture = Fixture::fresh();
    current_fixture.tracker.operation = None;
    current_fixture.push(
        10302,
        json!({"lev":80,"coin":50000,"gold":100,"red_gold":7}),
    );
    let current_before = current_fixture.snapshot().unwrap();
    assert_no_authority(&current_before);
    current_fixture.push(10102, json!({"code":1,"timestamp":NOW+1}));
    let current_after = current_fixture.snapshot().unwrap();
    assert_no_authority(&current_after);
    let current_retained = current_before.is_current();
    let current_evidence = current_after.evidence(None);
    eprintln!(
        "[equipment-clock10102-native-current] command=10102 code=1 timestamp={} stale_current={current_retained} clock1199={} clock10102={} consuming_authority=false",
        NOW + 1,
        current_evidence["clock1199"],
        current_evidence["clock10102"],
    );

    let valid = frozen_results
        .iter()
        .find(|(case, _, _, _)| matches!(case, ClockCase::Valid))
        .unwrap();
    assert!(
        !valid.1 && !valid.2 && valid.3.is_some(),
        "CLOCK10102_RED_STALE_NATIVE: valid10102 left frozen snapshot current or accepted a new stale-window snapshot: {valid:?}"
    );
    assert!(
        !current_retained,
        "CLOCK10102_RED_STALE_NATIVE_CURRENT: an accepted newer10102 left the earlier no-operation snapshot current"
    );
    for (case, current, fresh_accepted, error) in frozen_results {
        assert!(!current && !fresh_accepted, "{case:?}");
        assert_eq!(
            error,
            Some(match case {
                ClockCase::Malformed | ClockCase::RawTail => NativeError::Packet,
                _ => NativeError::Invalidated,
            }),
            "{case:?}",
        );
    }
    assert_eq!(current_evidence["clock10102"]["command"], 10102);
    assert_eq!(current_evidence["clock10102"]["data"]["code"], 1);
    assert_eq!(current_evidence["clock10102"]["data"]["timestamp"], NOW + 1);
    assert!(current_evidence["clock1199"].is_null());
    assert_eq!(
        current_after.validate_wallet(&current_fixture.codec),
        Ok(50000)
    );
}
