//! Pure clock projection regressions; no socket, sleeps or gameplay proof.
use super::*;

const BASE: i64 = 1793621877;

fn sample(nonce: SessionNonce, sequence: u64, time: i64, at: Instant) -> NativeTime {
    NativeTime {
        nonce,
        sequence,
        time,
        at,
        lineage: ClockLineage {
            time,
            at,
            plateau_at: at,
        },
    }
}

fn packet(codec: &Codec, command: u16, sequence: u64, values: Value) -> Packet {
    let fields = &codec.schema.recv[&command.to_string()];
    let data: Value = fields
        .iter()
        .map(|field| {
            let value = values.get(&field.name).cloned().unwrap_or_else(|| {
                match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                }
            });
            (field.name.clone(), value)
        })
        .collect();
    let body = crate::codec::encode_fields(fields, &data, 0).unwrap();
    Packet {
        sequence,
        command,
        body: body.into(),
        data: Some(data),
        tail: vec![].into(),
    }
}

fn clock(codec: &Codec, sequence: u64, time: i64, at: Instant) -> NativeClock {
    let native = packet(codec, 1199, sequence, json!({"time":time}));
    let mut clock = NativeClock::from_packet(codec, &native);
    assert_eq!(clock.time, Some(time));
    clock.at = at;
    clock
}

struct Fixture {
    codec: Codec,
    scope: RunScope,
    role: Packet,
    clock: NativeClock,
    original: NativeTime,
    admitted: NativeTime,
}

impl Fixture {
    fn new(base: i64, sampled_ms: u64, observed_ms: u64, increment: i64) -> Self {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let expected = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "ProjectionFixture".into(),
            level: 80,
        };
        let nonce = SessionNonce::generate();
        let origin = Instant::now() - Duration::from_millis(observed_ms);
        let original = sample(nonce, 2, base, origin);
        let admitted = sample(
            nonce,
            8,
            base + increment,
            origin + Duration::from_millis(sampled_ms),
        )
        .continue_from(&original)
        .unwrap();
        let started = admitted.time_at(admitted.at).unwrap();
        let scope = RunScope::anchor_native(&expected, started, &admitted, started).unwrap();
        let role = packet(
            &codec,
            10301,
            3,
            json!({
                "rid":expected.rid,"srv_id":expected.server_id,
                "name":expected.name,"lev":expected.level
            }),
        );
        let clock = clock(&codec, admitted.sequence, admitted.time, admitted.at);
        Self {
            codec,
            scope,
            role,
            clock,
            original,
            admitted,
        }
    }

    fn check(&self, constraints: &Constraints) -> Result<SendGuard, Cause> {
        self.scope.check(
            &self.codec,
            self.scope.nonce,
            Some(&self.role),
            Some(&self.clock),
            0,
            constraints,
        )
    }
}

#[test]
fn native_projection_keeps_admitted_fractional_phase_and_original_reuse_limits() {
    let origin = Instant::now();
    let nonce = SessionNonce::generate();
    for (sampled_us, observed_us) in [
        (11_009_253, 18_009_110),
        (11_750_000, 18_250_000),
        (11_900_000, 18_500_000),
        (11_100_000, 18_050_000),
    ] {
        let original = sample(nonce, 2, BASE, origin);
        let admitted = sample(
            nonce,
            8,
            BASE + 10,
            origin + Duration::from_micros(sampled_us),
        )
        .continue_from(&original)
        .unwrap();
        assert_eq!(admitted.time_at(admitted.at), Ok(BASE + 11));
        let observed = origin + Duration::from_micros(observed_us);
        assert!(NativeClockUse::MutationPreparation.reusable_at(admitted.at, observed));
        assert_eq!(
            admitted.time_at(observed),
            Ok(BASE + 18),
            "sampled_us={sampled_us}, observed_us={observed_us}"
        );
        assert_eq!(admitted.lineage.time, original.time);
        assert_eq!(admitted.lineage.at, origin);
        assert_eq!(admitted.lineage.plateau_at, admitted.at);
        for (purpose, maximum_ms) in [
            (NativeClockUse::MutationPreparation, 9000),
            (NativeClockUse::Observation, 10000),
        ] {
            assert!(purpose.reusable_at(
                admitted.at,
                admitted.at + Duration::from_millis(maximum_ms - 1),
            ));
            assert!(!purpose.reusable_at(
                admitted.at,
                admitted.at + Duration::from_millis(maximum_ms),
            ));
        }
        assert!(!NativeClockUse::Observation.reusable_at(
            admitted.at,
            admitted.at - Duration::from_millis(1),
        ));
    }
}

#[test]
fn scope_projection_keeps_the_original_high_water_phase_for_an_admitted_sample() {
    for (sampled_ms, observed_ms) in [(11750, 18250), (11900, 18500), (11500, 18100)] {
        let fixture = Fixture::new(BASE, sampled_ms, observed_ms, 10);
        let constraints = Constraints::role_day();
        let before = {
            let water = fixture.scope.high_water.lock().unwrap();
            (water.time, water.at, water.native_at)
        };
        assert_eq!(fixture.admitted.time_at(fixture.admitted.at), Ok(BASE + 11));
        let checked = fixture.check(&constraints).unwrap();
        let expected_floor = BASE
            + i64::try_from(
                checked
                    .checked
                    .at
                    .duration_since(fixture.original.at)
                    .as_secs(),
            )
            .unwrap();
        assert_eq!(checked.server_time(), expected_floor);
        assert!(fixture.check(&constraints).unwrap().server_time() >= checked.server_time());
        let water = fixture.scope.high_water.lock().unwrap();
        assert_eq!((water.time, water.at, water.native_at), before);
        assert_eq!(water.time, BASE);
        assert_eq!(water.at, fixture.original.at);
        assert_eq!(water.native_time, Some(BASE + 10));
        assert_eq!(water.clock_sequence, fixture.admitted.sequence);
        assert_eq!(fixture.clock.at, fixture.admitted.at);
    }
}

#[test]
fn projection_rejects_new_bad_samples_and_preserves_original_day_and_deadline_bounds() {
    let origin = Instant::now();
    let nonce = SessionNonce::generate();
    let original = sample(nonce, 2, BASE, origin);
    for next in [
        sample(nonce, 8, BASE + 9, origin + Duration::from_millis(11750)),
        sample(nonce, 8, BASE - 1, origin + Duration::from_secs(1)),
        sample(nonce, 8, BASE, origin + Duration::from_secs(1)),
        sample(nonce, 1, BASE + 1, origin + Duration::from_secs(1)),
        sample(SessionNonce::generate(), 8, BASE + 1, origin + Duration::from_secs(1)),
        sample(nonce, 8, BASE + 1, origin - Duration::from_millis(1)),
    ] {
        assert_eq!(next.continue_from(&original).err(), Some(Cause::ScopeChanged));
    }
    assert_eq!(
        original.time_at(origin - Duration::from_millis(1)),
        Err(Cause::ScopeChanged)
    );
    assert_eq!(
        sample(nonce, 8, i64::MAX, origin).time_at(origin + Duration::from_secs(1)),
        Err(Cause::ScopeChanged)
    );
    let fixture = Fixture::new(BASE, 1000, 1500, 1);
    for (raw, sampled_at) in [
        (BASE - 1, Instant::now()),
        (BASE, Instant::now()),
        (BASE + 1, Instant::now() + Duration::from_secs(1)),
        (BASE + 1, Instant::now() - NATIVE_CLOCK_MAX_AGE),
    ] {
        let clock = clock(&fixture.codec, 9, raw, sampled_at);
        assert_eq!(
            fixture
                .scope
                .check(
                    &fixture.codec,
                    fixture.scope.nonce,
                    Some(&fixture.role),
                    Some(&clock),
                    0,
                    &Constraints::role_day(),
                )
                .err(),
            Some(Cause::ScopeChanged)
        );
    }
    let lag = Fixture::new(BASE, 1000, 1200, 1);
    {
        let mut water = lag.scope.high_water.lock().unwrap();
        water.at -= Duration::from_secs(2);
    }
    let latest = clock(&lag.codec, 9, BASE + 1, Instant::now());
    assert_eq!(
        lag.scope
            .check(
                &lag.codec,
                lag.scope.nonce,
                Some(&lag.role),
                Some(&latest),
                0,
                &Constraints::role_day(),
            )
            .err(),
        Some(Cause::ScopeChanged)
    );
    let bounded = Fixture::new(BASE, 1900, 2100, 1);
    let mut expiry = Constraints::role_day();
    expiry
        .bound_absolute_expiry(u32::try_from(BASE + 2).unwrap())
        .unwrap();
    assert_eq!(bounded.check(&expiry).err(), Some(Cause::ScopeChanged));
    let mut deadline = Constraints::role_day();
    deadline.bound_deadline(Instant::now() - Duration::from_millis(1));
    assert_eq!(bounded.check(&deadline).err(), Some(Cause::ScopeChanged));
    let midnight = (crate::spending::server_day(BASE).unwrap() + 1) * 86400 - 28800;
    let crossing = Fixture::new(midnight - 2, 1900, 2100, 1);
    assert_eq!(
        crossing.check(&Constraints::role_day()).err(),
        Some(Cause::ScopeChanged)
    );
}
