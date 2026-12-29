use super::*;
use crate::codec;

const NOW: i64 = 1_793_621_877;

struct Fixture {
    codec: Codec,
    role: Packet,
    scope: RunScope,
    clock: NativeClock,
    retained: StonedunClockScope,
}

impl Fixture {
    fn at(time: i64, wait: u16) -> Self {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let expected = Role {
            rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 1,
        };
        let data: Value = codec.schema.recv["10301"].iter().map(|field| {
            let value = match field.name.as_str() {
                "rid" => json!(expected.rid),
                "srv_id" => json!(expected.server_id),
                "name" => json!(expected.name),
                _ if field.kind == "string" => json!(""),
                _ if field.kind == "array" => json!([]),
                _ => json!(0),
            };
            (field.name.clone(), value)
        }).collect();
        let body = codec::encode_fields(&codec.schema.recv["10301"], &data, 0).unwrap();
        let role = Packet {
            sequence: 1, command: 10301, body: body.into(), data: Some(data), tail: vec![].into(),
        };
        let nonce = SessionNonce::generate();
        let clock = NativeClock { sequence: 2, time: Some(time), at: Instant::now() };
        let observation = clock.observation(nonce).unwrap();
        let scope = RunScope::anchor_native(&expected, time, &observation, time).unwrap();
        let retained = StonedunClockScope::from_original(
            &scope, &observation, &Constraints::role_day(), wait,
        ).unwrap();
        Self { codec, role, scope, clock, retained }
    }

    fn new() -> Self { Self::at(NOW, 60) }

    fn control(&mut self) -> Result<(StonedunControlGuard, NativeTime), Cause> {
        self.retained.check_control_actor(
            &self.codec, self.scope.nonce, Some(&self.role), Some(&self.clock), 0,
        )
    }

    fn result(&mut self) -> Result<(StonedunResultGuard, NativeTime), Cause> {
        self.retained.check_result_actor(
            &self.codec, self.scope.nonce, Some(&self.role), Some(&self.clock), 0,
        )
    }

    fn precheck(&self) -> Result<(), Cause> {
        self.retained.clock_query_precheck(&self.codec, self.scope.nonce, Some(&self.role))
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_retains_original_scope_and_exact_wait_bound() {
    let mut fixture = Fixture::new();
    assert!(Arc::ptr_eq(&fixture.scope.high_water, &fixture.retained.scope.high_water));
    assert_eq!(fixture.retained.nonce(), fixture.scope.nonce);
    assert_eq!(fixture.retained.day(), crate::spending::server_day(NOW).unwrap());
    assert_eq!(fixture.retained.deadline().unwrap(), fixture.clock.at + Duration::from_secs(60));
    fixture.control().unwrap();
    for wait in [0, 181, u16::MAX] {
        assert!(StonedunClockScope::from_original(
            &fixture.scope, &fixture.retained.clock, &Constraints::role_day(), wait,
        ).is_err());
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_nine_seconds_refuses_controls_but_not_result_observation() {
    let mut fixture = Fixture::new();
    tokio::time::advance(Duration::from_secs(9)).await;
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
    let (guard, _) = fixture.result().unwrap();
    assert_eq!(guard.account_send_permit().err(), Some(Cause::ScopeChanged));
    fixture.precheck().unwrap();
    assert_eq!(NATIVE_CLOCK_MAX_AGE, Duration::from_secs(10));
    assert_eq!(MUTATION_CLOCK_REUSE_MAX_AGE, Duration::from_secs(9));
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_ten_seconds_requires_a_fixed_read_refresh() {
    let mut fixture = Fixture::new();
    tokio::time::advance(Duration::from_secs(10)).await;
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
    assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged));
    fixture.precheck().unwrap();
    fixture.clock = NativeClock { sequence: 3, time: Some(NOW + 10), at: Instant::now() };
    fixture.control().unwrap();
    assert_eq!(fixture.retained.clock.sequence, 3);
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_refreshes_do_not_extend_original_deadline() {
    let mut fixture = Fixture::at(NOW, 20);
    let original = fixture.retained.deadline().unwrap();
    for index in [1_u64, 2] {
        tokio::time::advance(Duration::from_secs(8)).await;
        fixture.clock = NativeClock {
            sequence: 2 + index, time: Some(NOW + (index * 8) as i64), at: Instant::now(),
        };
        fixture.control().unwrap();
        assert_eq!(fixture.retained.deadline().unwrap(), original);
    }
    tokio::time::advance(Duration::from_secs(4)).await;
    fixture.clock = NativeClock { sequence: 5, time: Some(NOW + 20), at: Instant::now() };
    assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged));
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
    assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged));
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_continues_lineage_and_refuses_each_regression() {
    let mut fixture = Fixture::new();
    tokio::time::advance(Duration::from_secs(8)).await;
    fixture.clock = NativeClock { sequence: 3, time: Some(NOW + 8), at: Instant::now() };
    fixture.control().unwrap();
    let original_sequence = fixture.retained.clock.sequence;
    for (sequence, time) in [(2, NOW + 8), (4, NOW + 7), (4, NOW + 4), (3, NOW + 9)] {
        fixture.clock = NativeClock { sequence, time: Some(time), at: Instant::now() };
        assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
        assert_eq!(fixture.retained.clock.sequence, original_sequence);
    }
    tokio::time::advance(Duration::from_secs(1)).await;
    fixture.clock = NativeClock { sequence: 4, time: Some(NOW + 8), at: Instant::now() };
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_wrong_role_nonce_partial_and_regressed_role_refuse() {
    let mut fixture = Fixture::new();
    fixture.control().unwrap();
    let nonce = SessionNonce::generate();
    assert_eq!(fixture.retained.clock_query_precheck(
        &fixture.codec, nonce, Some(&fixture.role),
    ), Err(Cause::ScopeChanged));
    assert_eq!(fixture.retained.clock_query_precheck(
        &fixture.codec, fixture.scope.nonce, None,
    ), Err(Cause::ScopeChanged));
    for fault in ["identity", "tail", "sequence", "command", "data"] {
        let mut role = fixture.role.clone();
        match fault {
            "identity" => {
                role.data.as_mut().unwrap()["rid"] = json!(8);
                role.body = codec::encode_fields(
                    &fixture.codec.schema.recv["10301"], role.data.as_ref().unwrap(), 0,
                ).unwrap().into();
            }
            "tail" => role.tail = vec![1].into(),
            "sequence" => role.sequence = 0,
            "command" => role.command = 10302,
            _ => role.data = None,
        }
        assert_eq!(fixture.retained.clock_query_precheck(
            &fixture.codec, fixture.scope.nonce, Some(&role),
        ), Err(Cause::ScopeChanged), "{fault}");
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_original_bound_strengthening_is_shared_and_never_renewed() {
    let mut fixture = Fixture::new();
    let observation = fixture.clock.observation(fixture.scope.nonce).unwrap();
    let mut constraints = Constraints::role_day();
    constraints.bound_deadline(Instant::now() + Duration::from_secs(5));
    fixture.retained = StonedunClockScope::from_original(
        &fixture.scope, &observation, &constraints, 60,
    ).unwrap();
    assert_eq!(fixture.retained.deadline().unwrap(), fixture.clock.at + Duration::from_secs(5));
    constraints.bound_deadline(Instant::now() + Duration::from_secs(3));
    assert_eq!(fixture.retained.deadline().unwrap(), fixture.clock.at + Duration::from_secs(3));
    tokio::time::advance(Duration::from_secs(3)).await;
    assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged));
    assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged));
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_result_guard_cannot_authorize_a_consuming_account_send() {
    let mut fixture = Fixture::new();
    let (readonly, _) = fixture.result().unwrap();
    assert!(readonly.time.checked.constraints.inner.lock().unwrap().result_only);
    assert_eq!(readonly.account_send_permit().err(), Some(Cause::ScopeChanged));
    assert!(!fixture.retained.constraints.inner.lock().unwrap().result_only);
    fixture.control().unwrap();
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_native_midnight_and_original_expiry_refuse_refresh() {
    let midnight = (crate::spending::server_day(NOW).unwrap() + 1) * 86400 - 28800;
    let mut fixture = Fixture::at(midnight - 2, 60);
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged));
    fixture.clock = NativeClock { sequence: 3, time: Some(midnight), at: Instant::now() };
    assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged));
    let mut fixture = Fixture::new();
    fixture.retained.constraints.bound_absolute_expiry((NOW + 2) as u32).unwrap();
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged));
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_missing_invalid_and_foreign_sample_never_replaces_original() {
    let mut fixture = Fixture::new();
    let original = fixture.retained.clock.sequence;
    assert_eq!(fixture.retained.check_result_actor(
        &fixture.codec, fixture.scope.nonce, Some(&fixture.role), None, 0,
    ).err(), Some(Cause::ScopeChanged));
    for (sequence, time, at) in [
        (0, Some(NOW), Instant::now()),
        (3, None, Instant::now()),
        (3, Some(i64::MAX), Instant::now()),
        (3, Some(NOW), Instant::now() + Duration::from_millis(1)),
    ] {
        fixture.clock = NativeClock { sequence, time, at };
        assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
        assert_eq!(fixture.retained.clock.sequence, original);
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_zero_cursor_role_refuses_before_any_control_or_result_check() {
    let mut fixture = Fixture::new();
    fixture.role.sequence = 0;
    assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged));
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
    assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged));
    assert_eq!(fixture.retained.clock.sequence, 2);
    assert_eq!(fixture.scope.high_water.lock().unwrap().role_sequence, 0);
}

#[tokio::test(start_paused = true)]
async fn stonedun42_clock_result_guard_retains_later_tighter_deadline_and_expiry() {
    for limit in ["deadline", "expiry"] {
        let mut fixture = Fixture::new();
        let (original, _) = fixture.result().unwrap();
        let mut shared = fixture.retained.constraints.clone();
        match limit {
            "deadline" => shared.bound_deadline(Instant::now() + Duration::from_secs(2)),
            _ => shared.bound_absolute_expiry((NOW + 2) as u32).unwrap(),
        }
        original.recheck(
            &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
        ).unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(original.recheck(
            &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
        ).err(), Some(Cause::ScopeChanged), "{limit}");
        assert_eq!(original.account_send_permit().err(), Some(Cause::ScopeChanged));
    }
}

fn inject_simple(shared: &mut Constraints, kind: &str) {
    if kind == "result" {
        // A scalar Bounds flag is not a fabricated typed admission.
        shared.inner.lock().unwrap().result_only = true;
    } else {
        shared.pin_ack_window(10945, 2).unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_scope04_initial_result_and_ack_contexts_are_not_clock_scopes() {
    for kind in ["result", "ack"] {
        let fixture = Fixture::new();
        let mut shared = Constraints::role_day();
        inject_simple(&mut shared, kind);
        assert!(StonedunClockScope::from_original(
            &fixture.scope, &fixture.retained.clock, &shared, 60,
        ).is_err(), "{kind}");
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_scope04_post_capture_result_and_ack_injection_blocks_every_path() {
    for kind in ["result", "ack"] {
        let mut fixture = Fixture::new();
        let mut shared = fixture.retained.constraints.clone();
        inject_simple(&mut shared, kind);
        assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged), "{kind}");
        assert_eq!(fixture.retained.deadline(), Err(Cause::ScopeChanged), "{kind}");
        assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged), "{kind}");
        assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged), "{kind}");
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_scope04_returned_control_and_result_do_not_escape_later_domain_checks() {
    for kind in ["result", "ack"] {
        let mut fixture = Fixture::new();
        let (control, _) = fixture.control().unwrap();
        let (result, _) = fixture.result().unwrap();
        assert!(Arc::ptr_eq(&control.time.original.inner, &fixture.retained.constraints.inner));
        assert!(Arc::ptr_eq(&result.time.original.inner, &fixture.retained.constraints.inner));
        let mut shared = fixture.retained.constraints.clone();
        inject_simple(&mut shared, kind);
        assert_eq!(control.recheck(
            &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
        ).err(), Some(Cause::ScopeChanged), "{kind}");
        assert_eq!(result.recheck(
            &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
        ).err(), Some(Cause::ScopeChanged), "{kind}");
        assert_eq!(control.server_time(), Err(Cause::ScopeChanged), "{kind}");
        assert_eq!(result.server_time(), Err(Cause::ScopeChanged), "{kind}");
        assert_eq!(control.account_send_permit().err(), Some(Cause::ScopeChanged));
        assert_eq!(result.account_send_permit().err(), Some(Cause::ScopeChanged));
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_scope04_returned_control_keeps_later_deadline_and_absolute_expiry() {
    for limit in ["deadline", "expiry"] {
        let mut fixture = Fixture::new();
        let (control, _) = fixture.control().unwrap();
        let mut shared = fixture.retained.constraints.clone();
        match limit {
            "deadline" => shared.bound_deadline(Instant::now() + Duration::from_secs(2)),
            _ => shared.bound_absolute_expiry((NOW + 2) as u32).unwrap(),
        }
        control.recheck(
            &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
        ).unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(control.recheck(
            &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
        ).err(), Some(Cause::ScopeChanged), "{limit}");
        assert_eq!(control.server_time(), Err(Cause::ScopeChanged), "{limit}");
    }
}

#[tokio::test(start_paused = true)]
async fn stonedun42_scope04_returned_guards_enforce_later_original_catalog_epoch() {
    let mut fixture = Fixture::new();
    let (control, _) = fixture.control().unwrap();
    let (result, _) = fixture.result().unwrap();
    let mut shared = fixture.retained.constraints.clone();
    shared.pin_catalog(1).unwrap();
    assert_eq!(control.recheck(
        &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
    ).err(), Some(Cause::ScopeChanged));
    assert_eq!(result.recheck(
        &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
    ).err(), Some(Cause::ScopeChanged));
    assert_eq!(control.server_time(), Err(Cause::ScopeChanged));
    assert_eq!(result.server_time(), Err(Cause::ScopeChanged));
}

#[cfg(windows)]
#[path = "stonedun_clock_scope_windows_tests.rs"]
mod windows;
