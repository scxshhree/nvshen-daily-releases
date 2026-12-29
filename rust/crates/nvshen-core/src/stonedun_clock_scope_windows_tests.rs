use super::*;
use crate::transport::dispatch_actor_read::stonedun_clock_fixture::{phase_fixture, PhaseFixture};

struct Daily {
    _source: tempfile::TempDir,
    _destination: tempfile::TempDir,
    admission: crate::economic_callers::DailySubmissionAdmission,
    role: Role,
}

impl Daily {
    fn new(role: Role) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("task_params.json"), br#"{"dailytask":{}}"#).unwrap();
        let store = crate::settings::Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let execution = crate::economic_callers::ExecutionAdmission::load(
            &store, saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let admission = execution.daily_submission_admission("fixture", "gjx", &role).unwrap();
        admission.recheck_role(role.rid, &role.server_id, &role.name).unwrap();
        Self { _source:source, _destination:destination, admission, role }
    }

    fn inject(&self, bounds: &Constraints) {
        bounds.require_daily_submission(self.admission.clone(), &self.role).unwrap();
    }
}

fn fixture_role(fixture: &Fixture) -> Role {
    Role {
        rid:fixture.scope.rid, server_id:fixture.scope.server.clone(),
        name:fixture.scope.name.clone(), level:1,
    }
}

struct Actual {
    fixture: Fixture,
    external: PhaseFixture,
    observation: NativeTime,
}

async fn actual() -> Actual {
    let external = Box::pin(phase_fixture()).await;
    let observation = external.observation().await;
    external.phase().check(external.session()).unwrap();
    assert_eq!(external.session().activity_epoch(), 0);
    let scope = external.scope().clone();
    let role = external.session().cached().await.into_iter().rev()
        .find(|packet| packet.command == 10301).unwrap();
    let retained = StonedunClockScope::capture(
        &scope, &observation, external.session(), external.role(), &Constraints::role_day(), 60,
    ).unwrap();
    // Copy the exact SAME Actor observation, including its actual sequence/sample instant.
    let clock = NativeClock {
        sequence:observation.sequence, time:Some(observation.time), at:observation.at,
    };
    let fixture = Fixture {
        codec:Codec::new(crate::PROTOCOL).unwrap(), role, scope, clock, retained,
    };
    Actual { fixture, external, observation }
}

#[tokio::test]
async fn stonedun42_scope04_initial_typed_daily_submission_is_not_clock_authority() {
    let fixture = Fixture::new();
    let daily = Daily::new(fixture_role(&fixture));
    let shared = Constraints::role_day();
    daily.inject(&shared);
    assert!(StonedunClockScope::from_original(
        &fixture.scope, &fixture.retained.clock, &shared, 60,
    ).is_err());
}

#[tokio::test]
async fn stonedun42_scope04_post_capture_typed_daily_submission_blocks_clock_and_guards() {
    let mut fixture = Fixture::new();
    let daily = Daily::new(fixture_role(&fixture));
    let shared = fixture.retained.constraints.clone();
    daily.inject(&shared);
    assert_eq!(fixture.precheck(), Err(Cause::ScopeChanged));
    assert_eq!(fixture.control().err(), Some(Cause::ScopeChanged));
    assert_eq!(fixture.result().err(), Some(Cause::ScopeChanged));
}

#[tokio::test]
async fn stonedun42_scope04_returned_wrappers_reject_later_typed_daily_submission() {
    let mut fixture = Fixture::new();
    let daily = Daily::new(fixture_role(&fixture));
    let (control, _) = fixture.control().unwrap();
    let (result, _) = fixture.result().unwrap();
    daily.inject(&fixture.retained.constraints.clone());
    assert_eq!(control.recheck(
        &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
    ).err(), Some(Cause::ScopeChanged));
    assert_eq!(result.recheck(
        &fixture.codec, fixture.scope.nonce, Some(&fixture.role), Some(&fixture.clock), 0,
    ).err(), Some(Cause::ScopeChanged));
    assert_eq!(control.server_time(), Err(Cause::ScopeChanged));
    assert_eq!(result.server_time(), Err(Cause::ScopeChanged));
}

#[tokio::test]
async fn stonedun42_scope04_initial_actual_dispatch_phase_is_not_clock_authority() {
    let actual = Box::pin(actual()).await;
    let shared = Constraints::role_day();
    shared.hold_dispatch_phase(actual.external.phase()).unwrap();
    assert!(StonedunClockScope::capture(
        &actual.fixture.scope, &actual.observation, actual.external.session(),
        actual.external.role(), &shared, 60,
    ).is_err());
    actual.external.no_business_files();
    actual.external.close().await;
}

#[tokio::test]
async fn stonedun42_scope04_post_capture_actual_dispatch_phase_blocks_all_paths() {
    let mut actual = Box::pin(actual()).await;
    actual.fixture.retained.constraints.clone()
        .hold_dispatch_phase(actual.external.phase()).unwrap();
    assert_eq!(actual.fixture.precheck(), Err(Cause::ScopeChanged));
    assert_eq!(actual.fixture.control().err(), Some(Cause::ScopeChanged));
    assert_eq!(actual.fixture.result().err(), Some(Cause::ScopeChanged));
    actual.external.no_business_files();
    actual.external.close().await;
}

#[tokio::test]
async fn stonedun42_scope04_returned_wrappers_reject_later_actual_dispatch_phase() {
    let mut actual = Box::pin(actual()).await;
    let (control, _) = actual.fixture.control().unwrap();
    let (result, _) = actual.fixture.result().unwrap();
    actual.fixture.retained.constraints.clone()
        .hold_dispatch_phase(actual.external.phase()).unwrap();
    assert_eq!(control.recheck(
        &actual.fixture.codec, actual.fixture.scope.nonce,
        Some(&actual.fixture.role), Some(&actual.fixture.clock), 0,
    ).err(), Some(Cause::ScopeChanged));
    assert_eq!(result.recheck(
        &actual.fixture.codec, actual.fixture.scope.nonce,
        Some(&actual.fixture.role), Some(&actual.fixture.clock), 0,
    ).err(), Some(Cause::ScopeChanged));
    assert_eq!(control.server_time(), Err(Cause::ScopeChanged));
    assert_eq!(result.server_time(), Err(Cause::ScopeChanged));
    actual.external.no_business_files();
    actual.external.close().await;
}

#[tokio::test]
async fn stonedun42_scope04_publication_checks_later_original_deadline_expiry_and_epoch() {
    for limit in ["deadline", "expiry", "epoch"] {
        let mut actual = Box::pin(actual()).await;
        let (control, control_clock) = actual.fixture.control().unwrap();
        let (result, result_clock) = actual.fixture.result().unwrap();
        let cancel = CancellationToken::new();
        let initial = control.publication_time(actual.external.session(), &control_clock, &cancel).unwrap();
        result.publication_time(actual.external.session(), &result_clock, &cancel).unwrap();
        let mut shared = actual.fixture.retained.constraints.clone();
        match limit {
            "deadline" => shared.bound_deadline(Instant::now()),
            "expiry" => shared.bound_absolute_expiry(u32::try_from(initial).unwrap()).unwrap(),
            _ => shared.pin_catalog(actual.external.session().activity_epoch() + 1).unwrap(),
        }
        assert_eq!(control.publication_time(
            actual.external.session(), &control_clock, &cancel,
        ), Err(Cause::ScopeChanged), "{limit}");
        assert_eq!(result.publication_time(
            actual.external.session(), &result_clock, &cancel,
        ), Err(Cause::ScopeChanged), "{limit}");
        actual.external.no_business_files();
        actual.external.close().await;
    }
}

#[tokio::test]
async fn stonedun42_scope04_publication_rejects_each_late_foreign_context_without_consuming() {
    for kind in ["result", "ack", "daily", "dispatch"] {
        let mut actual = Box::pin(actual()).await;
        let (control, control_clock) = actual.fixture.control().unwrap();
        let (result, result_clock) = actual.fixture.result().unwrap();
        let cancel = CancellationToken::new();
        control.publication_time(actual.external.session(), &control_clock, &cancel).unwrap();
        result.publication_time(actual.external.session(), &result_clock, &cancel).unwrap();
        let mut shared = actual.fixture.retained.constraints.clone();
        let daily = Daily::new(actual.external.role().clone());
        match kind {
            "daily" => daily.inject(&shared),
            "dispatch" => shared.hold_dispatch_phase(actual.external.phase()).unwrap(),
            _ => inject_simple(&mut shared, kind),
        }
        assert_eq!(control.publication_time(
            actual.external.session(), &control_clock, &cancel,
        ), Err(Cause::ScopeChanged), "{kind}");
        assert_eq!(result.publication_time(
            actual.external.session(), &result_clock, &cancel,
        ), Err(Cause::ScopeChanged), "{kind}");
        assert_eq!(control.account_send_permit().err(), Some(Cause::ScopeChanged));
        assert_eq!(result.account_send_permit().err(), Some(Cause::ScopeChanged));
        actual.external.no_business_files();
        actual.external.close().await;
    }
}

#[tokio::test]
async fn stonedun42_scope04_publication_keeps_actual_cancellation_and_closed_session_checks() {
    let mut actual = Box::pin(actual()).await;
    let (control, control_clock) = actual.fixture.control().unwrap();
    let (result, result_clock) = actual.fixture.result().unwrap();
    let cancel = CancellationToken::new();
    control.publication_time(actual.external.session(), &control_clock, &cancel).unwrap();
    result.publication_time(actual.external.session(), &result_clock, &cancel).unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(control.publication_time(
        actual.external.session(), &control_clock, &cancelled,
    ), Err(Cause::Cancelled));
    assert_eq!(result.publication_time(
        actual.external.session(), &result_clock, &cancelled,
    ), Err(Cause::Cancelled));
    actual.external.session().close().await;
    assert_eq!(control.publication_time(
        actual.external.session(), &control_clock, &cancel,
    ), Err(Cause::ScopeChanged));
    assert_eq!(result.publication_time(
        actual.external.session(), &result_clock, &cancel,
    ), Err(Cause::ScopeChanged));
    actual.external.no_business_files();
    actual.external.close().await;
}
