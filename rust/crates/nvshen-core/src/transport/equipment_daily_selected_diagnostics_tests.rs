use super::*;

#[test]
fn selected_daily_generation_is_monotonic_and_overflow_is_permanently_unusable() {
    let state = CloseState::new();
    assert_eq!(state.equipment_daily_activity(), Some(0));
    state.advance_equipment_daily_activity();
    assert_eq!(state.equipment_daily_activity(), Some(1));
    state
        .equipment_daily_activity
        .store(u64::MAX - 1, Ordering::SeqCst);
    assert_eq!(state.equipment_daily_activity(), Some(u64::MAX - 1));
    state.advance_equipment_daily_activity();
    assert_eq!(state.equipment_daily_activity(), None);
    state.advance_equipment_daily_activity();
    assert_eq!(state.equipment_daily_activity(), None);
}

#[test]
fn selected_daily_generation_does_not_change_public_close_diagnostic_fields() {
    let state = CloseState::new();
    state.advance_equipment_daily_activity();
    assert!(state.get().is_none());
    let trace = Trace::new();
    let report = trace.report(
        CloseContext::passive(
            ClosePhase::OwnerClosed,
            CloseReason::ExplicitClose,
            Cause::Cancelled,
            None,
        ),
        0,
        Duration::ZERO,
    );
    let keys = serde_json::to_value(&report).unwrap();
    assert!(keys.get("equipmentDailyActivity").is_none());
    state.publish(report.clone());
    state.advance_equipment_daily_activity();
    assert_eq!(state.get(), Some(report));
}
