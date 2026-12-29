//! Pure identity/lineage controls, separate from the real elapsed availability holds.
use super::*;

const NOW: i64 = 1_793_621_877;

fn sample(age: Duration) -> (SessionNonce, NativeTime, NativeClock) {
    let nonce = SessionNonce::generate();
    let at = Instant::now() - age;
    let clock = NativeClock { sequence: 7, time: Some(NOW), at };
    let retained = NativeTime {
        nonce, sequence: 7, time: NOW, at,
        lineage: ClockLineage { time: NOW, at, plateau_at: at },
    };
    (nonce, retained, clock)
}

#[test]
fn tower_reservation04_age_uses_original_nine_second_mutation_threshold() {
    for (age, aged) in [(0,false),(3,false),(9,true),(10,true),(15,true)] {
        let (nonce, retained, clock) = sample(Duration::from_secs(age));
        let (time, actual_aged) = retained.tower_reservation_age(nonce, Some(&clock)).unwrap();
        assert_eq!(actual_aged, aged);
        assert!(time >= NOW + i64::try_from(age).unwrap());
    }
    assert_eq!(NATIVE_CLOCK_MAX_AGE, Duration::from_secs(10));
    assert_eq!(MUTATION_CLOCK_REUSE_MAX_AGE, Duration::from_secs(9));
}

#[test]
fn tower_reservation04_age_refuses_foreign_missing_invalid_or_replaced_native_sample() {
    let (nonce, retained, clock) = sample(Duration::from_secs(11));
    assert_eq!(
        retained.tower_reservation_age(SessionNonce::generate(), Some(&clock)),
        Err(Cause::ScopeChanged),
    );
    assert_eq!(retained.tower_reservation_age(nonce, None), Err(Cause::ScopeChanged));
    for changed in [
        NativeClock { sequence: 0, time: clock.time, at: clock.at },
        NativeClock { sequence: 6, time: clock.time, at: clock.at },
        NativeClock { sequence: 8, time: clock.time, at: clock.at },
        NativeClock { sequence: 7, time: None, at: clock.at },
        NativeClock { sequence: 7, time: Some(NOW - 1), at: clock.at },
        NativeClock { sequence: 7, time: Some(NOW + 1), at: clock.at },
        NativeClock { sequence: 7, time: clock.time, at: clock.at - Duration::from_millis(1) },
        NativeClock { sequence: 7, time: clock.time, at: clock.at + Duration::from_millis(1) },
    ] {
        assert_eq!(
            retained.tower_reservation_age(nonce, Some(&changed)),
            Err(Cause::ScopeChanged),
        );
    }
}

#[test]
fn tower_reservation04_age_refuses_broken_lineage_and_future_or_overflow_time() {
    let (nonce, retained, clock) = sample(Duration::from_secs(11));
    let mut changed = retained.clone();
    changed.lineage.plateau_at = changed.at + Duration::from_millis(1);
    assert_eq!(changed.tower_reservation_age(nonce, Some(&clock)), Err(Cause::ScopeChanged));
    let mut changed = retained.clone();
    changed.lineage.at = changed.lineage.plateau_at + Duration::from_millis(1);
    assert_eq!(changed.tower_reservation_age(nonce, Some(&clock)), Err(Cause::ScopeChanged));
    let mut changed = retained.clone();
    changed.lineage.time += 2;
    assert_eq!(changed.tower_reservation_age(nonce, Some(&clock)), Err(Cause::ScopeChanged));
    let mut changed = retained.clone();
    let future = Instant::now() + Duration::from_secs(1);
    changed.at = future;
    changed.lineage = ClockLineage { time: NOW, at: future, plateau_at: future };
    let future_clock = NativeClock { sequence: 7, time: Some(NOW), at: future };
    assert_eq!(
        changed.tower_reservation_age(nonce, Some(&future_clock)),
        Err(Cause::ScopeChanged),
    );
    let mut changed = retained;
    changed.time = i64::MAX;
    changed.lineage.time = i64::MAX;
    let overflow = NativeClock { sequence: 7, time: Some(i64::MAX), at: clock.at };
    assert_eq!(
        changed.tower_reservation_age(nonce, Some(&overflow)),
        Err(Cause::ScopeChanged),
    );
}

#[test]
fn tower_reservation04_replacement_does_not_restart_original_lineage_floor() {
    let (nonce, first, old) = sample(Duration::from_secs(11));
    let at = Instant::now();
    let next = NativeClock { sequence: 8, time: Some(NOW + 11), at };
    let continued = next.observation(nonce).unwrap().continue_from(&first).unwrap();
    assert_eq!(continued.lineage.time, first.lineage.time);
    assert_eq!(continued.lineage.at, first.lineage.at);
    assert_eq!(continued.tower_reservation_age(nonce, Some(&old)), Err(Cause::ScopeChanged));
    assert!(!continued.tower_reservation_age(nonce, Some(&next)).unwrap().1);
    let frozen = NativeClock { sequence: 8, time: Some(NOW), at };
    assert_eq!(
        frozen.observation(nonce).unwrap().continue_from(&first).err(),
        Some(Cause::ScopeChanged),
    );
    let rollback = NativeClock { sequence: 8, time: Some(NOW - 1), at };
    assert_eq!(
        rollback.observation(nonce).unwrap().continue_from(&first).err(),
        Some(Cause::ScopeChanged),
    );
}
